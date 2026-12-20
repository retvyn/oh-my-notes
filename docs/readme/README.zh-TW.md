<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes 圖示">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>本機優先、流暢跟手的桌面筆記工作區。</b><br>
  採用 Rust + GPUI 原生繪製，支援 macOS 與 Windows：即時排版 Markdown、手繪標註、Excalidraw 白板、多檢視 SQLite 資料庫、網頁剪藏與 AI Agent 工具鏈。免費開源，預設零遙測。
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · 繁體中文 · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="最新版本"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI 狀態"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64-lightgrey" alt="支援 macOS arm64 與 Intel、Windows x64 與 ARM64">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="使用 Rust 與 GPUI 建置">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT 授權條款"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="下載 macOS 版（Apple Silicon 與 Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="下載 Windows 版（x64 與 ARM64）"></a>
</p>

<p align="center">
  <a href="#下載"><b>下載</b></a> ·
  <a href="#功能">功能</a> ·
  <a href="#同步與備份">同步</a> ·
  <a href="#與-ai-agent-協作">AI Agent</a> ·
  <a href="#效能與架構">效能</a> ·
  <a href="../../docs/BUILD_PLATFORMS.md">建置與打包</a> ·
  <a href="../../CONTRIBUTING.md">參與開發</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="Oh-My-Notes 桌面視窗：左側磨砂半透明側欄列出資料夾，資料夾總覽頁將子資料夾顯示為附封面縮圖的堆疊卡片。">
</p>

> [!NOTE]
> Oh-My-Notes 目前處於 **Beta 測試階段**，迭代迅速。歡迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 回報問題或提出建議，暫不鼓勵未經討論的 Pull Request。

## 為什麼選擇 Oh-My-Notes

- **純粹檔案，零鎖定。** 每個資料夾都是磁碟上的真實目錄（`.md`、`.xml`、`.excalidraw`、`.sqlite`），可直接原地開啟既有資料夾，與 Obsidian、VS Code 或 Git 共存。
- **120 Hz 原生 GPU 速度。** 直接以 Rust 與 [GPUI](https://www.gpui.rs/) 繪製，無 Electron、無 WebView；在 100 萬字文件中連續輸入，單幀中位耗時僅 `5.06 ms`（低於 `8.3 ms` 的 120 Hz 預算）。
- **一站式本機工作區。** 筆記、手繪標註、離線 KaTeX/Mermaid、Excalidraw 白板、五檢視 SQLite 資料庫、網頁剪藏與多彩空間，全部整合在單一輕量原生應用中。
- **預設隱私，零遙測。** 無需帳號、沒有官方託管雲端、當機紀錄僅留在本機；更新檢查、自建同步與字體下載在主動啟用前均保持關閉。

## 功能

### 書寫、標註與程式碼區塊

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="在 Oh-My-Notes 中開啟的筆記，呈現標題、插圖以及原生繪製的行內與區塊 KaTeX 數學公式。">
</p>

- **即時 Markdown 與富文本文件：** 輸入 `#`、`-`、`[]`、`>` 即時排版，或用 `/` 選單插入完整區塊（`H1`–`H9`、清單、待辦、醒目提示框、多欄排版、合併儲存格表格、封面、屬性、大綱目錄、子頁面、提醒、倒數計時、行內評論）。支援 `@提及`、`[[雙向連結]]` 與反向引用，並以 DocxXML 完整保留網頁與飛書貼上結構。
- **智慧程式碼區塊：** 提供語法高亮、Markdown 程式碼區塊即時 GFM 渲染預覽（點擊切回原始碼與顯示/隱藏切換）與完整 GFM 行內高亮；自動記憶新建區塊的預設語言與自動換行狀態，貼上程式碼時自動辨識語言。
- **手繪標註、離線公式與圖表：** 12 種手繪筆觸與 7 種配色（遵循系統「減少動態效果」），以及自動適配淺色/深色主題的離線 KaTeX 公式（`katex-rs`）與原生 Rust Mermaid 圖表（`pele-rs`）。
- **寫作模式、Vim 與原生校對：** 內建專注、打字機、段落聚焦（`⌘⇧F`）、閱讀、平滑游標、**Vim 模式**（`⌘⇧J` / `Ctrl+Shift+J`，支援一般/插入/視覺模式、Flash 跳轉、Which-Key 與自動關閉輸入法），以及按需啟用的 macOS / Windows 系統原生拼字與文法檢查。

### 無限畫板

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Oh-My-Notes 畫板：將示意圖、圖表與照片排版在分區內，搭配手寫標註、連結箭頭與便利貼。">
</p>

支援嵌入筆記正文或另存為獨立 `.excalidraw` 檔案（與 excalidraw.com 互通）。提供形狀、AutoShape、智慧吸附箭頭、手繪畫筆、便利貼、分區、圖片裁切、套索、油漆桶、雷射筆、吸色器、流程圖快捷鍵、Mermaid 轉畫板與素材庫，透過 GPUI + `vello_cpu` 混合算繪流暢承載 10,000+ 圖形並支援觸控板雙指縮放。

### 多檢視 SQLite 資料庫

- **23 種欄位類型與資料夾資料庫：** 支援獨立 `.sqlite` 檔案，也可將任意資料夾直接作為資料庫檢視編輯，涵蓋公式、查閱參照、關聯、進度、評分以及**筆記欄**（每一格都是一篇真實筆記），並支援 CSV 匯入。
- **5 種原生檢視：** **表格**、**看板**、**行事曆**、**甘特圖**與**表單**共用同一套 **ViewConfig** 設定（篩選、排序、分組、欄位統計、欄位顯隱與順序、看板分組欄、行事曆/甘特圖日期與時間刻度、表單必填欄位），亦可透過 `omn table view` 命令列設定。

### 網頁剪藏

- **應用內剪藏視窗（`⌘⇧U` / `Ctrl+Shift+U`）：** 基於 Readability 提取文章，提供**內文（Article）**、**完整頁面（Full Page）**與**書籤（Bookmark）**三種模式，自動寫入來源屬性（`source`、`clipped`、`author`、`published`、`site`、`tags`）並將遠端圖片快取至本機 `.assets/`。
- **命令列與深層連結：** 使用 `omn clip <url>` 剪藏網址或管線輸入的 HTML（支援 `--mode`、`--in`、`--tag`、`--no-images`、`--kind doc|md`、`--html -`），或透過 `ohmynotes://clip` 從外部工具喚起剪藏。
- **零建置瀏覽器擴充功能：** 直接載入 [integrations/web-clipper/](../../integrations/web-clipper/README.md) 中的 Manifest V3 擴充功能，支援 Chrome、Edge、Brave、Arc 與 Firefox（`Alt+Shift+C`）——無背景常駐程式、無本機 HTTP 服務、零遙測。

### 空間、外觀與文件庫工具

- **空間、分頁與分割窗格：** 為頂層資料夾自訂多彩**空間**（`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`）與跨空間**全域收藏**；支援釘選分頁（`⌘T` / `⌘⇧T`）、可拖曳水平/垂直分割窗格、多視窗、視窗置頂與 macOS 全域快速筆記（`⌥ Space`）。
- **真實資料夾與搜尋：** 堆疊卡片或可排序清單檢視、多層巢狀與可復原拖放、原地編輯單獨開啟的 `.md` 檔案、`⌘J` 全文檢索、正規表示式尋找取代與可自訂保留天數的垃圾桶。
- **原生液態玻璃、主題與 10 種語言：** macOS Liquid Glass / Vibrancy 與 Windows DWM 視窗材質、4 套主題（**飛書**、**Craft**、**Notion**、**Obsidian**）、5 種**紙張色調**、自適應深色模式（`⌃⌘D`）、即時重載自訂 CSS（[docs/THEMES.md](../../docs/THEMES.md)）、10 種介面語言（含阿拉伯文 RTL）與可改綁快捷鍵（`⌘ /`）。
- **匯入、匯出與版本歷史：** 無損匯入 **Obsidian**、**Logseq**、**iA Writer**、**Typora**、**思源筆記**或任意 Markdown 資料夾；匯出 Markdown、HTML、SVG、PDF 或列印；自動本機快照（最多 30 份）支援原地差異比對與還原，並可用 `omn assets clean` 清理未使用附件。

## 下載

| 平台 | 架構 | 安裝包 | 系統需求 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS：** 開啟對應 `.dmg` 並將 **Oh My Notes** 拖曳至「應用程式」（`.zip` 包含相同的 `.app`）。
- **Windows 安裝版（`-setup.exe`）：** 僅安裝給目前使用者、自動將 `omn.exe` 加入 `PATH`，解除安裝絕不會刪除筆記（若出現 SmartScreen 請點選 **其他資訊 → 仍要執行**）。
- **Windows 免安裝版（`-portable.zip`）：** 解壓縮後直接執行 `oh_my_notes.exe`，設定與快取儲存在程式旁的 `data/` 資料夾。

發行版本與 `SHA256SUMS.txt` 發佈於 [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases)；從原始碼建置請見 [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md)。首次啟動會開啟「文件」中的 **Oh My Notes** 資料夾並附帶互動式**開始指南**，絕不覆蓋既有檔案。

## 同步與備份

Oh-My-Notes 不提供官方託管雲端，同步方式完全由你掌控：

1. **內建雲端儲存同步（設定 › 同步）：** 支援自有的 **S3 相容儲存桶**（S3、R2、MinIO、阿里雲 OSS、B2）、**WebDAV**（Nextcloud、堅果雲、NAS）、**Google Drive**、**OneDrive** 或 **Dropbox**，提供用戶端加密、衝突策略、大量刪除防護、自動同步與 QR Code 設定移轉。
2. **自建 Cloudflare Worker：** 在自己的 Cloudflare 帳號部署私有即時同步服務（D1 + Durable Objects + 可選 R2），支援端對端加密（E2EE）與區塊層級歷史紀錄（`omn log`、`omn diff`、`omn blame`、`omn revert`）。可透過 **設定 › 同步**、`omn sync deploy` 或 [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) 部署——詳見 [docs/selfhost/README.md](../../docs/selfhost/README.md) 與 [cloud/selfhost/README.md](../../cloud/selfhost/README.md)。
3. **Git 鏡像與資料夾同步：** 透過 `omn sync mirror` 將資料夾鏡像至 Git，或配合 iCloud Drive、Syncthing、Git 直接同步磁碟檔案。

## 與 AI Agent 協作

內附的 `omn` 命令列工具與桌面應用共用 `fdl_core` 引擎，可讀寫大綱與區塊（`--expect-rev`、`--dry-run`）、剪藏網頁（`omn clip`）、設定資料庫檢視（`omn table view`）、操作畫板與評論、執行原子化 JS 交易腳本（`omn run`），並提供 MCP stdio 伺服器（`omn mcp` / `omn mcp --app`）。變更會即時串流至開啟中的視窗，自動留下快照且零遙測。

1. **安裝 Agent Skill**（[skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md)，需 Node.js）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # 或 -a codex；省略 -a 可互動選擇
   ```

2. **將 `omn` 加入 `PATH`：** macOS 可在應用內點選 **設定 › Agent › 安裝命令列工具**（或 `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`）；Windows 安裝版會自動加入 `omn.exe`。
3. **驗證：** 執行 `omn ls` 列出已開啟的資料夾。Agent 可依 [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) 自動配置（完整指令參考：[skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)）。

### Codex 與 Claude MCP 外掛

提供 `omn` 與 `omn_run` 工具（在支援 MCP Apps 的宿主側欄中可直接互動編輯）：

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

詳見 [integrations/codex/README.md](../../integrations/codex/README.md) 與 [integrations/claude/README.md](../../integrations/claude/README.md)（含 Windows `omn.exe` 設定）。

## 效能與架構

在 **1,001,307 字元**、549 章的混合文件中連續操作 100 次的單幀耗時（120 Hz 預算為 `8.3 ms`）：

| 操作 | P50 | P95 |
|---|---:|---:|
| 連續輸入 | **5.06 ms** | 5.78 ms |
| 連續退格 | **4.99 ms** | 5.55 ms |
| 連續捲動 | **2.08 ms** | 4.14 ms |

**體積與執行環境：** macOS 安裝包約 18 MB · Windows 安裝包約 14 MB · 純原生 Rust + GPUI（無 Electron、無 WebView、無背景常駐服務）。

<sub>測試環境：Apple M5 Pro / 48 GiB，macOS 26.5，Release 建置。重現腳本、記憶體配置預算門檻（`tools/perf/check_core_budget.py`）與 5 場景 GUI 基準（`tools/perf/oh_my_notes_bench.py`）：[docs/PERFORMANCE.md](../../docs/PERFORMANCE.md)。</sub>

### 工作區架構

| Crate | 路徑 | 用途 |
|---|---|---|
| `oh_my_notes` | `.` | 桌面 GPUI 應用（亦透過 `omn` 符號連結 / `--cli` 提供 CLI 模式） |
| `fdl_core` | `crates/core` | 不依賴 GPUI 的文件、Markdown/DocxXML、SQLite 資料庫、畫板、Mermaid、網頁剪藏與同步核心 |
| `oh_my_notes_cli` | `crates/cli` | 獨立 `omn` CLI、JS 腳本執行環境與 MCP 伺服器 |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows 主控台轉發層（打包為 `omn.exe`） |

## 路線圖

- [x] 富文本文件、即時 Markdown、智慧程式碼區塊（即時 Markdown 預覽、GFM 高亮、記憶預設設定、貼上自動辨識語言）、12 種手繪標註、離線 KaTeX 與 Mermaid
- [x] 嵌入式與獨立 Excalidraw 白板（透過 `vello_cpu` 流暢支援 10,000+ 圖形）
- [x] 多檢視 SQLite 資料庫與資料夾資料庫（23 種欄位類型；表格、看板、行事曆、甘特圖、表單，共用 ViewConfig 與 `omn table view`）
- [x] 網頁剪藏（應用內視窗、Readability 文章提取、本機圖片快取、`omn clip`、`ohmynotes://clip`、零建置 MV3 擴充功能）
- [x] 多彩空間、全域收藏、多視窗、分頁、分割窗格、寫作與 Vim 模式及系統原生拼字/文法檢查
- [x] 原生液態玻璃、4 套主題、5 種紙張色調、即時重載 CSS、10 種介面語言與無損匯入（Obsidian、Logseq、思源筆記、Typora、iA Writer）
- [x] `omn` CLI、原子化 JS 交易腳本、Agent Skill 與 Codex / Claude MCP 外掛
- [x] 自建同步（S3、WebDAV、Google Drive、OneDrive、Dropbox、Cloudflare Worker E2EE 與 Git 鏡像）
- [x] 四大原生桌面平台：macOS Apple Silicon、macOS Intel、Windows x64、Windows ARM64

## 參與貢獻

歡迎至 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 回報問題與功能建議。建置步驟、測試分級、靜態檢查門檻（`python3 scripts/lint.py`）與開發規範見 [CONTRIBUTING.md](../../CONTRIBUTING.md) 與 [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md)。貢獻者列表見 [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)。

## 授權條款

原始碼採用 [MIT](../../LICENSE) 授權；內建圖示 `assets/icons/`（MIT）與 `assets/editor-icons/`（MIT / Lucide ISC）保留其原始授權。**Oh-My-Notes** 名稱與應用圖示不在 MIT 授權範圍內，分支或二次發行時請予以替換。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
