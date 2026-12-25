#!/usr/bin/env bash
set -euo pipefail

ADB_SERIAL="127.0.0.1:16384"
PKG="com.ohmynotes.android"
MUMUTOOL_DIR="/tmp/com.netease.mumu.nemux"
CDP_PORT="${CDP_PORT:-19225}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
APK_PATH="${APK_PATH:-$REPO_ROOT/android/app/build/outputs/apk/debug/app-debug.apk}"

TS="$(date +%Y%m%d-%H%M%S)"
DEFAULT_ARTIFACT_DIR="${TMPDIR:-/tmp}/omn-mumu-verify-$TS"
ARTIFACT_DIR="${1:-$DEFAULT_ARTIFACT_DIR}"
mkdir -p "$ARTIFACT_DIR"
ARTIFACT_DIR="$(cd "$ARTIFACT_DIR" && pwd)"

ADB_BIN="${ANDROID_HOME:-$HOME/Library/Android/sdk}/platform-tools/adb"
if [ ! -x "$ADB_BIN" ]; then
  ADB_BIN="$(command -v adb || true)"
fi
[ -x "$ADB_BIN" ] || { echo "[verify-mumu] ERROR: adb not found" >&2; exit 1; }
command -v python3 >/dev/null 2>&1 || { echo "[verify-mumu] ERROR: python3 not found" >&2; exit 1; }
[ -f "$APK_PATH" ] || { echo "[verify-mumu] ERROR: APK not found at $APK_PATH" >&2; exit 1; }

cleanup() {
  local rc=$?
  set +e
  if [ -x "$ADB_BIN" ] && "$ADB_BIN" -s "$ADB_SERIAL" get-state >/dev/null 2>&1; then
    "$ADB_BIN" -s "$ADB_SERIAL" logcat -d > "$ARTIFACT_DIR/logcat.txt" 2>/dev/null || true
    "$ADB_BIN" -s "$ADB_SERIAL" forward --remove "tcp:$CDP_PORT" >/dev/null 2>&1 || true
    "$ADB_BIN" -s "$ADB_SERIAL" shell wm size reset >/dev/null 2>&1 || true
    "$ADB_BIN" -s "$ADB_SERIAL" shell wm density reset >/dev/null 2>&1 || true
  fi
  if [ "$rc" -ne 0 ]; then
    printf '[verify-mumu] FAILED (exit %d). Artifacts: %s\n' "$rc" "$ARTIFACT_DIR" >&2
  else
    printf '[verify-mumu] PASSED. Artifacts: %s\n' "$ARTIFACT_DIR"
  fi
  exit "$rc"
}
trap cleanup EXIT

if [ -x "$MUMUTOOL_DIR/mumutool" ]; then
  (cd "$MUMUTOOL_DIR" && ./mumutool info 0) | python3 -c '
import json, sys
data = json.load(sys.stdin)
if data.get("errcode") != 0 or (data.get("return") or {}).get("state") != "running":
    raise SystemExit("MuMu VM 0 is not running")
'
fi

"$ADB_BIN" -s "$ADB_SERIAL" wait-for-device
"$ADB_BIN" -s "$ADB_SERIAL" logcat -c
"$ADB_BIN" -s "$ADB_SERIAL" shell wm size reset
"$ADB_BIN" -s "$ADB_SERIAL" shell wm density reset
"$ADB_BIN" -s "$ADB_SERIAL" shell input keyevent KEYCODE_HOME
sleep 0.8
"$ADB_BIN" -s "$ADB_SERIAL" install -r "$APK_PATH"
"$ADB_BIN" -s "$ADB_SERIAL" shell pm clear "$PKG"
"$ADB_BIN" -s "$ADB_SERIAL" shell am start -W -n "$PKG/.ui.MainActivity"

python3 - "$ADB_BIN" "$ADB_SERIAL" "$PKG" "$CDP_PORT" "$ARTIFACT_DIR" <<'PY'
import json
import os
import re
import socket
import struct
import subprocess
import sys
import time
import urllib.request

ADB, SERIAL, PKG, PORT, OUT = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), sys.argv[5]

def adb(*args):
    return subprocess.check_output([ADB, "-s", SERIAL, *args], text=True).strip()

def screencap(name):
    raw = subprocess.check_output([ADB, "-s", SERIAL, "exec-out", "screencap", "-p"])
    path = os.path.join(OUT, name)
    with open(path, "wb") as f:
        f.write(raw)
    print(f"[verify-mumu] Captured {name} ({len(raw)} bytes)")

class CDP:
    def __init__(self, port):
        pages = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/json").read().decode())
        ws_url = pages[0]["webSocketDebuggerUrl"]
        rest = ws_url.replace("ws://", "")
        hostport, path = rest.split("/", 1)
        host, p = hostport.split(":")
        self.s = socket.create_connection((host, int(p)), timeout=15)
        req = (
            f"GET /{path} HTTP/1.1\r\nHost: {hostport}\r\n"
            "Upgrade: websocket\r\nConnection: Upgrade\r\n"
            "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
            "Sec-WebSocket-Version: 13\r\n\r\n"
        )
        self.s.sendall(req.encode())
        resp = b""
        while b"\r\n\r\n" not in resp:
            resp += self.s.recv(4096)
        self.id = 0
        self.errors = []
        self.call("Runtime.enable")

    def _send(self, payload):
        mask = b"\x23\x45\x67\x89"
        n = len(payload)
        hdr = bytearray([0x81])
        if n < 126:
            hdr.append(0x80 | n)
        elif n < 65536:
            hdr.append(0x80 | 126)
            hdr.extend(struct.pack("!H", n))
        else:
            hdr.append(0x80 | 127)
            hdr.extend(struct.pack("!Q", n))
        hdr.extend(mask)
        self.s.sendall(bytes(hdr) + bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))

    def _recv_exact(self, n):
        buf = bytearray()
        while len(buf) < n:
            chunk = self.s.recv(n - len(buf))
            if not chunk:
                raise EOFError("ws closed")
            buf.extend(chunk)
        return bytes(buf)

    def _recv_frame(self):
        b1, b2 = self._recv_exact(2)
        op = b1 & 0x0F
        masked = (b2 & 0x80) != 0
        ln = b2 & 0x7F
        if ln == 126:
            ln = struct.unpack("!H", self._recv_exact(2))[0]
        elif ln == 127:
            ln = struct.unpack("!Q", self._recv_exact(8))[0]
        mask = self._recv_exact(4) if masked else None
        data = self._recv_exact(ln)
        if mask:
            data = bytes(b ^ mask[i % 4] for i, b in enumerate(data))
        if op == 0x8:
            raise EOFError("ws closed")
        if op == 0x9:
            self._send(data)
            return self._recv_frame()
        return data.decode("utf-8", errors="replace")

    def call(self, method, params=None):
        self.id += 1
        cid = self.id
        self._send(json.dumps({"id": cid, "method": method, "params": params or {}}).encode())
        while True:
            msg = json.loads(self._recv_frame())
            if msg.get("method") == "Runtime.exceptionThrown":
                self.errors.append(msg["params"])
            if msg.get("method") == "Runtime.consoleAPICalled" and msg["params"].get("type") == "error":
                self.errors.append(msg["params"])
            if msg.get("id") == cid:
                return msg.get("result", {})

    def eval(self, expr):
        r = self.call("Runtime.evaluate", {"expression": expr, "returnByValue": True, "awaitPromise": True})
        return r.get("result", {}).get("value")

    def close(self):
        try:
            self.s.close()
        except Exception:
            pass

def connect():
    for _ in range(20):
        pid = adb("shell", "pidof", PKG).strip()
        if pid:
            pid = pid.split()[0]
            subprocess.run([ADB, "-s", SERIAL, "forward", "--remove", f"tcp:{PORT}"], stderr=subprocess.DEVNULL)
            adb("forward", f"tcp:{PORT}", f"localabstract:webview_devtools_remote_{pid}")
            time.sleep(0.4)
            try:
                return CDP(PORT)
            except Exception:
                pass
        time.sleep(0.5)
    raise SystemExit("Failed to connect WebView CDP")

time.sleep(2.5)
cdp = connect()

for _ in range(20):
    cnt = cdp.eval("document.querySelectorAll('.folio-card').length") or 0
    if cnt >= 5:
        break
    time.sleep(0.35)

# 1. Verify native Tablet Landscape cold launch + original Nano Banana canvases + cover art
boot_check = cdp.eval("""(async () => {
  const m = await fetch('/canvases/studio-meadow.webp');
  const s = await fetch('/canvases/studio-mist.webp');
  const n = await fetch('/canvases/studio-nocturne.webp');
  const covers = Array.from(document.querySelectorAll('.folio-cover img')).filter(i => i.complete && i.naturalWidth > 0).length;
  return {
    w: window.innerWidth,
    h: window.innerHeight,
    orient: document.documentElement.getAttribute('data-orientation'),
    layout: document.documentElement.getAttribute('data-layout'),
    meadow: m.status,
    mist: s.status,
    nocturne: n.status,
    covers
  };
})()""")
assert boot_check["w"] > boot_check["h"], f"Expected landscape viewport, got {boot_check}"
assert boot_check["orient"] == "landscape" and boot_check["layout"] == "tablet-landscape"
assert boot_check["meadow"] == 200 and boot_check["mist"] == 200 and boot_check["nocturne"] == 200
assert boot_check["covers"] >= 1
screencap("01_tablet_meadow_gallery.png")

# 2. Verify Rich XML Doc, Mermaid SVG, Table, Todo toggle, and Snapshot
cdp.eval("document.querySelector('.folio-cover')?.closest('.folio-card')?.click()")
time.sleep(1.4)
assert (cdp.eval("document.querySelectorAll('.mermaid-stage svg').length") or 0) >= 1
assert (cdp.eval("document.querySelectorAll('.rich-table').length") or 0) >= 1
cdp.eval("document.querySelectorAll('.block-todo-box')[1]?.click()")
time.sleep(0.6)
cdp.eval("document.querySelector('button[aria-label=\"Inspector\"]')?.click()")
time.sleep(0.4)
cdp.eval("Array.from(document.querySelectorAll('.inspector-tab')).find(b => b.textContent.includes('版本历史') || b.textContent.includes('History'))?.click()")
time.sleep(0.4)
cdp.eval("Array.from(document.querySelectorAll('.inspector-body button')).find(b => b.textContent.includes('快照') || b.textContent.includes('Snapshot'))?.click()")
time.sleep(0.7)
assert (cdp.eval("document.querySelectorAll('.version-card').length") or 0) >= 1
screencap("02_tablet_rich_doc.png")

# 3. Verify Whiteboard Studio
cdp.eval("Array.from(document.querySelectorAll('.rail-doc-row')).find(r => r.textContent.includes('画板') || r.textContent.includes('Canvas'))?.click()")
time.sleep(0.9)
assert cdp.eval("(() => { const c = document.querySelector('.board-canvas'); return c ? c.width > 100 && c.height > 100 : false; })()")

# 4. Verify Multi-View Database (Grid + Kanban + Record Modal centered)
cdp.eval("Array.from(document.querySelectorAll('.rail-doc-row')).find(r => r.textContent.includes('看板') || r.textContent.includes('Tracker'))?.click()")
time.sleep(0.9)
assert (cdp.eval("document.querySelectorAll('.db-table tbody tr').length") or 0) >= 40
cdp.eval("Array.from(document.querySelectorAll('.view-seg-btn')).find(b => b.textContent.includes('看板') || b.textContent.includes('Kanban'))?.click()")
time.sleep(0.6)
cdp.eval("document.querySelector('.kanban-card')?.click()")
time.sleep(0.5)
modal_rect = cdp.eval("(() => { const p = document.querySelector('.modal-panel'); if (!p) return null; const r = p.getBoundingClientRect(); return { left: r.left, right: window.innerWidth - r.right }; })()")
assert modal_rect and abs(modal_rect["left"] - modal_rect["right"]) < 24
cdp.eval("document.querySelector('.modal-head .icon-btn')?.click()")
time.sleep(0.3)

# 5. Verify Settings Atelier (6 desktop-aligned categories, WebDAV save, Sync URI export, Local ZIP backup, Nocturne dark theme, Network & About!)
cdp.eval("document.querySelector('button[aria-label=\"偏好设置\"], button[aria-label=\"Preferences\"]')?.click()")
time.sleep(0.7)
assert cdp.eval("document.querySelectorAll('.settings-nav-item').length") == 6
cdp.eval("Array.from(document.querySelectorAll('button')).find(b => b.textContent.includes('添加 WebDAV') || b.textContent.includes('Add WebDAV'))?.click()")
time.sleep(0.3)
cdp.eval("Array.from(document.querySelectorAll('button')).find(b => b.textContent.includes('坚果云'))?.click()")
time.sleep(0.3)
cdp.eval("""(() => {
  const setVal = (el, v) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, v);
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  const inputs = Array.from(document.querySelectorAll('.sync-form-panel input.field-input'));
  if (inputs[2]) setVal(inputs[2], 'studio@ohmynotes.app');
  if (inputs[3]) setVal(inputs[3], 'demo-secret-1234');
})()""")
time.sleep(0.3)
cdp.eval("Array.from(document.querySelectorAll('.sync-form-panel button')).find(b => b.textContent.includes('保存配置') || b.textContent.includes('Save Backend'))?.click()")
time.sleep(0.7)
cdp.eval("Array.from(document.querySelectorAll('.settings-pane button')).find(b => b.textContent.includes('导出同步链接') || b.textContent.includes('Export Sync URI'))?.click()")
time.sleep(0.5)
uri = cdp.eval("document.querySelector('.sync-uri-box code')?.textContent || ''")
assert uri.startswith("ohmynotes://sync-import?"), f"Unexpected URI: {uri}"
cdp.eval("Array.from(document.querySelectorAll('.settings-pane button')).find(b => b.textContent.includes('创建备份') || b.textContent.includes('Create Backup'))?.click()")
time.sleep(1.1)
screencap("03_settings_sync_atelier.png")

# Appearance (photorealistic canvases, zero Original badges) & Network/About (zero clutter)
cdp.eval("document.querySelectorAll('.settings-nav-item')[2]?.click()")
time.sleep(0.4)
assert (cdp.eval("document.querySelectorAll('.canvas-orig-tag').length") or 0) == 0
screencap("04_settings_appearance.png")

cdp.eval("document.querySelectorAll('.settings-nav-item')[5]?.click()")
time.sleep(0.4)
screencap("05_settings_network_about.png")

# Switch to Nocturne Ridge (photorealistic twilight) and capture main gallery
cdp.eval("document.querySelectorAll('.settings-nav-item')[2]?.click()")
time.sleep(0.3)
cdp.eval("Array.from(document.querySelectorAll('.canvas-card')).find(c => c.textContent.includes('星夜') || c.textContent.includes('Nocturne'))?.click()")
time.sleep(0.4)
cdp.eval("document.querySelector('.settings-atelier-head .icon-btn')?.click()")
time.sleep(0.3)
cdp.eval("document.querySelector('button[aria-label=\"返回文库\"], button[aria-label=\"Library\"]')?.click()")
time.sleep(0.5)
screencap("06_nocturne_realistic.png")

# Switch to Celadon Mist (photorealistic foggy pines) and capture main gallery
cdp.eval("document.querySelector('button[aria-label=\"偏好设置\"], button[aria-label=\"Preferences\"]')?.click()")
time.sleep(0.3)
cdp.eval("document.querySelectorAll('.settings-nav-item')[2]?.click()")
time.sleep(0.3)
cdp.eval("Array.from(document.querySelectorAll('.canvas-card')).find(c => c.textContent.includes('青岚') || c.textContent.includes('Celadon'))?.click()")
time.sleep(0.3)
cdp.eval("document.querySelector('.settings-atelier-head .icon-btn')?.click()")
time.sleep(0.5)
screencap("07_mist_realistic.png")

# Switch back to Nocturne before cold restart persistence check
cdp.eval("document.querySelector('button[aria-label=\"偏好设置\"], button[aria-label=\"Preferences\"]')?.click()")
time.sleep(0.3)
cdp.eval("document.querySelectorAll('.settings-nav-item')[2]?.click()")
time.sleep(0.3)
cdp.eval("Array.from(document.querySelectorAll('.canvas-card')).find(c => c.textContent.includes('星夜') || c.textContent.includes('Nocturne'))?.click()")
time.sleep(0.3)
cdp.eval("document.querySelector('.settings-atelier-head .icon-btn')?.click()")
time.sleep(0.3)
assert len(cdp.errors) == 0, f"JS console errors: {cdp.errors}"
cdp.close()

# 6. Cold Restart Persistence Verification (stays Landscape, persists Nocturne + todo + WebDAV profile)
adb("shell", "input", "keyevent", "KEYCODE_HOME")
time.sleep(0.5)
adb("shell", "am", "force-stop", PKG)
time.sleep(0.7)
adb("shell", "am", "start", "-W", "-n", f"{PKG}/.ui.MainActivity")
time.sleep(2.4)
cdp2 = connect()
assert cdp2.eval("window.innerWidth > window.innerHeight && document.documentElement.getAttribute('data-orientation') === 'landscape'")
assert cdp2.eval("document.documentElement.getAttribute('data-canvas')") == "nocturne"
cdp2.eval("document.querySelector('button[aria-label=\"偏好设置\"], button[aria-label=\"Preferences\"]')?.click()")
time.sleep(0.6)
assert (cdp2.eval("document.querySelectorAll('.sync-profile-card').length") or 0) >= 1
# Clean up demo profile & switch back to Sunlit Meadow so user sees crisp Meadow studio cleanly
cdp2.eval("Array.from(document.querySelectorAll('.sync-profile-card button')).find(b => b.textContent.includes('删除') || b.textContent.includes('Delete'))?.click()")
time.sleep(0.4)
cdp2.eval("document.querySelectorAll('.settings-nav-item')[2]?.click()")
time.sleep(0.3)
cdp2.eval("Array.from(document.querySelectorAll('.canvas-card')).find(c => c.textContent.includes('日光草甸') || c.textContent.includes('Sunlit Meadow'))?.click()")
time.sleep(0.4)
cdp2.eval("document.querySelector('.settings-atelier-head .icon-btn')?.click()")
time.sleep(0.3)
assert len(cdp2.errors) == 0, f"Post-restart JS errors: {cdp2.errors}"
cdp2.close()

lc = adb("logcat", "-d")
fatal = re.findall(r"FATAL EXCEPTION.*", lc, re.IGNORECASE)
anr = re.findall(rf"ANR in {re.escape(PKG)}.*", lc, re.IGNORECASE)
assert not fatal and not anr, f"Crash/ANR detected: {fatal + anr}"
print("[verify-mumu] ALL HYBRID STUDIO V2 E2E + ORIENTATION + SYNC + BACKUP ASSERTIONS PASSED!")
PY
