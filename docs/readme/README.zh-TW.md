<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes 圖示">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>本機優先、流暢跟手的跨平台筆記工作區。</b><br>
  桌面版採用 Rust + GPUI 原生繪製（macOS 與 Windows），並提供共用同一 Rust 核心的輕量 Android 手機與平板工作區：即時排版 Markdown、手繪標註、Excalidraw 白板、多檢視 SQLite 資料庫、網頁剪藏與 AI Agent 工具鏈。免費開源，預設零遙測。
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · 繁體中文 · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="最新版本"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI 狀態"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64%20%7C%20Android%20arm64--v8a%20%26%20Universal-lightgrey" alt="支援 macOS arm64 與 Intel、Windows x64 與 ARM64、Android arm64-v8a 與通用版">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="使用 Rust 與 GPUI 建置">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT 授權條款"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="下載 macOS 版（Apple Silicon 與 Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="下載 Windows 版（x64 與 ARM64）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-android.svg" height="54" alt="下載 Android 版（arm64-v8a 與通用版）"></a>
</p>

<p align="center">
  <a href="#下載"><b>下載</b></a> ·
  <a href="#功能">功能</a> ·
  <a href="#同步與備份">同步</a> ·
  <a href="#與-ai-agent-協作">AI Agent</a> ·
  <a href="#效能與架構">效能</a> ·
  <a href="#參與貢獻">參與貢獻</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="Oh-My-Notes 桌面視窗：左側磨砂半透明側欄列出資料夾，資料夾總覽頁將子資料夾顯示為附封面縮圖的堆疊卡片。">
</p>

> [!NOTE]
> Oh-My-Notes 目前處於 **Beta 測試階段**，迭代迅速。歡迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 回報問題或提出建議，暫不鼓勵未經討論的 Pull Request。

## 為什麼選擇 Oh-My-Notes

- **純粹檔案，零鎖定。** 每個資料夾都是磁碟上的真實目錄（`.md`、`.mdz`、`.xml`、`.excalidraw`、`.sqlite`），可直接原地開啟既有資料夾，與 Obsidian、VS Code 或 Git 共存。
- **120 Hz 原生 GPU 速度。** 直接以 Rust 與 [GPUI](https://www.gpui.rs/) 繪製，無 Electron、無 WebView；在 100 萬字文件中連續輸入，P50 單幀耗時僅 `5.06 ms`（低於 `8.3 ms` 的 120 Hz 預算）。
- **預設隱私，零遙測。** 無需帳號、沒有官方託管雲端、當機紀錄僅留在本機，支援本機 XChaCha20-Poly1305 文件與資料夾密碼加密；自建同步、AI 改寫與字體下載在主動啟用前均保持關閉，應用內 GitHub Releases 更新可在設定中隨時開關，且絕不自動重新啟動。

## 功能

### 書寫、標註與程式碼區塊

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="在 Oh-My-Notes 中開啟的筆記，呈現標題、插圖以及原生繪製的行內與區塊 KaTeX 數學公式。">
</p>

- **即時 Markdown 與富文本文件：** 行內輸入 `#`、`-`、`[]`、`>` 或用 `/` 選單插入完整區塊（`H1`–`H9`、清單、待辦、醒目提示框、多欄排版、合併儲存格表格、封面、屬性、大綱目錄、子頁面、提醒、倒數計時、行內評論），支援 `@提及`、`[[雙向連結]]` 與反向引用、**`![[頁面]]` 嵌入文件**（卡片/原地預覽編輯與循環參照防護）、**多圖並排與非破壞式圖片標註**、**格式刷**（單次/連續）、**多游標編輯**（`⌘D` / `Ctrl+D`、`⌥+點擊`），並以 DocxXML 保留網頁與飛書貼上結構。
- **智慧程式碼區塊：** 支援語法高亮、完整 GFM 行內高亮、Markdown 程式碼區塊算繪預覽與原始碼原地切換、不自動換行區塊流暢橫向拖選與完整複製；自動記憶新建區塊的預設語言與自動換行設定，貼上時自動辨識語言。
- **手繪標註、離線公式與圖表：** 12 種手繪筆觸與 7 種配色（遵循系統「減少動態效果」），以及自動適配淺色/深色主題的離線 KaTeX 公式（`katex-rs`）與原生 Rust Mermaid 圖表（`pele-rs`）。
- **寫作模式、Vim、校對與按需 AI 改寫：** 內建專注、打字機、段落聚焦（`⌘⇧F`）、閱讀、平滑游標、**Vim 模式**（`⌘⇧J` / `Ctrl+Shift+J`，支援一般/插入/視覺模式、Flash 跳轉、Which-Key 與自動關閉輸入法）、按需啟用的 macOS / Windows 系統原生拼字與文法檢查，以及按需啟用的**應用內 AI 原地改寫**（支援 OpenAI / Anthropic / Gemini / Ollama 自帶金鑰，行內差異審閱與單步復原，預設關閉）。

### 無限白板

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Oh-My-Notes 白板：將示意圖、圖表與照片排版在分區內，搭配手寫標註、連結箭頭與便利貼。">
</p>

支援嵌入筆記正文或另存為獨立 `.excalidraw` 檔案（與 excalidraw.com 互通）。支援 **Heptabase 式筆記卡片白板**（將真實筆記放入畫布連線、自動排版、側滑抽屜即時編輯、擷取選取文字生成關聯卡片），並提供形狀、AutoShape、智慧吸附箭頭、手繪畫筆、便利貼、分區、圖片裁切、套索、油漆桶、雷射筆、吸色器、流程圖快捷鍵、Mermaid 轉白板與素材庫，透過 GPUI + `vello_cpu` 混合算繪流暢承載 10,000+ 圖形並支援觸控板雙指縮放。

### 多檢視 SQLite 資料庫

- **23 種欄位類型、詳情內文區與子資料庫嵌入：** 支援獨立 `.sqlite` 檔案，也可將任意資料夾直接作為資料庫檢視編輯，涵蓋公式、查閱參照、關聯、進度、評分、**筆記欄**（每一格都是一篇真實筆記）、**記錄詳情抽屜內嵌內文編輯器**、**文件內嵌入子資料庫**，並支援 CSV 匯入。
- **5 種原生檢視：** **表格**、**看板**、**行事曆**、**甘特圖**與**表單**共用同一套 **ViewConfig**（篩選、排序、分組、欄位統計、欄位顯隱與順序、檢視版面），亦可透過 `omn table view` 命令列設定。

### 網頁剪藏

- **應用內剪藏（`⌘⇧U` / `Ctrl+Shift+U`）：** 基於 Readability 提取文章，提供**內文（Article）**、**完整頁面（Full Page）**與**書籤（Bookmark）**三種模式，自動寫入來源屬性（`source`、`clipped`、`author`、`published`、`site`、`tags`）並將遠端圖片快取至本機 `.assets/`。
- **命令列與深層連結：** 使用 `omn clip <url>` 剪藏網址或管線輸入的 HTML（`--mode`、`--in`、`--tag`、`--no-images`、`--kind doc|md`、`--html -`），或透過 `ohmynotes://clip` 從外部工具喚起剪藏。
- **零建置瀏覽器擴充功能：** 直接載入 [integrations/web-clipper/](../../integrations/web-clipper/README.md) 中的 Manifest V3 擴充功能，支援 Chrome、Edge、Brave、Arc 與 Firefox（`Alt+Shift+C`）——無背景常駐程式、無本機 HTTP 服務、零遙測。

### 空間、外觀與文件庫工具

- **空間、分頁、大綱目錄與閱讀位置：** 為頂層資料夾自訂多彩**空間**（`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`）與跨空間**全域收藏**；支援釘選分頁（`⌘T` / `⌘⇧T`）、可拖曳水平/垂直分割窗格、多視窗、視窗置頂、macOS 全域快速筆記（`⌥ Space`）、桌面與 Android 端**逐篇記憶與還原閱讀位置**（首次開啟穩定從頂部開始，超長漸進載入 Markdown 亦能準確定位），以及寬視窗預設側欄展開、窄窗與分割窗格自動收合不遮擋內文（按需浮層展開）、記住上次狀態並支援全域設定的**文件大綱**（「記住上次 / 預設展開 / 預設收合」）。
- **真實資料夾、搜尋與保護：** 堆疊卡片或可排序清單檢視、多層巢狀與可復原拖放、原地編輯獨立 `.md` 與 `.mdz` 檔案、`⌘J` 目前空間全文檢索並連動定位側欄、正規表示式尋找取代、**文件與資料夾鎖定**（含系統唯讀保護）、**XChaCha20-Poly1305 文件/資料夾密碼加密**（鎖定時排除於搜尋與預覽並支援閒置自動上鎖），以及可自訂保留天數的垃圾桶。
- **原生液態玻璃、工作區氛圍、主題與 10 種語言：** macOS Liquid Glass / Vibrancy 與 Windows DWM 視窗材質，桌面版與 Android 同步提供 6 套**工作區氛圍**（**日光草甸**、**青嵐晨霧**、**暖白宣紙**、**純淨畫室**、**黑曜夜讀**、**星夜林嵐**，含寫實風景底圖），4 套文件主題（**飛書**、**Craft**、**Notion**、**Obsidian**）、5 種**紙張色調**、自適應深色模式（`⌃⌘D`）、即時重載自訂 CSS（[docs/THEMES.md](../../docs/THEMES.md)）、10 種介面語言（含阿拉伯文 RTL）與可改綁快捷鍵（`⌘ /`）。
- **匯入、匯出與版本歷史：** 無損匯入 **Obsidian**、**Logseq**、**iA Writer**、**Typora**、**思源筆記**或任意 Markdown 資料夾；匯出 **Word（`.docx`）**、**EPUB（`.epub`）**、自包含 **`.mdz`** 封存、Markdown、HTML、SVG、PDF 或列印；自動本機快照（預設永久保留，可依天數自訂保留期），可選**歷史版本優先使用儲存後端**（依份數保留本機離線副本、上傳後自動裁剪並支援原地差異比對、還原與重新命名），並可用 `omn assets clean` 清理未使用附件。

## 下載

| 平台 | 架構 | 安裝包（`oh-my-notes-<version>-*`） | 系統需求 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `macos-arm64.dmg` · `macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `macos-x86_64.dmg` · `macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `windows-x64-setup.exe` · `windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `windows-arm64-setup.exe` · `windows-arm64-portable.zip` | Windows 10/11 ARM64 |
| **Android** | `arm64-v8a`（推薦） | `android-arm64-v8a.apk` | Android 8.0+ (API 26+) |
| **Android** | 通用版（`arm64-v8a`、`armeabi-v7a`、`x86_64`） | `android-universal.apk` | Android 8.0+ (API 26+) |

- **macOS：** 開啟對應 `.dmg` 並將 **Oh My Notes** 拖曳至「應用程式」（`.zip` 包含相同的 `.app`）。
- **Windows 安裝版（`-setup.exe`）：** 僅安裝給目前使用者、自動將 `omn.exe` 加入 `PATH`，解除安裝絕不會刪除筆記（若出現 SmartScreen 請點選 **其他資訊 → 仍要執行**）。
- **Windows 免安裝版（`-portable.zip`）：** 解壓縮後直接執行 `oh_my_notes.exe`，設定與快取儲存在程式旁的 `data/` 資料夾。
- **Android（`.apk`）：** 現代 64 位元 ARM 手機與平板推薦安裝精簡版 `android-arm64-v8a.apk`（約 8.7 MB）；舊 32 位元 ARM 或 `x86_64` 裝置與模擬器請選擇 `android-universal.apk`（約 21 MB）。共用同一 `fdl_core` Rust 核心，支援自動直橫向平板與手機版面、立體口袋資料夾卡片、GPU 加速分段控制項、具備慣性手勢的可拖曳底部抽屜與邊緣滑出導覽欄、LIFO 返回／Escape 堆疊、自適應深色 120 Hz 白板、保留桌面中繼資料的富文本編輯、SQLite 資料庫、WebDAV/S3/Cloudflare 同步與本機 Zip64 備份。

發行版本與 `SHA256SUMS.txt` 發佈於 [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases)。桌面版（macOS `.app`、Windows 安裝版與免安裝版）支援直接從 GitHub Releases 進行 SHA-256 校驗的**應用內自動／手動更新**，可在設定中切換**自動更新**（`設定 › 關於` 與 `設定 › 網路與隱私`），下載完成後一律等待您手動點擊**重新啟動以更新**（會先儲存已開啟的文件，絕不自動重啟）。首次啟動會開啟「文件」中的 **Oh My Notes** 資料夾並附帶互動式**開始指南**，絕不覆蓋既有檔案。

## 同步與備份

自由選擇同步與備份方式，沒有官方託管雲端：

1. **內建雲端儲存同步（設定 › 同步與備份）：** 支援自有的 **S3 相容儲存桶**（S3、R2、MinIO、阿里雲 OSS、B2）、**WebDAV**（Nextcloud、堅果雲、NAS）、**Google Drive**（支援我的雲端硬碟、共用雲端硬碟與隱藏應用程式區 `appDataFolder`，可瀏覽/新增雲端資料夾或直接貼上共用雲端硬碟/資料夾連結與 ID）、**OneDrive** 或 **Dropbox**，提供背景非阻塞同步與即時取消、即時進度顯示、O(變更數) 單次請求增量游標同步（Google Drive `/changes`、OneDrive `/delta`、Dropbox 游標、WebDAV RFC 6578 `sync-collection`）、6 路多執行緒並行傳輸與文件優先逐資料夾串流同步、常數記憶體全鏈路位元組串流傳輸與分塊 E2EE 加密（支援數百 MB～GB 級大型附件，含 S3 分段上傳與 TLS `close_notify`/EOF 斷線重建連線重試）、`If-Match` 條件版本防覆蓋校驗、上傳完整性與後端原生雜湊零下載核對（含 S3 分段 ETag 與 OneDrive `quickXorHash`，無遠端原生雜湊時自動回退受控串流核驗）、iCloud 佔位檔與 SQLite WAL 一致性快照保護、桌面/CLI 統一空間綁定、Android 排程/存檔自動同步與遠端歷史版本還原、歷史版本優先儲存後端與離線回退、衝突策略、大量刪除防護與 QR Code 設定移轉。
2. **本機完整備份（設定 › 同步與備份）：** 將所有筆記空間與非敏感應用設定封裝為原子 Zip64 快照備份至任意本機資料夾（無需設定遠端後端，適合 iCloud Drive、本機掛載 OneDrive 或 NAS），支援排程自動備份、自訂最大備份數（預設無限制，超過上限時自動清除最舊備份），並提供**備份檔案管理**進行刪除或還原（還原前自動建立安全快照並支援跨裝置路徑重定位）。
3. **自建 Cloudflare Worker：** 在自己的 Cloudflare 帳號部署私有即時同步服務（D1 + Durable Objects + 可選 R2），支援端對端加密（E2EE）與區塊層級歷史紀錄（`omn log`、`omn diff`、`omn blame`、`omn revert`）。可透過 **設定 › 同步與備份**、`omn sync deploy` 或 [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) 部署——詳見 [docs/selfhost/README.md](../../docs/selfhost/README.md) 與 [cloud/selfhost/README.md](../../cloud/selfhost/README.md)。
4. **Git 鏡像與資料夾同步：** 透過 `omn sync mirror` 將資料夾鏡像至 Git，或配合 iCloud Drive、Syncthing、Git 直接同步磁碟檔案。

## 與 AI Agent 協作

內附的 `omn` 命令列工具與桌面應用共用 `fdl_core` 引擎，可讀寫大綱與區塊（`--expect-rev`、`--dry-run`）、剪藏網頁、設定資料庫檢視、操作白板與評論、執行原子化 JS 交易腳本（`omn run`），並提供 MCP stdio 伺服器（`omn mcp`）；變更即時串流至開啟中的視窗並自動留下快照。

1. **安裝 Agent Skill**（[skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md)，需 Node.js）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # 或 -a codex；省略 -a 可互動選擇
   ```

2. **將 `omn` 加入 `PATH`：** macOS 可在應用內點選 **設定 › Agent › 安裝命令列工具**（或 `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`）；Windows 安裝版會自動加入 `omn.exe`。
3. **驗證：** 執行 `omn ls` 列出已開啟的資料夾。Agent 可依 [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) 自動配置（完整指令參考：[skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)）。

### Codex 與 Claude MCP 外掛

直接向 Codex 與 Claude 提供 `omn` 與 `omn_run` MCP stdio 工具：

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

**體積：** macOS `arm64` DMG 約 26 MB · Windows `x64` 安裝包約 27 MB · Android `arm64-v8a` APK 約 8.7 MB · 無背景常駐服務。

**核心引擎與驗證：** 零配置 SIMD 搜尋（1.35 MB 文件約 0.09–0.11 ms，CJK 提速 26× / ASCII 提速 5×）、Myers 差異比對（最高提速 35×）、單區塊樣式切換（提速 >1,000×）、約 1.3 GB/s 本機 Zip64 備份（具路徑／符號連結安全還原隔離與 SQLite WAL 附屬檔清理）、有界 XML 巢狀深度與表格跨欄解析、非阻塞 MCP 標準輸入隔離與固定文件庫沙箱、桌面端簽章更新與外部應用／封裝檔防護，以及嚴格 CSP 與白名單式 Android WebView XSS/SVG 淨化、沙箱隔離本機附件與競態安全編輯／版本還原機制，並搭配 **115 項 Z3 形式化不變量證明**（`formal/z3/verify.sh`）、冪等性與歷史缺陷屬性測試及 15 項靜態衛生門檻（`python3 scripts/lint.py`）。

<sub>測試環境：Apple M5 Pro / 48 GiB，macOS 26.5，Release 建置。確定性核心配置與延遲預算門檻：`python3 tools/perf/check_core_budget.py`；完整驗證套件：`python3 scripts/check.py --full`。</sub>

### 工作區架構

| Crate | 路徑 | 用途 |
|---|---|---|
| `oh_my_notes` | `.` | 桌面 GPUI 應用（亦透過 `omn` 符號連結 / `--cli` 提供 CLI 模式） |
| `fdl_core` | `crates/core` | 不依賴 GPUI 的文件、Markdown/DocxXML、SQLite 資料庫、白板、Mermaid、網頁剪藏與同步/備份核心 |
| `oh_my_notes_cli` | `crates/cli` | 獨立 `omn` CLI、JS 腳本執行環境與 MCP 伺服器 |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows 主控台轉發層（打包為 `omn.exe`） |
| `oh_my_notes_android` | `crates/android` | Android JNI 原生核心（`cdylib`），驅動 Android 手機與平板應用（`android/` + `android-web/`） |

## 參與貢獻

歡迎至 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 回報問題與功能建議。本機驗證可透過 `python3 scripts/lint.py`、`bash formal/z3/verify.sh` 與 `python3 scripts/check.py --full` 執行。貢獻者列表見 [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)。

## 授權條款

原始碼採用 [MIT](../../LICENSE) 授權；內建圖示 `assets/icons/`（MIT）與 `assets/editor-icons/`（MIT / Lucide ISC）保留其原始授權。**Oh-My-Notes** 名稱與應用圖示不在 MIT 授權範圍內，分支或二次發行時請予以替換。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
