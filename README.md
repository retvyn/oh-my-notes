<p align="center">
  <img src="assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes icon">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Fast, local-first notes that live as real files on your computer.</b><br>
  A native Rust + GPUI desktop workspace for macOS and Windows — rich Markdown, hand-drawn annotations, Excalidraw whiteboards, SQLite databases, colorful Spaces, and AI agent tools. Free, open source, and zero telemetry.
</p>

<p align="center">
  English · <a href="README.zh-CN.md">简体中文</a> · <a href="docs/readme/README.zh-TW.md">繁體中文</a> · <a href="docs/readme/README.ja.md">日本語</a> · <a href="docs/readme/README.ko.md">한국어</a> · <a href="docs/readme/README.es.md">Español</a> · <a href="docs/readme/README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="Latest release"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI status"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64-lightgrey" alt="macOS arm64 and Intel, Windows x64 and ARM64">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Built with Rust and GPUI">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT license"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-macos.svg" height="54" alt="Download for macOS — Apple Silicon and Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-windows.svg" height="54" alt="Download for Windows — x64 and ARM64"></a>
</p>

<p align="center">
  <a href="#download"><b>Download</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#sync-and-backup">Sync</a> ·
  <a href="#work-with-ai-agents">AI Agents</a> ·
  <a href="#performance-and-architecture">Performance</a> ·
  <a href="docs/BUILD_PLATFORMS.md">Build &amp; Packaging</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p align="center">
  <img src="docs/images/readme-home.webp" width="100%" alt="Oh-My-Notes desktop window with a frosted translucent sidebar listing folders and a folder overview showing stacked note cards with cover thumbnails.">
</p>

> [!NOTE]
> Oh-My-Notes is in **beta** and evolving quickly. If you hit a bug or have a suggestion, please [open an issue](https://github.com/retvyn/oh-my-notes/issues). For now we prefer issues over unsolicited pull requests so we can keep review bandwidth focused.

## Why Oh-My-Notes

- **Plain files, zero lock-in.** Every sidebar folder is a real directory on disk: `.md` for Markdown, `.xml` for rich DocxXML documents, `.excalidraw` for whiteboards, and `.sqlite` for databases. Open existing folders in place alongside Obsidian, VS Code, or Git — if you ever move on, every file stays right where it is.
- **Native 120 Hz GPU speed.** The entire interface is drawn directly on the GPU with Rust and [GPUI](https://www.gpui.rs/) — no Electron, no WebView wrapper. In a one-million-character document, typing averages `5.06 ms` per frame (well within an `8.3 ms` 120 Hz budget).
- **Spaces, tabs, and split panes.** Group top-level folders into colorful **Spaces** with **Global Favorites**, organize active work across browser-style tabs, horizontal/vertical split panes, and multiple windows, or switch into Focus, Typewriter, Reading, or **Vim** mode.
- **Write, annotate, draw, and query together.** Live Markdown formatting, 12 hand-drawn text annotations, offline KaTeX math and Mermaid diagrams, embedded Excalidraw whiteboards, and SQLite databases live side by side in one fast binary.
- **Private by default — zero telemetry.** No account, no official hosted cloud, local-only crash logs, and zero background phone-home. Update checks, self-hosted sync, and optional font downloads remain off unless you explicitly configure them.

## Features

### Write and annotate

<p align="center">
  <img src="docs/images/readme-write.webp" width="100%" alt="A note open in Oh-My-Notes showing headings, an embedded illustration, and native inline and block KaTeX math equations.">
</p>

- **Live Markdown and rich documents:** Type `#`, `-`, `[]`, or `>` to format on the fly, or open the `/` menu for headings (`H1`–`H9`), lists, to-dos, quotes, callouts, multi-column layouts, tables with merged cells, syntax-highlighted code blocks, covers, document properties, outline/TOC, subpages, reminders, countdowns, and inline comments. Mention another note or use `[[wikilinks]]` with automatic backlinks. Rich notes store in Feishu/Lark DocxXML format and preserve structure when pasting from HTML or Feishu.
- **12 hand-drawn text annotations:** Mark passages with Wavy, Circle, Highlight, Underline, Line, Dotted, Double, Strike, Cross, Arrow, Bracket, or Box strokes in 7 palette colors, with smooth draw-in animations that respect Reduce Motion.
- **Offline KaTeX math and Mermaid diagrams:** Both inline/block LaTeX equations (`katex-rs`) and native Rust Mermaid diagrams (`pele-rs`) render offline and adapt automatically to your light/dark palette.
- **Writing modes, Vim mode, and native proofing:** Switch on Focus Mode, Typewriter Mode, Paragraph Focus (`⌘⇧F`), Reading Mode, Smooth Caret, or text-only zoom. Press `⌘⇧J` (`Ctrl+Shift+J`) for **Vim Mode** (Normal, Insert, and Visual modes, block caret, Flash jump targets, Which-Key hints, and automatic IME-off in Normal mode). Opt-in **native macOS and Windows spell & grammar checking** auto-detects languages with a local custom dictionary.

### Draw on infinite boards

<p align="center">
  <img src="docs/images/readme-board.webp" width="100%" alt="An Oh-My-Notes whiteboard combining diagrams, charts, photos, handwritten labels, frames, connecting arrows, and sticky notes.">
</p>

Embed an Excalidraw-compatible whiteboard inside any note or keep it as a standalone `.excalidraw` file that opens cleanly on excalidraw.com. Includes shapes, AutoShape, smart-binding arrows, freehand drawing, text, sticky notes, frames, images, crop, lasso, bucket fill, laser pointer, eyedropper, flowchart shortcuts, Mermaid-to-board conversion, and shape libraries. A hybrid GPUI + `vello_cpu` renderer keeps boards smooth at 10,000+ shapes with trackpad pinch-to-zoom.

### Spaces, tabs, split panes, and real folders

- **Colorful Spaces and Global Favorites:** Give each top-level folder its own accent color, tint intensity, and icon/emoji; switch Spaces instantly with `⌃⌘1`–`⌃⌘9` (macOS) or `Alt+1`–`Alt+9` (Windows), and pin **Global Favorites** across Spaces.
- **Tabs, splits, and windows:** Work across pinned tabs (`⌘T`, `⌘⇧T` to reopen closed tabs, `⌘1`–`⌘9`), horizontal and vertical split panes with draggable dividers, multiple independent windows, Always-on-Top, and macOS global Quick Notes (`⌥ Space`).
- **Real-folder browsing and search:** Inspect folders as stacked note-card decks or sortable list views, nest folders freely with undoable drag-and-drop, open standalone `.md` files in place, search titles and full text with `⌘J`, find and replace with regex, and keep deleted items in Trash for as many days as you choose.

### Structured SQLite databases

Store structured records in local `.sqlite` databases — or open any folder directly as a **folder-as-database** view. Supports **23 field types** (text, single/multi select, person, date, attachment, number, checkbox, URL, formula, lookup, auto number, phone, email, location, barcode, progress, currency, rating, relation link, created/modified time, and **Note**, where every cell is a real note), with filtering, sorting, grouping, column aggregations, and CSV import.

### Native glass, themes, and 10 languages

- **Liquid Glass and translucent chrome:** Native macOS Liquid Glass / Vibrancy and Windows DWM backing with an adjustable glass opacity slider and optional whole-app translucency (automatically opaque in fullscreen).
- **Document themes, paper tones, and CSS:** Choose from 4 built-in themes (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **Paper Tones** (**Default**, **Warm**, **Sepia**, **Sage**, **Slate**), automatic adaptive Dark Mode (`⌃⌘D`), customizable UI/document/code fonts, or drop in live-reloading custom CSS ([docs/THEMES.md](docs/THEMES.md)).
- **10 UI languages and rebindable keys:** English, Simplified Chinese, Traditional Chinese, Japanese, Korean, French, Spanish, Arabic (full RTL & shaping), Turkish, and Vietnamese. Press `⌘ /` (`Ctrl + /`) to inspect, rebind, or clear any shortcut.

### Import, export, and version history

- **Non-destructive import:** **File › Import from Another App…** auto-discovers local **Obsidian** (preserving `[[wikilinks]]`), **Logseq**, **iA Writer**, **Typora**, and **SiYuan** workspaces (converting SiYuan databases into tables), or imports any Markdown folder without touching the originals.
- **Export:** Export notes to Markdown, HTML, SVG (boards), PDF, or send straight to Print.
- **Local version history & housekeeping:** Every save records automatic snapshots (20 by default, up to 30) with inline diff view, custom version names, and one-click restore; scan for unused attachments in Settings › Sync or via `omn assets clean`.

## Download

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-macos.svg" height="54" alt="Download for macOS — Apple Silicon and Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-windows.svg" height="54" alt="Download for Windows — x64 and ARM64"></a>
</p>

| Platform | Architecture | Packages | Requirements |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13 or later |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13 or later |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809) or later |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS (Apple Silicon & Intel):** Open the matching `.dmg`, drag **Oh My Notes** onto Applications, and launch from Applications. The `.zip` contains the same `.app` bundle.
- **Windows (`x64` & `ARM64` installer):** Run `-setup.exe`. By default it installs per-user, adds `omn.exe` to your `PATH`, and uninstalling never deletes your notes. If SmartScreen prompts on first launch, click **More info → Run anyway**.
- **Windows (`x64` & `ARM64` portable):** Unpack `-portable.zip` and run `oh_my_notes.exe`. Settings, logs, and caches stay in a `data/` folder beside the binary while your library remains wherever you choose.

All release binaries and `SHA256SUMS.txt` checksums are published on [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases). To build or package from source on any of the four targets, see [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md).

On first launch, Oh-My-Notes opens an **Oh My Notes** folder in your Documents with an interactive **Getting started** guide — a ten-minute tour of the main features. Existing notes are never overwritten.

## Sync and backup

Oh-My-Notes does not run an official hosted cloud. You own where your notes are synced and backed up:

1. **Built-in cloud storage sync (`Settings › Sync`):** Connect your own **S3-compatible bucket** (AWS S3, Cloudflare R2, MinIO, Aliyun OSS, Backblaze B2), **WebDAV server** (Nextcloud, Nutstore, NAS), **Google Drive**, **OneDrive**, or **Dropbox** — with optional client-side encryption, configurable conflict strategies, deletion-threshold protection, auto-sync intervals, and QR settings transfer.
2. **Self-hosted Cloudflare Worker:** Deploy a private real-time sync server on your own Cloudflare account (D1 + Durable Objects + optional R2) with end-to-end encryption and block-level history (`omn log`, `omn diff`, `omn blame`, `omn revert`). Deploy from **Settings › Sync › Deploy to Cloudflare**, via `omn sync deploy`, or with the [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) button. Full guide: [cloud/selfhost/README.md](cloud/selfhost/README.md).
3. **Git mirror & folder sync:** Mirror any folder to a Git repository with `omn sync mirror`, or let iCloud Drive, Syncthing, or Git sync your plain files on disk.

## Work with AI agents

The `omn` CLI ships inside the Oh-My-Notes app and edits your library through the same `fdl_core` engine as the desktop UI. It reads outlines and blocks, enforces optimistic locking (`--expect-rev`) and `--dry-run` diffs, rewrites links when notes move, queries and edits databases, boards, and inline comments, executes atomic multi-step JavaScript transactions (`omn run`), and serves an MCP stdio server (`omn mcp` / `omn mcp --app`). Live changes appear immediately in open windows, every edit keeps a version snapshot, and `omn` sends zero telemetry.

1. **Install the agent skill** ([skills/oh-my-notes/SKILL.md](skills/oh-my-notes/SKILL.md), requires Node.js):

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # or -a codex; omit -a to pick interactively
   ```

2. **Put `omn` on your `PATH`:**
   - **macOS:** Click **Settings › Agent › Install Command** inside Oh-My-Notes (links into `~/.local/bin`), or run `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`.
   - **Windows:** The installer adds `omn.exe` to your `PATH` automatically (open a new terminal).
3. **Verify:** `omn ls` lists the folders Oh-My-Notes currently has open.

An agent can perform the entire setup for you — point it to [docs/AGENT_INSTALL.md](docs/AGENT_INSTALL.md) (or inspect [skills/oh-my-notes/references/guide.md](skills/oh-my-notes/references/guide.md)).

### Codex and Claude MCP plugins

Install the Oh-My-Notes plugin to expose the `omn` and `omn_run` tools — and open Oh-My-Notes in a side panel where the host supports MCP Apps:

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

See [integrations/codex/README.md](integrations/codex/README.md) and [integrations/claude/README.md](integrations/claude/README.md) for setup details (including native Windows `omn.exe` MCP configuration).

## Performance and architecture

Frame processing time across 100 consecutive operations in a mixed document of **1,001,307 characters** and 549 chapters:

| Operation | P50 | P95 |
|---|---:|---:|
| Typing | **5.06 ms** | 5.78 ms |
| Backspace | **4.99 ms** | 5.55 ms |
| Scrolling | **2.08 ms** | 4.14 ms |

A 120 Hz display allows `8.3 ms` per frame — even at P95 on a million-character note, headroom remains.

| Metric | Value |
|---|---|
| macOS package | ~18 MB |
| Windows installer | ~14 MB |
| Runtime | Pure native Rust + GPUI — no Electron, no WebView wrapper, no background daemon |

<sub>Measured on Apple M5 Pro / 48 GiB, macOS 26.5, release build. Reproduction scripts, core allocation budget gate (`tools/perf/check_core_budget.py`), and 5-scenario GUI benchmark (`tools/perf/oh_my_notes_bench.py`): [docs/PERFORMANCE.md](docs/PERFORMANCE.md).</sub>

### Workspace crates

| Crate | Path | Purpose |
|---|---|---|
| `oh_my_notes` | `.` | Desktop GPUI application (also serves CLI via `omn` symlink / `--cli`) |
| `fdl_core` | `crates/core` | GPUI-free document, Markdown/DocxXML, SQLite database, board, Mermaid, and sync core |
| `oh_my_notes_cli` | `crates/cli` | Standalone `omn` CLI, JS scripting runtime, and MCP server |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows console shim packaged as `omn.exe` |

## Roadmap

- [x] Rich documents & in-place Markdown editing (headings, callouts, tables, columns, code, properties, comments, backlinks)
- [x] 12 hand-drawn text annotations, offline KaTeX math, and native Rust Mermaid diagrams
- [x] Embedded & standalone Excalidraw whiteboards (10,000+ shapes via `vello_cpu`)
- [x] Colorful Spaces, Global Favorites, multi-window, browser-style tabs, and horizontal/vertical split panes
- [x] SQLite databases (23 field types, grid views, folder-as-database)
- [x] Writing modes (Focus, Typewriter, Paragraph Focus, Reading), Vim mode, and native OS spell & grammar checking
- [x] Native Liquid Glass, 4 built-in themes, 5 paper tones, live CSS themes, and 10 UI languages
- [x] Import from Obsidian, Logseq, SiYuan, Typora, iA Writer, and any Markdown folder
- [x] `omn` CLI, atomic JS scripting, agent skill, and Codex / Claude MCP plugins
- [x] Self-hosted sync (S3, WebDAV, Google Drive, OneDrive, Dropbox, Cloudflare Worker with E2EE, and Git mirror)
- [x] Four first-class desktop targets: macOS Apple Silicon, macOS Intel, Windows x64, Windows ARM64
- [ ] Additional database views (Kanban, Calendar, Gantt, Form)
- [ ] Web clipper

## Contributing

Issues and bug reports are welcome on [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). Build instructions, test tiers, static lint gates (`python3 scripts/lint.py`), and code conventions live in [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md). See everyone who has contributed on the [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors) page.

## License

Source code is licensed under [MIT](LICENSE). Bundled open-source icons in `assets/icons/` (MIT) and `assets/editor-icons/` (MIT / Lucide ISC) carry their original licenses.

The name **Oh-My-Notes** and the app icon are excluded from the MIT license and should be replaced in forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
