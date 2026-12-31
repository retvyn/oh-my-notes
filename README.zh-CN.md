<p align="center">
  <img src="assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes 图标">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>本地优先、快到跟手的跨平台笔记工作台。</b><br>
  桌面端基于 Rust + GPUI 原生绘制（macOS 与 Windows），移动端提供同源 Rust 内核的轻量化 Android 手机/平板工作台：实时排版 Markdown、手绘批注、Excalidraw 画板、多视图 SQLite 数据库、网页剪藏与 AI Agent 工具链。免费开源，默认零遥测。
</p>

<p align="center">
  <a href="README.md">English</a> · 简体中文 · <a href="docs/readme/README.zh-TW.md">繁體中文</a> · <a href="docs/readme/README.ja.md">日本語</a> · <a href="docs/readme/README.ko.md">한국어</a> · <a href="docs/readme/README.es.md">Español</a> · <a href="docs/readme/README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="最新版本"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI 状态"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64%20%7C%20Android%20arm64--v8a%20%26%20Universal-lightgrey" alt="支持 macOS arm64 与 Intel、Windows x64 与 ARM64、Android arm64-v8a 与通用版">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="使用 Rust 和 GPUI 构建">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT 许可"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-macos.svg" height="54" alt="下载 macOS 版（Apple Silicon 与 Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-windows.svg" height="54" alt="下载 Windows 版（x64 与 ARM64）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-android.svg" height="54" alt="下载 Android 版（arm64-v8a 与通用版）"></a>
</p>

<p align="center">
  <a href="#下载"><b>下载</b></a> ·
  <a href="#功能">功能</a> ·
  <a href="#同步与备份">同步</a> ·
  <a href="#与-ai-agent-协作">AI Agent</a> ·
  <a href="#性能与架构">性能</a> ·
  <a href="#参与贡献">参与贡献</a>
</p>

<p align="center">
  <img src="docs/images/readme-home.webp" width="100%" alt="Oh-My-Notes 桌面界面：左侧磨砂半透明侧栏列出文件夹，文件夹总览页将子文件夹展示为带封面缩略图的叠放卡片。">
</p>

> [!NOTE]
> Oh-My-Notes 目前处于 **Beta 阶段**，正在快速迭代。欢迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 反馈问题或建议，暂不鼓励未经讨论的 PR。

## 为什么选择 Oh-My-Notes

- **普通文件，零锁定。** 每个文件夹都是磁盘真实目录（`.md`、`.mdz`、`.xml`、`.excalidraw`、`.sqlite`），原地接入 Obsidian、VS Code 或 Git 仓库。
- **120 Hz 原生 GPU 速度。** 纯 Rust + [GPUI](https://www.gpui.rs/) 绘制，无 Electron、无 WebView；100 万字文档连续输入 P50 帧耗时仅 `5.06 ms`（低于 `8.3 ms` 的 120 Hz 预算）。
- **默认隐私，零遥测。** 无需账号、无官方托管云、崩溃日志仅留本地，支持本地 XChaCha20-Poly1305 文档/文件夹密码加密；自托管同步、AI 改写与字体下载均默认关闭，应用内 GitHub Releases 更新可在设置中随时开关，且绝不自动重启。

## 功能

### 写作、批注与代码块

<p align="center">
  <img src="docs/images/readme-write.webp" width="100%" alt="Oh-My-Notes 中打开的一篇笔记，包含标题、配图以及原生渲染的行内与块级 KaTeX 数学公式。">
</p>

- **实时 Markdown 与富文档：** 行内输入 `#`、`-`、`[]`、`>` 或用 `/` 菜单插入全量区块（`H1`–`H9`、列表、待办、高亮块、多栏、合并单元格表格、封面、属性、目录、子页面、提醒、倒计时、行内评论），支持 `@提及`、`[[双链]]` 反向引用、**`![[页面]]` 嵌入文档**（卡片/原地预览编辑与防循环引用）、**多图并排与非破坏式图片批注**、**格式刷**（单次/连续）、**多光标编辑**（`⌘D` / `Ctrl+D`、`⌥+点击`），以及保留网页/飞书粘贴结构的 DocxXML 存储。
- **智能代码块：** 支持语法高亮、完整 GFM 行内高亮、Markdown 代码块渲染预览与源码原地切换、不换行代码块流畅横向拖选与完整复制；自动记忆新建代码块的默认语言与自动换行设置，粘贴时自动识别语言。
- **手绘批注、离线公式与图表：** 12 种手绘笔触与 7 种配色（遵循系统“减弱动态效果”），以及离线原生渲染且自动适配深浅主题的 KaTeX 公式（`katex-rs`）与 Mermaid 图表（`pele-rs`）。
- **写作模式、Vim、校对与按需 AI 改写：** 内置专注、打字机、段落聚焦（`⌘⇧F`）、阅读、平滑光标、**Vim 模式**（`⌘⇧J` / `Ctrl+Shift+J`，支持普通/插入/可视模式、Flash 跳转、Which-Key 与切回英文输入法）、按需开启的 macOS / Windows 系统原生拼写与语法检查，以及按需开启的**应用内 AI 原地改写**（支持 OpenAI / Anthropic / Gemini / Ollama 自带 Key，行内 Diff 审阅与单步撤销，默认关闭）。

### 无限画板

<p align="center">
  <img src="docs/images/readme-board.webp" width="100%" alt="Oh-My-Notes 画板：示意图、数据图表与照片排布在分区中，配有手写标注、连线箭头与便签。">
</p>

支持嵌入笔记正文或保存为独立 `.excalidraw` 文件（与 excalidraw.com 互通）。支持 **Heptabase 式笔记卡片白板**（将真实笔记拖入画布连线、自动排版、侧滑抽屉实时编辑、摘录选区生成关联卡片），并提供图形、AutoShape、智能吸附箭头、手绘、便签、分区、图片裁切、套索、油漆桶、激光笔、吸色器、流程图快捷连线、Mermaid 转画板与素材库；GPUI + `vello_cpu` 混合渲染流畅承载 10,000+ 图形并支持触控板双指缩放。

### 多视图 SQLite 数据库

- **23 种字段类型、详情正文区与子数据库嵌入：** 支持独立 `.sqlite` 数据库，也可将任意文件夹直接作为数据库浏览编辑，涵盖公式、查找引用、关联、进度、评分、**笔记列**（单元格即真实笔记）、**记录详情抽屉内嵌正文编辑**、**文档内嵌入子数据库**，并支持 CSV 导入。
- **5 种原生视图：** **表格**、**看板**、**日历**、**甘特图**与**表单**共享同一套 **ViewConfig**（筛选、排序、分组、列统计、字段显隐与顺序、视图布局），并可通过 `omn table view` 命令行配置。

### 网页剪藏

- **应用内剪藏（`⌘⇧U` / `Ctrl+Shift+U`）：** 基于 Readability 提取正文，支持**正文（Article）**、**整页（Full Page）**与**书签（Bookmark）**三种模式，自动写入来源属性（`source`、`clipped`、`author`、`published`、`site`、`tags`）并将远程图片缓存至本地 `.assets/`。
- **命令行与深链：** 使用 `omn clip <url>` 剪藏网页或管道 HTML（`--mode`、`--in`、`--tag`、`--no-images`、`--kind doc|md`、`--html -`），或通过 `ohmynotes://clip` 从外部工具唤起剪藏。
- **零构建浏览器扩展：** 直接加载 [integrations/web-clipper/](integrations/web-clipper/README.md) 中的 Manifest V3 扩展，支持 Chrome、Edge、Brave、Arc 与 Firefox（`Alt+Shift+C`）——无后台常驻、无本地 HTTP 服务、零遥测。

### 工作区、外观与文档库

- **空间、标签页、目录大纲与阅读位置：** 为顶层文件夹自定义多彩**空间**（`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`）与跨空间**全局收藏**；支持固定标签页（`⌘T` / `⌘⇧T`）、可拖拽水平/垂直分屏、多窗口、窗口置顶、macOS 全局快速笔记（`⌥ Space`）、桌面与 Android 端**自动记忆并恢复每篇文档的阅读位置**（首次打开稳定停留在顶部，超长渐进加载 Markdown 同样准确恢复），以及宽屏默认侧栏展开、窄窗与分屏自动收起不遮挡正文（按需浮层展开）、记忆上次折叠状态并支持全局设置的**文档大纲**（「记住上次 / 默认展开 / 默认收起」）。
- **真实文件夹、检索与保护：** 叠放笔记卡片或可排序列表视图，多层嵌套与可撤销拖拽、原地编辑独立 `.md` 与 `.mdz`、`⌘J` 当前空间正文搜索并联动定位侧栏、正则查找替换、**文档与文件夹锁定**（含系统只读保护）、**XChaCha20-Poly1305 文档/文件夹密码加密**（锁定时屏蔽搜索与预览并支持空闲自动锁定）与自定义保留天数的回收站。
- **原生液态玻璃、工作台氛围、主题与 10 种语言：** macOS Liquid Glass / Vibrancy 与 Windows DWM 窗口材质，桌面端与 Android 共享 6 套**工作台氛围**（**日光草甸**、**青岚晨雾**、**暖白宣纸**、**纯净画室**、**黑曜夜读**、**星夜林岚**，含写实风景底图），4 套文档主题（**飞书**、**Craft**、**Notion**、**Obsidian**）、5 种**纸张预设**、自适应深色模式（`⌃⌘D`）、热重载自定义 CSS（[docs/THEMES.md](docs/THEMES.md)）、10 种界面语言（含阿拉伯语 RTL）与全自定义快捷键（`⌘ /`）。
- **导入、导出与版本历史：** 无损迁移 **Obsidian**、**Logseq**、**iA Writer**、**Typora**、**思源笔记**及任意 Markdown 文件夹；导出 **Word（`.docx`）**、**EPUB（`.epub`）**、自包含 **`.mdz`** 归档、Markdown、HTML、SVG、PDF 或打印；自动本地快照（默认永久保留，支持按天数配置保留期），可选**历史版本优先使用存储后端**（按份数保留本地离线副本、上传后自动裁剪并支持原地对比还原与重命名），并可用 `omn assets clean` 清理无引用附件。

## 下载

| 平台 | 架构 | 安装包（`oh-my-notes-<version>-*`） | 系统要求 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `macos-arm64.dmg` · `macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `macos-x86_64.dmg` · `macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `windows-x64-setup.exe` · `windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `windows-arm64-setup.exe` · `windows-arm64-portable.zip` | Windows 10/11 ARM64 |
| **Android** | `arm64-v8a`（推荐） | `android-arm64-v8a.apk` | Android 8.0+ (API 26+) |
| **Android** | 通用版（`arm64-v8a`、`armeabi-v7a`、`x86_64`） | `android-universal.apk` | Android 8.0+ (API 26+) |

- **macOS：** 打开对应 `.dmg` 并将 **Oh My Notes** 拖入「应用程序」（`.zip` 包含同一个 `.app`）。
- **Windows 安装版（`-setup.exe`）：** 默认仅安装至当前用户、自动将 `omn.exe` 加入 `PATH`，卸载不删笔记（如遇 SmartScreen 请点 **更多信息 → 仍要运行**）。
- **Windows 便携版（`-portable.zip`）：** 解压后直接运行 `oh_my_notes.exe`，配置与缓存保存在程序旁的 `data/` 目录。
- **Android（`.apk`）：** 现代 64 位 ARM 手机与平板推荐安装精简版 `android-arm64-v8a.apk`（约 8.7 MB）；旧 32 位 ARM 或 `x86_64` 设备/模拟器可安装 `android-universal.apk`（约 21 MB）。与桌面端共用 `fdl_core` Rust 引擎，自适应平板横竖屏与手机布局，配备立体感口袋文件夹卡片、GPU 加速分段控件、惯性可拖拽底部抽屉与边缘滑出导航栏、LIFO 返回/Escape 栈、自适应深色 120 Hz 画板、无损保留桌面元数据的富文档编辑、SQLite 数据库、WebDAV/S3/Cloudflare 同步与本地 Zip64 备份。

发行版与 `SHA256SUMS.txt` 见 [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases)。桌面版（macOS `.app`、Windows 安装版与便携版）支持直接从 GitHub Releases 进行 SHA-256 校验的**应用内自动/手动更新**，可在设置中开关**自动更新**（`设置 › 关于` 与 `设置 › 网络与隐私`），更新下载完成后会等待你手动点击**重启以更新**（先保存已打开文档，绝不自动重启）。首次启动会打开「文稿」中的 **Oh My Notes** 文件夹并附带交互式**开始指南**，绝不覆盖已有笔记。

## 同步与备份

自由选择同步与备份方式，无官方托管云：

1. **内置云存储同步（设置 › 同步与备份）：** 接入自有的 **S3 兼容存储桶**（S3、R2、MinIO、阿里云 OSS、B2）、**WebDAV**（Nextcloud、坚果云、NAS）、**Google Drive**（支持我的云端硬盘、团队共享盘与隐藏应用区 `appDataFolder`，可浏览/新建云端目录或直接粘贴共享盘/文件夹链接与 ID）、**OneDrive** 或 **Dropbox**，支持后台非阻塞同步与随时取消、实时进度显示、O(变更数) 单次请求增量游标同步（Google Drive `/changes`、OneDrive `/delta`、Dropbox 游标、WebDAV RFC 6578 `sync-collection`）、6 路多线程并发传输与文档优先按目录流式同步、常量内存全链路字节流式传输与分块 E2EE 加密（适配数百 MB～GB 级大附件，含 S3 分片上传与 TLS `close_notify`/EOF 断连自动重建连接重试）、`If-Match` 条件版本防覆盖校验、上传完整性与后端原生哈希零下载核对（含 S3 分片 ETag 与 OneDrive `quickXorHash`，无远端原生哈希时回退受控流式核验）、iCloud 占位文件与 SQLite WAL 一致性快照保护、桌面/CLI 统一空间绑定、Android 定时/保存自动同步与远端历史版本恢复、历史版本优先存储后端与断网回退、冲突策略、批量删除保护与二维码配置迁移。
2. **本地完整备份（设置 › 同步与备份）：** 将全部笔记空间与非敏感应用配置打包为原子 Zip64 快照备份至任意本地目录（无需配置远端服务，天然适配 iCloud Drive、本地挂载 OneDrive 或 NAS），支持定时自动备份、自定义最大备份数（默认无限制，超限时自动清理最旧归档），并通过**备份文件管理**安全删除或恢复（恢复前自动留存安全快照并支持跨设备路径重定向）。
3. **自部署 Cloudflare Worker：** 部署在自有 Cloudflare 账号上的私有实时同步服务（D1 + Durable Objects + 可选 R2），支持 E2EE 与块级历史审计（`omn log`、`omn diff`、`omn blame`、`omn revert`）。可在「设置 › 同步与备份」一键部署、执行 `omn sync deploy`，或点击 [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost)——国内自定义域名与完整步骤见 [docs/selfhost/README.md](docs/selfhost/README.md)。
4. **Git 镜像与目录同步：** 用 `omn sync mirror` 镜像至 Git 仓库，或配合 iCloud 云盘、Syncthing、Git 直接同步磁盘文件。

## 与 AI Agent 协作

内置命令行 `omn` 与桌面端共用 `fdl_core` 引擎，支持大纲与块级读写（`--expect-rev`、`--dry-run`）、网页剪藏、数据库视图、画板与评论操作、原子化 JS 事务脚本（`omn run`）以及 MCP stdio 服务（`omn mcp`），写入实时同步至已打开窗口并自动留存快照。

1. **安装 Agent Skill**（[skills/oh-my-notes/SKILL.md](skills/oh-my-notes/SKILL.md)，需 Node.js）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # 或 -a codex；省略 -a 可交互选择
   ```

2. **将 `omn` 加入 `PATH`：** macOS 在应用内点击 **设置 › Agent › 安装命令行工具**（或 `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`）；Windows 安装版会自动加入 `PATH`。
3. **验证：** 执行 `omn ls` 列出已打开文件夹。也可以将 [docs/AGENT_INSTALL.md](docs/AGENT_INSTALL.md) 交给 Agent 自动配置（完整命令参考见 [skills/oh-my-notes/references/guide.md](skills/oh-my-notes/references/guide.md)）。

### Codex 与 Claude MCP 插件

直接向 Codex 与 Claude 暴露 `omn` 与 `omn_run` MCP stdio 工具：

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

详见 [integrations/codex/README.md](integrations/codex/README.md) 与 [integrations/claude/README.md](integrations/claude/README.md)（含 Windows `omn.exe` 配置）。

## 性能与架构

在 **1,001,307 字符**、549 章混合文档中连续操作 100 次的每帧耗时（120 Hz 预算为 `8.3 ms`）：

| 操作 | P50 | P95 |
|---|---:|---:|
| 连续输入 | **5.06 ms** | 5.78 ms |
| 连续退格 | **4.99 ms** | 5.55 ms |
| 连续滚动 | **2.08 ms** | 4.14 ms |

**体量：** macOS `arm64` DMG 约 26 MB · Windows `x64` 安装包约 27 MB · Android `arm64-v8a` APK 约 8.7 MB · 无后台常驻服务。

**核心引擎与验证：** 零分配 SIMD 检索（1.35 MB 文档约 0.09–0.11 ms，CJK 提速 26× / ASCII 提速 5×）、Myers 差异计算（最高提速 35×）、单块格式切换（提速 >1,000×）、约 1.3 GB/s 本地 Zip64 备份（含路径/符号链接安全恢复隔离与 SQLite WAL 附属文件清理）、有界 XML 嵌套深度与表格跨度解析、非阻塞 MCP 标准输入隔离与固定文档库沙箱、桌面端签名更新与外部应用/捆绑包确认防护，以及严格 CSP 与白名单式 Android WebView XSS/SVG 净化、沙箱隔离本地附件与竞态安全编辑/版本恢复链路，并配备 **115 项 Z3 形式化不变量证明**（`formal/z3/verify.sh`）、幂等性与历史缺陷属性测试以及 15 项静态卫生门禁（`python3 scripts/lint.py`）。

<sub>测试环境：Apple M5 Pro / 48 GiB，macOS 26.5，Release 构建。确定性核心分配与延迟预算门禁：`python3 tools/perf/check_core_budget.py`；全量验证套件：`python3 scripts/check.py --full`。</sub>

### 工作区架构

| Crate | 路径 | 职责 |
|---|---|---|
| `oh_my_notes` | `.` | 桌面 GPUI 应用（通过 `omn` 软链或 `--cli` 同时提供命令行模式） |
| `fdl_core` | `crates/core` | 零 GPUI 依赖的文档、Markdown/DocxXML、SQLite 数据库、画板、Mermaid、网页剪藏与同步/备份核心 |
| `oh_my_notes_cli` | `crates/cli` | 独立 `omn` CLI、JS 事务脚本引擎与 MCP 服务 |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows 控制台垫片（打包为 `omn.exe`） |
| `oh_my_notes_android` | `crates/android` | Android JNI 原生核心（`cdylib`），驱动 Android 手机/平板应用（`android/` + `android-web/`） |

## 参与贡献

欢迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 反馈问题与建议。本地可通过 `python3 scripts/lint.py`、`bash formal/z3/verify.sh` 与 `python3 scripts/check.py --full` 运行全量验证。贡献者列表见 [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)。

## 开源许可

源代码基于 [MIT](LICENSE) 许可开源；内置图标 `assets/icons/`（MIT）与 `assets/editor-icons/`（MIT / Lucide ISC）遵循原有许可。**Oh-My-Notes** 名称与应用图标不在 MIT 授权范围内，fork 或二次发行时请予以替换。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
