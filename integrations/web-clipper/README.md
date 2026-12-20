# Oh My Notes Web Clipper (MV3)

Lightweight zero-dependency Manifest V3 browser extension that hands the active tab (or selected DOM fragment) directly to Oh My Notes via `ohmynotes://clip`.

## Permissions

- `activeTab` & `scripting`: read the current tab URL, title, and selection only when you open the popup.
- `clipboardWrite`: copy selected or rendered DOM HTML when clipping in Selection / Full Page mode.
- Zero background workers, zero local HTTP daemons, zero telemetry.

## Load Unpacked (Chrome / Edge / Brave / Arc)

1. Open `chrome://extensions` (or `edge://extensions`).
2. Enable **Developer mode**.
3. Click **Load unpacked** and select `integrations/web-clipper/`.
4. Press `Alt+Shift+C` (or click the toolbar icon) on any web page to clip it to Oh My Notes.

## Firefox (MV3)

Open `about:debugging#/runtime/this-firefox`, click **Load Temporary Add-on…**, and select `integrations/web-clipper/manifest.json`.
