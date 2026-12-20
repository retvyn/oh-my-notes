<p align="center">
  <img src="assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes icon">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Fast, local-first notes that live as real files on your computer.</b><br>
  A native Rust + GPUI workspace for macOS and Windows — rich Markdown, hand-drawn annotations, Excalidraw whiteboards, multi-view SQLite databases, Web Clipper, and AI agent tools. Free, open source, zero telemetry.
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
> Oh-My-Notes is in **beta** and evolving quickly. Please report bugs or ideas on [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) rather than opening unsolicited pull requests.

## Why Oh-My-Notes

- **Plain files, zero lock-in.** Every folder is a real directory on disk (`.md`, `.xml`, `.excalidraw`, `.sqlite`) — open existing folders in place alongside Obsidian, VS Code, or Git.
- **Native 120 Hz GPU speed.** Built directly on Rust and [GPUI](https://www.gpui.rs/) with no Electron or WebView; typing in a 1M-character note averages `5.06 ms` per frame (under an `8.3 ms` 120 Hz budget).
- **All-in-one local workspace.** Notes, hand-drawn annotations, offline KaTeX/Mermaid, Excalidraw boards, 5-view SQLite databases, Web Clipper, and Spaces live in one lightweight native app.
- **Private by default.** No account, no official cloud, local-only crash logs, and zero telemetry — updates, self-hosted sync, and font downloads stay off until you opt in.

## Features

### Write, annotate, and code

<p align="center">
  <img src="docs/images/readme-write.webp" width="100%" alt="A note open in Oh-My-Notes showing headings, an embedded illustration, and native inline and block KaTeX math equations.">
</p>

- **Live Markdown & rich docs:** Format inline with `#`, `-`, `[]`, `>` or the `/` menu (`H1`–`H9`, lists, to-dos, callouts, columns, merged-cell tables, covers, properties, outline/TOC, subpages, reminders, countdowns, inline comments). Supports `@mentions`, `[[wikilinks]]` with backlinks, and DocxXML storage preserving HTML/Feishu pastes.
- **Smart code blocks:** Syntax highlighting with live GFM Markdown preview (click-to-edit source & preview toggle) and full GFM inline highlighting, remembered language/wrap defaults across new blocks, and automatic language detection on paste.
- **Hand-drawn annotations, offline math & diagrams:** 12 pen/highlight strokes in 7 colors (respecting Reduce Motion), plus offline KaTeX equations (`katex-rs`) and native Rust Mermaid diagrams (`pele-rs`) that adapt to light/dark themes.
- **Writing modes, Vim & native proofing:** Focus, Typewriter, Paragraph Focus (`⌘⇧F`), Reading, Smooth Caret, **Vim Mode** (`⌘⇧J` / `Ctrl+Shift+J` with Normal/Insert/Visual, Flash jumps, Which-Key, auto IME-off), and opt-in macOS/Windows spell & grammar checking.

### Infinite whiteboards

<p align="center">
  <img src="docs/images/readme-board.webp" width="100%" alt="An Oh-My-Notes whiteboard combining diagrams, charts, photos, handwritten labels, frames, connecting arrows, and sticky notes.">
</p>

Embed Excalidraw-compatible whiteboards in any note or save standalone `.excalidraw` files interoperable with excalidraw.com. Includes shapes, AutoShape, smart arrows, freehand, sticky notes, frames, image crop, lasso, fill, laser pointer, eyedropper, flowchart shortcuts, Mermaid-to-board conversion, and shape libraries — rendered via hybrid GPUI + `vello_cpu` for smooth 10,000+ shape boards with pinch-to-zoom.

### Multi-view SQLite databases

- **23 field types & folder-as-database:** Store records in local `.sqlite` files or view any folder directly as a database, including formula, lookup, relation, progress, rating, and **Note** columns (each cell is a real note), plus CSV import.
- **5 native views:** **Grid**, **Kanban**, **Calendar**, **Gantt**, and **Form** share a unified **ViewConfig** (filters, sorts, groups, column stats, field visibility/order, Kanban stack, Calendar/Gantt dates & scale, Form required fields) — also scriptable via `omn table view`.

### Web Clipper

- **In-app clipper (`⌘⇧U` / `Ctrl+Shift+U`):** Readability-based extraction in **Article**, **Full Page**, or **Bookmark** mode, saving structured source properties (`source`, `clipped`, `author`, `published`, `site`, `tags`) and caching remote images locally into `.assets/`.
- **CLI & deep link:** Clip URLs or piped HTML with `omn clip <url>` (`--mode`, `--in`, `--tag`, `--no-images`, `--kind doc|md`, `--html -`), or hand off pages from external tools via `ohmynotes://clip`.
- **Zero-build browser extension:** Load the Manifest V3 extension from [integrations/web-clipper/](integrations/web-clipper/README.md) in Chrome, Edge, Brave, Arc, or Firefox (`Alt+Shift+C`) — zero background workers, zero local HTTP daemon, zero telemetry.

### Spaces, appearance, and library tools

- **Spaces, tabs & split panes:** Color-coded top-level **Spaces** (`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`) with **Global Favorites**, pinned tabs (`⌘T` / `⌘⇧T`), draggable horizontal/vertical splits, multi-window, Always-on-Top, and macOS Quick Notes (`⌥ Space`).
- **Real folders & search:** Stacked note-card decks or sortable lists, nested folders with undoable drag-and-drop, in-place standalone `.md` editing, full-text search (`⌘J`), regex find/replace, and configurable Trash retention.
- **Native glass, themes & 10 languages:** macOS Liquid Glass / Vibrancy & Windows DWM translucency, 4 themes (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **Paper Tones**, adaptive Dark Mode (`⌃⌘D`), live-reloading custom CSS ([docs/THEMES.md](docs/THEMES.md)), 10 UI languages (including RTL Arabic), and rebindable shortcuts (`⌘ /`).
- **Import, export & history:** Non-destructive import from **Obsidian**, **Logseq**, **iA Writer**, **Typora**, **SiYuan**, or any Markdown folder; export to Markdown, HTML, SVG, PDF, or Print; automatic local snapshots (up to 30) with inline diff/restore and `omn assets clean`.

## Download

| Platform | Architecture | Packages | Requirements |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS:** Open the matching `.dmg` and drag **Oh My Notes** to Applications (`.zip` contains the same `.app`).
- **Windows installer (`-setup.exe`):** Installs per-user, adds `omn.exe` to `PATH`, and never deletes notes on uninstall (click **More info → Run anyway** if SmartScreen prompts).
- **Windows portable (`-portable.zip`):** Extract and run `oh_my_notes.exe`; settings and caches live beside it in `data/`.

Binaries and `SHA256SUMS.txt` are published on [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases); source builds are covered in [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md). First launch opens an **Oh My Notes** folder in Documents with an interactive **Getting started** guide without touching existing files.

## Sync and backup

Oh-My-Notes has no official hosted cloud — choose how you sync:

1. **Built-in cloud sync (`Settings › Sync`):** Bring your own **S3-compatible bucket** (S3, R2, MinIO, Aliyun OSS, B2), **WebDAV** (Nextcloud, Nutstore, NAS), **Google Drive**, **OneDrive**, or **Dropbox** — with optional client-side encryption, conflict policies, bulk-delete guard, auto-sync, and QR config transfer.
2. **Self-hosted Cloudflare Worker:** Private real-time sync on your own Cloudflare account (D1 + Durable Objects + optional R2) with E2EE and block-level history (`omn log`, `omn diff`, `omn blame`, `omn revert`). Deploy via **Settings › Sync**, `omn sync deploy`, or [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) — see [cloud/selfhost/README.md](cloud/selfhost/README.md).
3. **Git mirror & folder sync:** Mirror any folder to Git with `omn sync mirror`, or sync plain files via iCloud Drive, Syncthing, or Git.

## Work with AI agents

The bundled `omn` CLI shares `fdl_core` with the desktop app to read/edit outlines and blocks (`--expect-rev`, `--dry-run`), clip web pages (`omn clip`), configure database views (`omn table view`), edit boards and comments, run atomic JS transactions (`omn run`), and serve MCP over stdio (`omn mcp` / `omn mcp --app`). Changes stream live into open windows with automatic snapshots and zero telemetry.

1. **Install the agent skill** ([skills/oh-my-notes/SKILL.md](skills/oh-my-notes/SKILL.md), requires Node.js):

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # or -a codex; omit -a to pick interactively
   ```

2. **Add `omn` to `PATH`:** On macOS click **Settings › Agent › Install Command** (or `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`); on Windows the installer adds `omn.exe` automatically.
3. **Verify:** Run `omn ls` to list open folders. Agents can self-install via [docs/AGENT_INSTALL.md](docs/AGENT_INSTALL.md) (full reference: [skills/oh-my-notes/references/guide.md](skills/oh-my-notes/references/guide.md)).

### Codex and Claude MCP plugins

Expose `omn` and `omn_run` tools (and side-panel MCP Apps where supported):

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

**Footprint:** ~18 MB macOS package · ~14 MB Windows installer · Pure Rust + GPUI (no Electron, WebView, or background daemon).

<sub>Measured on Apple M5 Pro / 48 GiB, macOS 26.5, release build. Reproduction scripts, allocation budget gate (`tools/perf/check_core_budget.py`), and 5-scenario GUI benchmark (`tools/perf/oh_my_notes_bench.py`): [docs/PERFORMANCE.md](docs/PERFORMANCE.md).</sub>

### Workspace crates

| Crate | Path | Purpose |
|---|---|---|
| `oh_my_notes` | `.` | Desktop GPUI application (also serves CLI via `omn` symlink / `--cli`) |
| `fdl_core` | `crates/core` | GPUI-free document, Markdown/DocxXML, SQLite database, board, Mermaid, Web Clipper, and sync core |
| `oh_my_notes_cli` | `crates/cli` | Standalone `omn` CLI, JS scripting runtime, and MCP server |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows console shim packaged as `omn.exe` |

## Roadmap

- [x] Rich documents, live Markdown, smart code blocks (live Markdown preview, GFM highlighting, remembered defaults, auto language detection), 12 hand-drawn annotations, offline KaTeX & Mermaid
- [x] Embedded & standalone Excalidraw whiteboards (10,000+ shapes via `vello_cpu`)
- [x] Multi-view SQLite databases & folder-as-database (23 field types; Grid, Kanban, Calendar, Gantt, Form with shared ViewConfig & `omn table view`)
- [x] Web Clipper (in-app dialog, Readability extraction, local image cache, `omn clip`, `ohmynotes://clip`, zero-build MV3 extension)
- [x] Colorful Spaces, Global Favorites, multi-window, tabs, split panes, writing & Vim modes, and native OS spell/grammar checking
- [x] Native Liquid Glass, 4 themes, 5 paper tones, live CSS, 10 UI languages, and non-destructive imports (Obsidian, Logseq, SiYuan, Typora, iA Writer)
- [x] `omn` CLI, atomic JS transactions, agent skill, and Codex / Claude MCP plugins
- [x] Self-hosted sync (S3, WebDAV, Google Drive, OneDrive, Dropbox, Cloudflare Worker E2EE, Git mirror)
- [x] Four native desktop targets: macOS Apple Silicon, macOS Intel, Windows x64, Windows ARM64

## Contributing

Bug reports and feature requests belong on [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). Build instructions, test tiers, static lint gates (`python3 scripts/lint.py`), and conventions live in [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md). See all [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## License

Source code is licensed under [MIT](LICENSE); bundled icons in `assets/icons/` (MIT) and `assets/editor-icons/` (MIT / Lucide ISC) keep their original licenses. The **Oh-My-Notes** name and app icon are excluded from the MIT license and must be replaced in forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
