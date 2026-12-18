<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes 圖示">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>本機優先、流暢直覺的桌面筆記工作區。</b><br>
  採用 Rust + GPUI 原生繪製，支援 macOS 與 Windows：真實資料夾與多彩空間、即時排版 Markdown 與手繪標註、離線數學公式與 Mermaid 圖表、Excalidraw 白板、SQLite 資料庫與 AI Agent 工具鏈。免費開源，預設零遙測。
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
> Oh-My-Notes 目前處於 **Beta 測試階段**，版本迭代迅速。若遇到問題或有任何想法，歡迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 回報。目前更建議先開 issue 討論，以維持高效率的審查節奏。

## 為什麼選擇 Oh-My-Notes

- **純粹檔案，零鎖定。** 側欄中的每個資料夾都是磁碟上的真實目錄：Markdown 為 `.md`、富文本文件為 `.xml`、白板為 `.excalidraw`、資料庫為 `.sqlite`。直接原地開啟既有資料夾，與 Obsidian、VS Code 與 Git 共存；即使未來改用其他工具，所有檔案都在原地。
- **原生 120 Hz GPU 速度。** 整個介面以 Rust 與 [GPUI](https://www.gpui.rs/) 直接透過 GPU 繪製，不使用 Electron 或 WebView 封裝。在一篇 100 萬字混合文件中連續輸入，每幀中位耗時僅 `5.06 ms`（120 Hz 螢幕單幀預算為 `8.3 ms`）。
- **空間、分頁與自由分割畫面。** 將頂層資料夾組織為多彩**空間（Spaces）**並釘選**全域收藏**，支援多視窗、瀏覽器式分頁與水平/垂直分割窗格，也可隨時切換至專注、打字機、閱讀或 **Vim** 模式。
- **書寫、手繪標註、白板與資料庫合一。** 即時排版 Markdown、12 種手繪文字標註、離線 KaTeX 數學公式與 Mermaid 圖表、嵌入式 Excalidraw 白板與 SQLite 資料庫，全數整合在單一輕量原生應用中。
- **預設隱私，零遙測。** 無需帳號、沒有官方託管雲端、當機紀錄僅保留在本機磁碟、預設不主動連線。更新檢查、自建同步與可選字體下載在未手動設定前均保持關閉。

## 功能

### 書寫與手繪標註

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="在 Oh-My-Notes 中開啟的筆記，呈現標題、插圖以及原生繪製的行內與區塊 KaTeX 數學公式。">
</p>

- **即時 Markdown 與富文本文件：** 輸入 `#`、`-`、`[]` 或 `>` 即時排版，或透過 `/` 選單插入 1–9 級標題、清單、待辦、引用、醒目提示框、多欄排版、支援合併儲存格的表格、語法高亮程式碼區塊、封面、文件屬性、大綱目錄、子頁面、提醒、倒數計時與行內評論。支援 `@提及` 與 `[[雙向連結]]` 及反向引用；富文本採用 DocxXML 格式儲存，從網頁或飛書貼上時保留完整結構。
- **12 種手繪文字標註：** 提供波浪線、圈選、螢光筆、手繪底線、直線、點狀底線、雙底線、手繪刪除線、打叉、箭頭、括號與方框共 12 種筆觸與 7 種配色，並附平滑展開動畫（遵循系統「減少動態效果」設定）。
- **離線 KaTeX 公式與 Mermaid 圖表：** 行內/區塊 LaTeX 數學公式（`katex-rs`）與純 Rust 渲染的 Mermaid 圖表（`pele-rs`）全面離線繪製，自動適配淺色與深色模式。
- **寫作模式、Vim 模式與原生拼字檢查：** 提供專注模式、打字機模式、段落聚焦（`⌘⇧F`）、閱讀模式、平滑游標與僅放大正文。按 `⌘⇧J`（Windows 為 `Ctrl+Shift+J`）開啟 **Vim 模式**（一般/插入/選取模式、方塊游標、Flash 跳轉、Which-Key 提示，以及離開插入模式自動關閉輸入法）。支援按需啟用 **macOS / Windows 系統原生拼字與文法檢查**，自動偵測語言並支援本機自訂詞典。

### 無限畫板

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Oh-My-Notes 畫板：將示意圖、圖表與照片排版在分區內，搭配手寫標註、連結箭頭與便利貼。">
</p>

內建 Excalidraw 相容白板：可嵌入筆記正文，也可存為獨立 `.excalidraw` 檔案並於 excalidraw.com 直接開啟。內含形狀、AutoShape 自動辨識、智慧吸附箭頭、手繪畫筆、文字、便利貼、分區、圖片與裁切、套索、油漆桶填色、雷射筆、吸色器、流程圖快捷鍵、Mermaid 轉畫板與素材庫。透過 GPUI + `vello_cpu` 混合算繪，超過 10,000 個圖形依然流暢，並支援觸控板雙指縮放。

### 多彩空間、分頁、分割窗格與真實資料夾

- **多彩空間與全域收藏：** 為每個頂層資料夾指定專屬主題色、著色強度與圖示/Emoji；以 `⌃⌘1`–`⌃⌘9`（macOS）或 `Alt+1`–`Alt+9`（Windows）快速切換空間，並跨空間釘選**全域收藏**。
- **分頁、分割窗格與多視窗：** 支援釘選分頁（`⌘T`、`⌘⇧T` 復原關閉分頁、`⌘1`–`⌘9`）、可拖曳分隔線的水平與垂直分割窗格、多個獨立視窗、視窗置頂，以及 macOS 全域快速筆記（`⌥ Space`）。
- **真實資料夾瀏覽與搜尋：** 以堆疊卡片或可排序清單檢視資料夾，支援多層巢狀與可復原拖放、原地編輯單獨開啟的 `.md` 檔案、`⌘J` 全文檢索、正規表示式尋找與取代，以及可自訂保留天數的垃圾桶。

### 結構化 SQLite 資料庫

支援獨立 `.sqlite` 資料庫，也可將任意資料夾直接以**資料夾資料庫**檢視編輯。內建 **23 種欄位類型**（文字、單選、多選、人員、日期、附件、數字、核取方塊、超連結、公式、查閱參照、自動編號、電話、Email、地點、條碼、進度、貨幣、評分、關聯、建立時間、修改時間與**筆記欄**——每一格都是一篇真實筆記），提供篩選、排序、分組、欄位統計與 CSV 匯入。

### 原生液態玻璃、主題與 10 種介面語言

- **液態玻璃與原生半透明：** 支援 macOS 原生 Liquid Glass / Vibrancy 與 Windows DWM 材質，提供透明度滑桿與全域液態玻璃切換（全螢幕時自動恢復不透明）。
- **文件主題、紙張色調與自訂 CSS：** 內建 4 種風格（**飛書**、**Craft**、**Notion**、**Obsidian**）與 5 種**紙張預設**（**預設**、**暖紙**、**羊皮紙**、**青苔**、**岩灰**），自動推算深色模式（`⌃⌘D`），支援自訂介面/正文/程式碼字體，或匯入即時重載的自訂 CSS（[docs/THEMES.md](../../docs/THEMES.md)）。
- **10 種介面語言與自訂快捷鍵：** 英文、簡體中文、繁體中文、日文、韓文、法文、西班牙文、阿拉伯文（完整 RTL 與連寫）、土耳其文與越南文。按下 `⌘ /`（Windows 為 `Ctrl + /`）可檢視、改綁或清除所有快捷鍵。

### 匯入、匯出與版本歷史

- **無損匯入：** 透過 **檔案 › 從其他應用匯入…** 自動偵測本機的 **Obsidian**（保留 `[[雙向連結]]`）、**Logseq**、**iA Writer**、**Typora** 與 **思源筆記**工作空間（資料庫轉為資料表），或匯入任意 Markdown 資料夾而不改動原檔。
- **匯出：** 支援匯出為 Markdown、HTML、SVG（畫板）、PDF 或直接列印。
- **本機版本歷史與清理：** 每次儲存自動留下快照（預設 20 份，最多 30 份），可原地檢視差異、命名並一鍵還原；透過「設定 › 同步」或 `omn assets clean` 找出並清理未使用的附件。

## 下載

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="下載 macOS 版（Apple Silicon 與 Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="下載 Windows 版（x64 與 ARM64）"></a>
</p>

| 平台 | 架構 | 安裝包 | 系統需求 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13 以上 |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13 以上 |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809) 以上 |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS（Apple Silicon 與 Intel）：** 開啟對應架構的 `.dmg`，將 **Oh My Notes** 拖曳至「應用程式」後開啟；`.zip` 包含相同的 `.app` 套件。
- **Windows（`x64` 與 `ARM64` 安裝版）：** 執行 `-setup.exe`，預設安裝給目前使用者並自動將 `omn.exe` 加入 `PATH`，解除安裝絕不會刪除筆記。若首次啟動出現 SmartScreen 提示，請點選 **其他資訊 → 仍要執行**。
- **Windows（`x64` 與 `ARM64` 免安裝版）：** 解壓縮 `-portable.zip` 後直接執行 `oh_my_notes.exe`。設定、紀錄與快取存於程式旁的 `data/` 資料夾，筆記庫仍保留在你選擇的目錄。

所有發行版本與 `SHA256SUMS.txt` 校驗檔皆發佈於 [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases)。從原始碼建置請見 [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md)。

首次啟動會開啟「文件」中的 **Oh My Notes** 資料夾並附帶互動式**開始指南**，絕不會覆蓋既有筆記。

## 同步與備份

Oh-My-Notes 不提供官方託管雲端，同步與備份完全由你掌控：

1. **內建雲端儲存同步（設定 › 同步）：** 支援 **S3 相容儲存桶**（AWS S3、Cloudflare R2、MinIO、阿里雲 OSS、Backblaze B2）、**WebDAV**（Nextcloud、堅果雲、NAS）、**Google Drive**、**OneDrive** 與 **Dropbox**，具備用戶端加密、衝突處理策略、大量刪除防護、自動排程與 QR Code 設定移轉。
2. **自建 Cloudflare Worker：** 在你自己的 Cloudflare 帳號部署即時同步伺服器（D1 + Durable Objects + 可選 R2），支援端對端加密（E2EE）與區塊層級歷史指令（`omn log`、`omn diff`、`omn blame`、`omn revert`）。可於「設定 › 同步 › 部署到 Cloudflare」一鍵部署，或點擊 [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost)。詳見 [docs/selfhost/README.md](../../docs/selfhost/README.md) 與 [cloud/selfhost/README.md](../../cloud/selfhost/README.md)。
3. **Git 鏡像與本機同步：** 透過 `omn sync mirror` 推送至 Git 遠端，或配合 iCloud Drive、Syncthing、Git 直接同步磁碟檔案。

## 與 AI Agent 協作

內附的 `omn` 命令列工具與桌面應用共用 `fdl_core` 引擎，支援大綱與區塊讀寫、`--expect-rev` 樂觀鎖與 `--dry-run` 差異預覽、移動文件時自動更新連結、操作資料庫/畫板/評論、以 `omn run` 執行原子化 JavaScript 腳本，並提供 MCP stdio 伺服器（`omn mcp` / `omn mcp --app`）。

1. **安裝 Agent Skill**（[skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md)，需 Node.js）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # 或 -a codex
   ```

2. **將 `omn` 加入 `PATH`：** macOS 可在 **設定 › Agent › 安裝命令列工具** 一鍵連結至 `~/.local/bin`；Windows 安裝程式會自動加入 `PATH`。
3. **檢查：** 執行 `omn ls` 檢視目前已開啟的資料夾。完整設定指南見 [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) 與 [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)。

### Codex 與 Claude MCP 外掛

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

詳見 [integrations/codex/README.md](../../integrations/codex/README.md) 與 [integrations/claude/README.md](../../integrations/claude/README.md)。

## 效能與架構

在 **1,001,307 字元**、549 章的混合文件中連續操作 100 次的單幀處理時間：

| 操作 | P50 | P95 |
|---|---:|---:|
| 連續輸入 | **5.06 ms** | 5.78 ms |
| 連續退格 | **4.99 ms** | 5.55 ms |
| 連續捲動 | **2.08 ms** | 4.14 ms |

120 Hz 螢幕每幀預算為 `8.3 ms`，百萬字文件下的 P95 依然留有餘裕。

| 項目 | 數值 |
|---|---|
| macOS 安裝包 | 約 18 MB |
| Windows 安裝包 | 約 14 MB |
| 執行環境 | 純原生 Rust + GPUI — 無 Electron、無 WebView 殼層、無背景常駐服務 |

<sub>測試環境：Apple M5 Pro / 48 GiB，macOS 26.5，Release 建置。複現方式與自動化基準見 [docs/PERFORMANCE.md](../../docs/PERFORMANCE.md)。</sub>

| Crate | 路徑 | 用途 |
|---|---|---|
| `oh_my_notes` | `.` | 桌面 GPUI 應用（亦透過 `omn` 軟連結或 `--cli` 提供 CLI 模式） |
| `fdl_core` | `crates/core` | 獨立於 GPUI 的文件、Markdown/DocxXML、SQLite 資料庫、畫板、Mermaid 與同步核心 |
| `oh_my_notes_cli` | `crates/cli` | 獨立 `omn` CLI、JS 腳本執行環境與 MCP 伺服器 |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows 主控台轉發層（打包為 `omn.exe`） |

## 路線圖

- [x] 富文本文件與原地 Markdown 編輯（標題、提示框、表格、分欄、程式碼、屬性、評論、雙向連結）
- [x] 12 種手繪文字標註、離線 KaTeX 公式與原生 Rust Mermaid 圖表
- [x] 嵌入式與獨立 Excalidraw 白板（透過 `vello_cpu` 流暢支援 10,000+ 圖形）
- [x] 多彩空間、全域收藏、多視窗、分頁與水平/垂直分割窗格
- [x] SQLite 資料庫（23 種欄位、表格檢視與資料夾資料庫）
- [x] 寫作模式（專注、打字機、段落聚焦、閱讀）、Vim 模式與系統原生拼字/文法檢查
- [x] 原生液態玻璃、4 套主題、5 種紙張預設、即時 CSS 主題與 10 種介面語言
- [x] 從 Obsidian、Logseq、思源筆記、Typora、iA Writer 與任意 Markdown 資料夾匯入
- [x] `omn` CLI、原子化 JS 腳本、Agent Skill 與 Codex / Claude MCP 外掛
- [x] 自建同步（S3、WebDAV、Google Drive、OneDrive、Dropbox、Cloudflare Worker E2EE 與 Git 鏡像）
- [x] 四大桌面發行平台：macOS Apple Silicon、macOS Intel、Windows x64、Windows ARM64
- [ ] 更多資料庫檢視（看板、行事曆、甘特圖、表單）
- [ ] 網頁剪藏

## 參與貢獻

歡迎至 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 回報問題與建議。建置與開發規範請見 [CONTRIBUTING.md](../../CONTRIBUTING.md) 與 [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md)，貢獻者請見 [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)。

## 授權條款

程式碼採用 [MIT](../../LICENSE) 授權。

**Oh-My-Notes** 名稱與應用圖示不屬於 MIT 授權範圍，分支發行時請予以替換。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
