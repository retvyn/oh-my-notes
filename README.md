<p align="center">
  <img src="assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes icon">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Fast, local-first notes that live as real files on your device.</b><br>
  A native Rust + GPUI workspace for macOS and Windows — plus a slim Android phone &amp; tablet studio powered by the same Rust core. Rich Markdown, hand-drawn annotations, Excalidraw whiteboards, multi-view SQLite databases, Web Clipper, and AI agent tools. Free, open source, zero telemetry.
</p>

<p align="center">
  English · <a href="README.zh-CN.md">简体中文</a> · <a href="docs/readme/README.zh-TW.md">繁體中文</a> · <a href="docs/readme/README.ja.md">日本語</a> · <a href="docs/readme/README.ko.md">한국어</a> · <a href="docs/readme/README.es.md">Español</a> · <a href="docs/readme/README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="Latest release"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI status"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64%20%7C%20Android%20arm64--v8a%20%26%20Universal-lightgrey" alt="macOS arm64 and Intel, Windows x64 and ARM64, Android arm64-v8a and Universal">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Built with Rust and GPUI">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT license"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-macos.svg" height="54" alt="Download for macOS — Apple Silicon and Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-windows.svg" height="54" alt="Download for Windows — x64 and ARM64"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-android.svg" height="54" alt="Download for Android — arm64-v8a and Universal"></a>
</p>

<p align="center">
  <a href="#download"><b>Download</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#sync-and-backup">Sync</a> ·
  <a href="#work-with-ai-agents">AI Agents</a> ·
  <a href="#performance-and-architecture">Performance</a> ·
  <a href="#contributing">Contributing</a>
</p>

<p align="center">
  <img src="docs/images/readme-home.webp" width="100%" alt="Oh-My-Notes desktop window with a frosted translucent sidebar listing folders and a folder overview showing stacked note cards with cover thumbnails.">
</p>

> [!NOTE]
> Oh-My-Notes is in **beta** and evolving quickly. Please report bugs or ideas on [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) rather than opening unsolicited pull requests.

## Why Oh-My-Notes

- **Plain files, zero lock-in.** Every folder is a real directory on disk (`.md`, `.mdz`, `.xml`, `.excalidraw`, `.sqlite`) — open existing folders in place alongside Obsidian, VS Code, or Git.
- **Native 120 Hz GPU speed.** Built directly on Rust and [GPUI](https://www.gpui.rs/) with no Electron or WebView — `5.06 ms` P50 typing in a 1M-character note (120 Hz budget: `8.3 ms`).
- **Private by default.** No account, no hosted cloud, local-only crash logs, optional XChaCha20-Poly1305 document/folder encryption, and zero telemetry — self-hosted sync, AI rewrite, and font downloads stay off until you opt in, while in-app GitHub Releases updates can be toggled in Settings and never restart without your confirmation.

## Features

### Write, annotate, and code

<p align="center">
  <img src="docs/images/readme-write.webp" width="100%" alt="A note open in Oh-My-Notes showing headings, an embedded illustration, and native inline and block KaTeX math equations.">
</p>

- **Live Markdown & rich docs:** Inline `#`, `-`, `[]`, `>` shortcuts and `/` menu (`H1`–`H9`, lists, to-dos, callouts, columns, merged-cell tables, covers, properties, TOC, subpages, reminders, countdowns, inline comments), plus `@mentions`, `[[wikilinks]]` with backlinks, **`![[page]]` embedded documents** (card or live inline preview/editing), **side-by-side multi-image rows & image annotation**, **format painter**, **multi-cursor editing** (`⌘D` / `Ctrl+D`, `⌥+click`), and DocxXML storage preserving HTML/Feishu pastes.
- **Smart code blocks:** Syntax highlighting, full GFM inline highlighting, in-place switching between rendered GFM Markdown preview and raw source, full horizontal selection & copy on unwrapped blocks, plus remembered language/wrap defaults and automatic language detection on paste.
- **Hand-drawn annotations, offline math & diagrams:** 12 pen/highlight strokes in 7 colors (respecting Reduce Motion), plus offline KaTeX equations (`katex-rs`) and native Rust Mermaid diagrams (`pele-rs`) that adapt to light/dark themes.
- **Writing modes, Vim, proofing & opt-in AI rewrite:** Focus, Typewriter, Paragraph Focus (`⌘⇧F`), Reading, Smooth Caret, **Vim Mode** (`⌘⇧J` / `Ctrl+Shift+J` with Normal/Insert/Visual, Flash jumps, Which-Key, auto IME-off), opt-in macOS/Windows spell & grammar checking, and opt-in **in-app AI inline rewrite** (OpenAI / Anthropic / Gemini / Ollama, BYOK, inline diff & single-step undo, off by default).

### Infinite whiteboards

<p align="center">
  <img src="docs/images/readme-board.webp" width="100%" alt="An Oh-My-Notes whiteboard combining diagrams, charts, photos, handwritten labels, frames, connecting arrows, and sticky notes.">
</p>

Embed Excalidraw-compatible whiteboards in any note or save standalone `.excalidraw` files interoperable with excalidraw.com. Includes **Heptabase-style Note Cards** (place notes on the canvas, connect with arrows, auto-layout, edit live in a slide-over drawer, and extract selections into linked cards), shapes, AutoShape, smart arrows, freehand, sticky notes, frames, image crop, lasso, fill, laser pointer, eyedropper, flowchart shortcuts, Mermaid-to-board conversion, and shape libraries — rendered via hybrid GPUI + `vello_cpu` for smooth 10,000+ shape boards with pinch-to-zoom.

### Multi-view SQLite databases

- **23 field types, inline record bodies & child databases:** Store records in local `.sqlite` files or view any folder as a database, including formula, lookup, relation, progress, rating, **Note** columns (each cell is a real note), **rich body editors inside record detail drawers**, **embedded child databases** inside documents, and CSV import.
- **5 native views:** **Grid**, **Kanban**, **Calendar**, **Gantt**, and **Form** share one **ViewConfig** (filters, sorts, groups, column stats, field visibility/order, view layouts) — also scriptable via `omn table view`.

### Web Clipper

- **In-app (`⌘⇧U` / `Ctrl+Shift+U`):** Readability extraction in **Article**, **Full Page**, or **Bookmark** mode, saving source properties (`source`, `clipped`, `author`, `published`, `site`, `tags`) and caching remote images into local `.assets/`.
- **CLI & deep link:** Clip URLs or piped HTML via `omn clip <url>` (`--mode`, `--in`, `--tag`, `--no-images`, `--kind doc|md`, `--html -`), or hand off pages via `ohmynotes://clip`.
- **Zero-build browser extension:** Load the Manifest V3 extension from [integrations/web-clipper/](integrations/web-clipper/README.md) in Chrome, Edge, Brave, Arc, or Firefox (`Alt+Shift+C`) — no background workers, local daemon, or telemetry.

### Spaces, appearance, and library tools

- **Spaces, tabs, outline & reading position:** Color-coded **Spaces** (`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`) with **Global Favorites**, pinned tabs (`⌘T` / `⌘⇧T`), draggable horizontal/vertical splits, multi-window, Always-on-Top, macOS Quick Notes (`⌥ Space`), **per-document reading position restore** across desktop and Android (or clean top-start on first open, including progressive-loaded large Markdown files), and a **document outline** that opens expanded beside text when space allows, tucks unobtrusively on narrow/split panes (with on-demand floating view), remembers your choice, and offers a global default setting (**Last used** / **Expanded** / **Collapsed**).
- **Real folders, search & protection:** Stacked card decks or sortable lists, nested folders with undoable drag-and-drop, in-place `.md` and `.mdz` editing, active-space full-text search (`⌘J`) with sidebar reveal, regex find/replace, **document & folder locking** (OS read-only protection), **XChaCha20-Poly1305 document & folder encryption** (excluded from search/previews while locked, with idle auto-lock), and configurable Trash retention.
- **Native glass, atmospheres, themes & 10 languages:** macOS Liquid Glass / Vibrancy & Windows DWM translucency, 6 **Workbench Atmospheres** (**Sunlit Meadow**, **Celadon Mist**, **Warm Paper**, **Crisp Studio**, **Obsidian Night**, **Nocturne Ridge**) with photorealistic backdrops synchronized across desktop and Android, 4 document themes (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **Paper Tones**, adaptive Dark Mode (`⌃⌘D`), live custom CSS ([docs/THEMES.md](docs/THEMES.md)), 10 UI languages (including RTL Arabic), and rebindable shortcuts (`⌘ /`).
- **Import, export & history:** Non-destructive import from **Obsidian**, **Logseq**, **iA Writer**, **Typora**, **SiYuan**, or any Markdown folder; export to **Word (`.docx`)**, **EPUB (`.epub`)**, self-contained **`.mdz`** archives, Markdown, HTML, SVG, PDF, or Print; automatic local snapshots with configurable retention (kept indefinitely by default), optional storage-backend-first version history with configurable local offline copies and inline diff/restore, and `omn assets clean`.

## Download

| Platform | Architecture | Packages (`oh-my-notes-<version>-*`) | Requirements |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `macos-arm64.dmg` · `macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `macos-x86_64.dmg` · `macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `windows-x64-setup.exe` · `windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `windows-arm64-setup.exe` · `windows-arm64-portable.zip` | Windows 10/11 ARM64 |
| **Android** | `arm64-v8a` *(Recommended)* | `android-arm64-v8a.apk` | Android 8.0+ (API 26+) |
| **Android** | Universal (`arm64-v8a`, `armeabi-v7a`, `x86_64`) | `android-universal.apk` | Android 8.0+ (API 26+) |

- **macOS:** Open the matching `.dmg` and drag **Oh My Notes** to Applications (`.zip` contains the same `.app`).
- **Windows installer (`-setup.exe`):** Installs per-user, adds `omn.exe` to `PATH`, and never deletes notes on uninstall (click **More info → Run anyway** if SmartScreen prompts).
- **Windows portable (`-portable.zip`):** Extract and run `oh_my_notes.exe`; settings and caches live beside it in `data/`.
- **Android (`.apk`):** Install `android-arm64-v8a.apk` (~8.7 MB) on modern 64-bit ARM phones and tablets, or `android-universal.apk` (~21 MB) for 32-bit ARM / `x86_64` devices and emulators. Shares the same `fdl_core` engine with automatic phone/tablet orientation layout, tactile pocket folder cards, GPU-accelerated segmented controls, momentum-driven draggable sheets & edge-swipe drawer, LIFO Back/Escape navigation, adaptive dark-mode 120 Hz canvas whiteboards, desktop-metadata-preserving rich docs, SQLite databases, WebDAV/S3/Cloudflare sync, and local Zip64 backup.

Binaries and `SHA256SUMS.txt` are published on [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases). Desktop builds (macOS `.app`, Windows installer & portable) support SHA-256-verified **in-app self-updates** directly from GitHub Releases with an **Automatic updates** toggle in Settings (`Settings › About` & `Settings › Network & Privacy`), and always wait for you to click **Restart to Update** (saving open documents first, never auto-restarting). First launch opens an **Oh My Notes** folder in Documents with an interactive **Getting started** guide without touching existing files.

## Sync and backup

Choose how you sync and back up — no official hosted cloud:

1. **Built-in cloud sync (`Settings › Sync & Backup`):** Bring your own **S3-compatible bucket** (S3, R2, MinIO, Aliyun OSS, B2), **WebDAV** (Nextcloud, Nutstore, NAS), **Google Drive** (My Drive, Shared Drives, or hidden `appDataFolder`, with remote folder browsing/creation and link or ID paste), **OneDrive**, or **Dropbox** — featuring non-blocking background sync with cooperative cancellation and live progress, O(changes) 1-request incremental delta sync (Google Drive `/changes`, OneDrive `/delta`, Dropbox cursors, WebDAV RFC 6578 `sync-collection`), 6-way parallel transfers & document-first folder-by-folder streaming sync, constant-memory end-to-end byte-streaming transfers & chunked E2EE for multi-hundred-MB/GB attachments (with S3 Multipart Upload and TLS `close_notify`/EOF fresh-connection retries), conditional `If-Match`/version conflict checks, upload integrity & backend-native hash verification (including S3 multipart ETag and OneDrive `quickXorHash`, with bounded streaming fallback where remote hashes are unavailable), iCloud placeholder & WAL-safe SQLite snapshot protection, shared desktop/CLI space bindings, Android scheduled/on-save auto-sync and remote version history restore, optional storage-backend-first version history with post-upload local trimming and offline fallback, conflict policies, bulk-delete guard, and QR config transfer.
2. **Local full backup (`Settings › Sync & Backup`):** Archive all note spaces and non-secret app config as atomic Zip64 snapshots to any local folder (ideal for iCloud Drive, locally mounted OneDrive, or a NAS without configuring a remote backend), with scheduled auto-backups, configurable max retention (Unlimited by default, auto-pruning oldest archives), and a **Backup File Manager** for deletion or restore with pre-restore safety snapshots and cross-machine path relocation.
3. **Self-hosted Cloudflare Worker:** Private real-time sync on your own Cloudflare account (D1 + Durable Objects + optional R2) with E2EE and block-level history (`omn log`, `omn diff`, `omn blame`, `omn revert`). Deploy via **Settings › Sync & Backup**, `omn sync deploy`, or [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) — see [cloud/selfhost/README.md](cloud/selfhost/README.md).
4. **Git mirror & folder sync:** Mirror any folder to Git with `omn sync mirror`, or sync plain files via iCloud Drive, Syncthing, or Git.

## Work with AI agents

The bundled `omn` CLI shares `fdl_core` with the desktop app for outline/block edits (`--expect-rev`, `--dry-run`), web clipping, database views, boards, comments, atomic JS transactions (`omn run`), and stdio MCP (`omn mcp`) — streaming live into open windows with automatic snapshots.

1. **Install the agent skill** ([skills/oh-my-notes/SKILL.md](skills/oh-my-notes/SKILL.md), requires Node.js):

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # or -a codex; omit -a to pick interactively
   ```

2. **Add `omn` to `PATH`:** On macOS click **Settings › Agent › Install Command** (or `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`); on Windows the installer adds `omn.exe` automatically.
3. **Verify:** Run `omn ls` to list open folders. Agents can self-install via [docs/AGENT_INSTALL.md](docs/AGENT_INSTALL.md) (full reference: [skills/oh-my-notes/references/guide.md](skills/oh-my-notes/references/guide.md)).

### Codex and Claude MCP plugins

Expose the `omn` and `omn_run` stdio MCP tools directly to Codex and Claude:

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

See [integrations/codex/README.md](integrations/codex/README.md) and [integrations/claude/README.md](integrations/claude/README.md) (including Windows `omn.exe` setup).

## Performance and architecture

Frame time across 100 consecutive operations in a **1,001,307-character**, 549-chapter mixed document (120 Hz budget: `8.3 ms`):

| Operation | P50 | P95 |
|---|---:|---:|
| Typing | **5.06 ms** | 5.78 ms |
| Backspace | **4.99 ms** | 5.55 ms |
| Scrolling | **2.08 ms** | 4.14 ms |

**Footprint:** ~26 MB macOS `arm64` DMG · ~27 MB Windows `x64` installer · ~8.7 MB Android `arm64-v8a` APK · zero background daemon.

**Core engine & verification:** Zero-allocation SIMD search (~0.09–0.11 ms on 1.35 MB docs; 26× faster CJK / 5× faster ASCII), Myers diff (up to 35× faster), single-block mark toggling (>1,000× faster), ~1.3 GB/s local Zip64 backups with path/symlink restore containment and SQLite WAL sidecar cleanup, bounded XML depth/span parsing, non-blocking MCP stdin isolation, signed-update & bundle/external-link desktop guards, allowlist-based Android WebView CSP & XSS/SVG sanitization with origin-sandboxed library serving and race-safe editing/version-restore paths, plus **115 Z3 formal invariant proofs** (`formal/z3/verify.sh`), idempotency & bug-history property tests, and 15 static hygiene gates (`python3 scripts/lint.py`).

<sub>Measured on Apple M5 Pro / 48 GiB, macOS 26.5, release build. Deterministic core allocation & latency budget gate: `python3 tools/perf/check_core_budget.py`; full verification suite: `python3 scripts/check.py --full`.</sub>

### Workspace crates

| Crate | Path | Purpose |
|---|---|---|
| `oh_my_notes` | `.` | Desktop GPUI application (also serves CLI via `omn` symlink / `--cli`) |
| `fdl_core` | `crates/core` | GPUI-free document, Markdown/DocxXML, SQLite database, board, Mermaid, Web Clipper, and sync/backup core |
| `oh_my_notes_cli` | `crates/cli` | Standalone `omn` CLI, JS scripting runtime, and MCP server |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows console shim packaged as `omn.exe` |
| `oh_my_notes_android` | `crates/android` | Android JNI native core (`cdylib`) powering the Android phone & tablet app (`android/` + `android-web/`) |

## Contributing

Bug reports and feature requests belong on [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). Local verification runs via `python3 scripts/lint.py`, `bash formal/z3/verify.sh`, and `python3 scripts/check.py --full`. See all [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## License

Source code is licensed under [MIT](LICENSE); bundled icons in `assets/icons/` (MIT) and `assets/editor-icons/` (MIT / Lucide ISC) keep their original licenses. The **Oh-My-Notes** name and app icon are excluded from the MIT license and must be replaced in forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
