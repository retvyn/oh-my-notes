const pageTitleEl = document.getElementById("page-title");
const pageHostEl = document.getElementById("page-host");
const selectionBadgeEl = document.getElementById("selection-badge");
const modeGroupEl = document.getElementById("mode-group");
const modeButtons = Array.from(modeGroupEl.querySelectorAll(".mode-btn"));
const fullLabelEl = document.getElementById("full-mode-label");
const fullTipEl = document.getElementById("full-mode-tip");
const errorSlotEl = document.getElementById("error-slot");
const clipBtn = document.getElementById("clip-btn");
const clipLabelA = clipBtn.querySelector(".label-a");
const clipLabelB = clipBtn.querySelector(".label-b");

const MAX_URL_LEN = 2048;
const MAX_DEEP_LINK_LEN = 4096;
const MAX_TITLE_CHARS = 180;

const state = {
  tabId: null,
  url: "",
  title: "",
  mode: "article",
  selectionHtml: "",
  selectionChars: 0,
  renderedHtml: "",
  valid: false,
  ready: false,
  busy: false,
};

function setMode(mode, focusButton = false) {
  state.mode = mode;
  for (const btn of modeButtons) {
    const active = btn.dataset.mode === mode;
    btn.setAttribute("aria-checked", String(active));
    btn.tabIndex = active ? 0 : -1;
    if (active && focusButton) {
      btn.focus();
    }
  }
}

function setClipButtonState(nextState) {
  clipBtn.dataset.state = nextState;
  const sent = nextState === "sent";
  if (clipLabelA) clipLabelA.setAttribute("aria-hidden", String(sent));
  if (clipLabelB) clipLabelB.setAttribute("aria-hidden", String(!sent));
}

function setError(msg) {
  errorSlotEl.textContent = msg;
}

function sanitizeTitle(raw) {
  const cleaned = String(raw || "")
    .replace(/[\u0000-\u001f\u007f-\u009f]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  if (!cleaned) return "";
  return Array.from(cleaned).slice(0, MAX_TITLE_CHARS).join("").trim();
}

function setupTooltipWarmup() {
  let warmTimer = null;
  let coolTimer = null;

  const clearAll = () => {
    clearTimeout(warmTimer);
    clearTimeout(coolTimer);
    warmTimer = null;
    coolTimer = null;
    delete modeGroupEl.dataset.warm;
  };

  for (const btn of modeButtons) {
    btn.addEventListener("pointerenter", (ev) => {
      if (ev.pointerType !== "mouse") return;
      clearTimeout(coolTimer);
      coolTimer = null;
      if (modeGroupEl.dataset.warm === "true") return;
      clearTimeout(warmTimer);
      warmTimer = setTimeout(() => {
        warmTimer = null;
        modeGroupEl.dataset.warm = "true";
      }, 300);
    });
  }

  modeGroupEl.addEventListener("pointerleave", () => {
    clearTimeout(warmTimer);
    warmTimer = null;
    clearTimeout(coolTimer);
    coolTimer = setTimeout(() => {
      coolTimer = null;
      delete modeGroupEl.dataset.warm;
    }, 350);
  });

  modeGroupEl.addEventListener("pointerdown", clearAll);
  window.addEventListener("blur", clearAll);
  window.addEventListener("pagehide", clearAll);
}

function setupModeKeyboard() {
  modeGroupEl.addEventListener("keydown", (ev) => {
    const idx = modeButtons.findIndex((b) => b.dataset.mode === state.mode);
    if (idx < 0) return;
    let next = -1;
    if (ev.key === "ArrowRight" || ev.key === "ArrowDown") {
      next = (idx + 1) % modeButtons.length;
    } else if (ev.key === "ArrowLeft" || ev.key === "ArrowUp") {
      next = (idx - 1 + modeButtons.length) % modeButtons.length;
    } else if (ev.key === "Home") {
      next = 0;
    } else if (ev.key === "End") {
      next = modeButtons.length - 1;
    } else {
      return;
    }
    ev.preventDefault();
    setMode(modeButtons[next].dataset.mode, true);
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
  const make = (includeTitle) => {
    const params = new URLSearchParams();
    params.set("url", state.url);
    params.set("mode", state.mode);
    if (includeTitle && state.title) {
      params.set("title", state.title);
    }
    if (useClipboard) {
      params.set("source", "clipboard");
    }
    return `ohmynotes://clip?${params.toString()}`;
  };
  let target = make(true);
  if (target.length > MAX_DEEP_LINK_LEN) {
    target = make(false);
  }
  return target.length <= MAX_DEEP_LINK_LEN ? target : null;
}

async function triggerClip() {
  if (!state.valid || !state.ready || state.busy) return;
  state.busy = true;
  setError("");
  let useClipboard = false;
  const clippingSelection = state.mode === "full" && state.selectionChars > 0;
  try {
    if (state.mode === "full") {
      const html = clippingSelection ? state.selectionHtml : state.renderedHtml;
      if (html) {
        if (new Blob([html]).size > 10 * 1024 * 1024) {
          setError("This page is larger than the 10 MB clip limit.");
          return;
        }
        try {
          useClipboard = await copyHtmlToClipboard(html, state.url);
        } catch {
          useClipboard = false;
        }
        if (!useClipboard) {
          setError(
            clippingSelection
              ? "Could not copy selection to clipboard."
              : "Could not copy rendered page to clipboard."
          );
          return;
        }
      }
    }
    const target = buildAppUrl(useClipboard);
    if (!target) {
      setError("This page URL is too long to clip.");
      return;
    }
    setClipButtonState("sent");
    window.location.href = target;
    setTimeout(() => {
      setClipButtonState("idle");
      state.busy = false;
    }, 1400);
    return;
  } finally {
    if (clipBtn.dataset.state !== "sent") {
      state.busy = false;
    }
  }
}

async function init() {
  clipBtn.disabled = true;
  setupTooltipWarmup();
  setupModeKeyboard();
  for (const btn of modeButtons) {
    btn.addEventListener("click", () => setMode(btn.dataset.mode));
  }
  clipBtn.addEventListener("click", triggerClip);
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "Enter" || ev.isComposing) return;
    if (ev.target instanceof Element && ev.target.closest(".mode-btn")) return;
    ev.preventDefault();
    triggerClip();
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
    pageTitleEl.textContent = sanitizeTitle(tab?.title) || "Unsupported page";
    pageHostEl.textContent = rawUrl || "—";
    clipBtn.disabled = true;
    setError("Only http:// and https:// pages can be clipped.");
    return;
  }

  if (parsed.username || parsed.password) {
    state.valid = false;
    pageTitleEl.textContent = sanitizeTitle(tab?.title) || parsed.host;
    pageHostEl.textContent = parsed.host;
    clipBtn.disabled = true;
    setError("URLs with embedded credentials cannot be clipped.");
    return;
  }

  if (parsed.href.length > MAX_URL_LEN) {
    state.valid = false;
    pageTitleEl.textContent = sanitizeTitle(tab?.title) || parsed.host;
    pageHostEl.textContent = parsed.host;
    clipBtn.disabled = true;
    setError("This page URL is too long to clip.");
    return;
  }

  state.tabId = tab.id ?? null;
  state.url = parsed.href;
  state.title = sanitizeTitle(tab.title);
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

  state.ready = true;
  clipBtn.disabled = false;
}

init();
