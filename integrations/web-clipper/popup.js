const pageTitleEl = document.getElementById("page-title");
const pageHostEl = document.getElementById("page-host");
const selectionBadgeEl = document.getElementById("selection-badge");
const modeGroupEl = document.getElementById("mode-group");
const modeButtons = Array.from(modeGroupEl.querySelectorAll(".mode-btn"));
const fullLabelEl = document.getElementById("full-mode-label");
const fullTipEl = document.getElementById("full-mode-tip");
const errorSlotEl = document.getElementById("error-slot");
const clipBtn = document.getElementById("clip-btn");

const state = {
  tabId: null,
  url: "",
  title: "",
  mode: "article",
  selectionHtml: "",
  selectionChars: 0,
  renderedHtml: "",
  valid: false,
};

function setMode(mode) {
  state.mode = mode;
  for (const btn of modeButtons) {
    btn.setAttribute("aria-checked", String(btn.dataset.mode === mode));
  }
}

function setError(msg) {
  errorSlotEl.textContent = msg;
}

function setupTooltipWarmup() {
  let warmTimer = null;
  let coolTimer = null;

  for (const btn of modeButtons) {
    btn.addEventListener("pointerenter", (ev) => {
      if (ev.pointerType !== "mouse") return;
      clearTimeout(coolTimer);
      if (modeGroupEl.dataset.warm === "true") return;
      clearTimeout(warmTimer);
      warmTimer = setTimeout(() => {
        modeGroupEl.dataset.warm = "true";
      }, 300);
    });
  }

  modeGroupEl.addEventListener("pointerleave", () => {
    clearTimeout(warmTimer);
    clearTimeout(coolTimer);
    coolTimer = setTimeout(() => {
      delete modeGroupEl.dataset.warm;
    }, 350);
  });

  modeGroupEl.addEventListener("pointerdown", () => {
    clearTimeout(warmTimer);
    delete modeGroupEl.dataset.warm;
  });
}

async function inspectTab(tabId) {
  try {
    const [result] = await chrome.scripting.executeScript({
      target: { tabId },
      func: () => {
        const sel = window.getSelection();
        let selectionHtml = "";
        let selectionChars = 0;
        if (sel && sel.rangeCount > 0 && !sel.isCollapsed) {
          const frag = sel.getRangeAt(0).cloneContents();
          const wrap = document.createElement("div");
          wrap.appendChild(frag);
          selectionHtml = wrap.innerHTML;
          selectionChars = sel.toString().trim().length;
        }
        const doc = document.documentElement ? document.documentElement.outerHTML : "";
        return { selectionHtml, selectionChars, renderedHtml: doc };
      },
    });
    return result?.result ?? null;
  } catch {
    return null;
  }
}

async function copyHtmlToClipboard(html, plain) {
  if (navigator.clipboard && window.ClipboardItem) {
    const item = new ClipboardItem({
      "text/html": new Blob([html], { type: "text/html" }),
      "text/plain": new Blob([plain], { type: "text/plain" }),
    });
    await navigator.clipboard.write([item]);
    return true;
  }
  return false;
}

function buildAppUrl(useClipboard) {
  const params = new URLSearchParams();
  params.set("url", state.url);
  params.set("mode", state.mode);
  if (state.title) {
    params.set("title", state.title.slice(0, 180));
  }
  if (useClipboard) {
    params.set("source", "clipboard");
  }
  return `ohmynotes://clip?${params.toString()}`;
}

async function triggerClip() {
  if (!state.valid) return;
  setError("");
  let useClipboard = false;
  if (state.mode === "full" && (state.selectionHtml || state.renderedHtml)) {
    const html = state.selectionHtml || state.renderedHtml;
    try {
      useClipboard = await copyHtmlToClipboard(html, state.url);
    } catch {
      useClipboard = false;
    }
  }
  const target = buildAppUrl(useClipboard);
  clipBtn.dataset.state = "sent";
  window.location.href = target;
  setTimeout(() => {
    clipBtn.dataset.state = "idle";
  }, 1400);
}

async function init() {
  setupTooltipWarmup();
  for (const btn of modeButtons) {
    btn.addEventListener("click", () => setMode(btn.dataset.mode));
  }
  clipBtn.addEventListener("click", triggerClip);
  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter" && !ev.isComposing) {
      ev.preventDefault();
      triggerClip();
    }
  });

  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const rawUrl = tab?.url ?? "";
  let parsed = null;
  try {
    parsed = new URL(rawUrl);
  } catch {
    parsed = null;
  }

  if (!parsed || (parsed.protocol !== "http:" && parsed.protocol !== "https:")) {
    state.valid = false;
    pageTitleEl.textContent = tab?.title || "Unsupported page";
    pageHostEl.textContent = rawUrl || "—";
    clipBtn.disabled = true;
    setError("Only http:// and https:// pages can be clipped.");
    return;
  }

  state.tabId = tab.id ?? null;
  state.url = parsed.href;
  state.title = (tab.title || "").trim();
  state.valid = true;
  pageTitleEl.textContent = state.title || parsed.host;
  pageHostEl.textContent = parsed.host;

  if (state.tabId !== null) {
    const captured = await inspectTab(state.tabId);
    if (captured) {
      state.selectionHtml = captured.selectionHtml || "";
      state.selectionChars = captured.selectionChars || 0;
      state.renderedHtml = captured.renderedHtml || "";
      if (state.selectionChars > 0) {
        selectionBadgeEl.textContent = `${state.selectionChars} chars`;
        selectionBadgeEl.hidden = false;
        fullLabelEl.textContent = "Selection";
        fullTipEl.textContent = "Selected DOM";
        setMode("full");
      }
    }
  }
}

init();
