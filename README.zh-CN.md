<p align="center">
  <img src="assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes 图标">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>本地优先、快到跟手的桌面笔记工作台。</b><br>
  基于 Rust + GPUI 原生绘制，面向 macOS 与 Windows：实时排版 Markdown、手绘批注、Excalidraw 白板、多视图 SQLite 数据库、网页剪藏与 AI Agent 工具链。免费开源，默认零遥测。
</p>

<p align="center">
  <a href="README.md">English</a> · 简体中文 · <a href="docs/readme/README.zh-TW.md">繁體中文</a> · <a href="docs/readme/README.ja.md">日本語</a> · <a href="docs/readme/README.ko.md">한국어</a> · <a href="docs/readme/README.es.md">Español</a> · <a href="docs/readme/README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="最新版本"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI 状态"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64-lightgrey" alt="支持 macOS arm64 与 Intel、Windows x64 与 ARM64">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="使用 Rust 和 GPUI 构建">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT 许可"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-macos.svg" height="54" alt="下载 macOS 版（Apple Silicon 与 Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-windows.svg" height="54" alt="下载 Windows 版（x64 与 ARM64）"></a>
</p>

<p align="center">
  <a href="#下载"><b>下载</b></a> ·
  <a href="#功能">功能</a> ·
  <a href="#同步与备份">同步</a> ·
  <a href="#与-ai-agent-协作">AI Agent</a> ·
  <a href="#性能与架构">性能</a> ·
  <a href="docs/BUILD_PLATFORMS.md">构建与打包</a> ·
  <a href="CONTRIBUTING.md">参与开发</a>
</p>

<p align="center">
  <img src="docs/images/readme-home.webp" width="100%" alt="Oh-My-Notes 桌面界面：左侧磨砂半透明侧栏列出文件夹，文件夹总览页将子文件夹展示为带封面缩略图的叠放卡片。">
</p>

> [!NOTE]
> Oh-My-Notes 目前处于 **Beta 阶段**，正在快速迭代。欢迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 反馈问题或建议，暂不鼓励未经讨论的 PR。

## 为什么选择 Oh-My-Notes

- **普通文件，零锁定。** 每个文件夹都是磁盘真实目录（`.md`、`.xml`、`.excalidraw`、`.sqlite`），原地接入 Obsidian、VS Code 或 Git 仓库。
- **120 Hz 原生 GPU 速度。** 纯 Rust + [GPUI](https://www.gpui.rs/) 绘制，无 Electron、无 WebView；100 万字文档连续打字中位帧耗时仅 `5.06 ms`（低于 `8.3 ms` 的 120 Hz 预算）。
- **一站式本地工作台。** 笔记、手绘批注、离线 KaTeX/Mermaid、Excalidraw 白板、五视图 SQLite 数据库、网页剪藏与多彩空间，全部收进一个轻量的原生桌面应用。
- **默认隐私，零遥测。** 无需账号、无官方托管云、崩溃日志仅留本地；更新检查、自托管同步与字体下载均默认关闭。

## 功能

### 写作、批注与代码块

<p align="center">
  <img src="docs/images/readme-write.webp" width="100%" alt="Oh-My-Notes 中打开的一篇笔记，包含标题、配图以及原生渲染的行内与块级 KaTeX 数学公式。">
</p>

- **实时 Markdown 与富文档：** 输入 `#`、`-`、`[]`、`>` 即时排版，或用 `/` 唤出全量插入菜单（1–9 级标题、列表、待办、高亮块、多栏、合并单元格表格、封面、属性、目录、子页面、提醒、倒计时、行内评论）。支持 `@提及`、`[[双链]]` 反向引用，以及完整保留网页/飞书粘贴结构的 DocxXML。
- **智能代码块：** Markdown 代码块支持实时 GFM 渲染预览（点击切回源码与显示/隐藏切换）及完整 GFM 行内高亮；自动记忆新建代码块的默认语言与自动换行状态，粘贴代码时自动识别语言。
- **手绘批注、离线公式与图表：** 12 种手绘笔触与 7 种配色（遵循系统“减弱动态效果”），以及离线原生渲染且自动适配深浅主题的 KaTeX 公式（`katex-rs`）与 Mermaid 图表（`pele-rs`）。
- **写作模式、Vim 与原生校对：** 内置专注、打字机、段落聚焦（`⌘⇧F`）、阅读、平滑光标、**Vim 模式**（`⌘⇧J` / `Ctrl+Shift+J`，支持普通/插入/可视模式、Flash 跳转、Which-Key 与切回英文输入法），以及按需开启的 macOS / Windows 系统原生拼写与语法检查。

### 无限画板

<p align="center">
  <img src="docs/images/readme-board.webp" width="100%" alt="Oh-My-Notes 画板：示意图、数据图表与照片排布在分区中，配有手写标注、连线箭头与便签。">
</p>

支持嵌入笔记正文或保存为独立 `.excalidraw` 文件（与 excalidraw.com 互通）。提供图形、AutoShape、智能吸附箭头、手绘、便签、分区、图片裁切、套索、油漆桶、激光笔、吸色器、流程图快捷连线、Mermaid 转画板与素材库；GPUI + `vello_cpu` 混合渲染流畅承载 10,000+ 图形并支持触控板双指缩放。

### 多视图 SQLite 数据库

- **23 种字段类型与文件夹数据库：** 支持独立 `.sqlite` 数据库，也可将任意文件夹直接作为数据库浏览编辑，涵盖公式、查找引用、关联、进度、评分以及**笔记列**（单元格即真实笔记），并支持 CSV 导入。
- **5 种原生视图：** **表格**、**看板**、**日历**、**甘特图**与**表单**共享同一套 **ViewConfig** 配置（筛选、排序、分组、列统计、字段显隐与排序、看板分组列、日历/甘特图日期与时间刻度、表单必填字段），并可通过 `omn table view` 命令行配置。

### 网页剪藏

- **应用内剪藏弹窗（`⌘⇧U` / `Ctrl+Shift+U`）：** 基于 Readability 提取正文，提供**正文（Article）**、**整页（Full Page）**与**书签（Bookmark）**三种模式，自动写入来源属性（`source`、`clipped`、`author`、`published`、`site`、`tags`）并将远程图片缓存至本地 `.assets/`。
- **命令行与深链触发：** 使用 `omn clip <url>` 剪藏网页或管道 HTML（支持 `--mode`、`--in`、`--tag`、`--no-images`、`--kind doc|md`、`--html -`），或通过 `ohmynotes://clip` 从外部应用唤起剪藏。
- **零构建浏览器扩展：** 直接加载 [integrations/web-clipper/](integrations/web-clipper/README.md) 中的 Manifest V3 扩展，支持 Chrome、Edge、Brave、Arc 与 Firefox（`Alt+Shift+C`）——无后台常驻、无本地 HTTP 服务、零遥测。

### 工作区、外观与文档库

- **空间、标签页与分屏：** 为顶层文件夹自定义多彩**空间**（`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`）与跨空间**全局收藏**；支持固定标签页（`⌘T` / `⌘⇧T`）、可拖拽水平/垂直分屏、多窗口、窗口置顶与 macOS 全局快速笔记（`⌥ Space`）。
- **真实文件夹与检索：** 叠放笔记卡片或可排序列表视图，多层嵌套与可撤销拖拽、原地打开单个 `.md`、`⌘J` 全局正文搜索、正则查找替换与自定义保留天数的回收站。
- **原生液态玻璃、主题与 10 种语言：** macOS Liquid Glass / Vibrancy 与 Windows DWM 窗口材质、4 套主题（**飞书**、**Craft**、**Notion**、**Obsidian**）、5 种**纸张预设**、自适应深色模式（`⌃⌘D`）、热重载自定义 CSS（[docs/THEMES.md](docs/THEMES.md)）、10 种界面语言（含阿拉伯语 RTL）与全自定义快捷键（`⌘ /`）。
- **导入、导出与版本历史：** 无损迁移 **Obsidian**、**Logseq**、**iA Writer**、**Typora**、**思源笔记**及任意 Markdown 文件夹；导出 Markdown、HTML、SVG、PDF 或打印；自动本地快照（最高 30 份）支持原地对比还原，并可用 `omn assets clean` 清理无引用附件。

## 下载

| 平台 | 架构 | 安装包 | 系统要求 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS：** 打开对应 `.dmg` 并将 **Oh My Notes** 拖入「应用程序」（`.zip` 包含同一个 `.app`）。
- **Windows 安装版（`-setup.exe`）：** 默认仅安装至当前用户、自动将 `omn.exe` 加入 `PATH`，卸载不删笔记（如遇 SmartScreen 请点 **更多信息 → 仍要运行**）。
- **Windows 便携版（`-portable.zip`）：** 解压后直接运行 `oh_my_notes.exe`，配置与缓存保存在程序旁的 `data/` 目录。

发行版与 `SHA256SUMS.txt` 见 [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases)，源码构建见 [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md)。首次启动会打开「文稿」中的 **Oh My Notes** 文件夹并附带交互式**开始指南**，绝不覆盖已有笔记。

## 同步与备份

Oh-My-Notes 不提供官方托管云，数据归属完全由你掌控：

1. **内置云存储同步（设置 › 同步）：** 接入自有的 **S3 兼容存储桶**（S3、R2、MinIO、阿里云 OSS、B2）、**WebDAV**（Nextcloud、坚果云、NAS）、**Google Drive**、**OneDrive** 或 **Dropbox**，支持客户端加密、冲突策略、批量删除保护、定时同步与二维码配置迁移。
2. **自部署 Cloudflare Worker：** 部署在自有 Cloudflare 账号上的私有实时同步服务（D1 + Durable Objects + 可选 R2），支持 E2EE 与块级历史审计（`omn log`、`omn diff`、`omn blame`、`omn revert`）。可在「设置 › 同步」一键部署、执行 `omn sync deploy`，或点击 [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost)——国内自定义域名与完整步骤见 [docs/selfhost/README.md](docs/selfhost/README.md)。
3. **Git 镜像与目录同步：** 用 `omn sync mirror` 镜像至 Git 仓库，或配合 iCloud 云盘、Syncthing、Git 直接同步磁盘文件。

## 与 AI Agent 协作

内置命令行 `omn` 与桌面端共用 `fdl_core` 引擎，支持大纲与块级读写（`--expect-rev`、`--dry-run`）、网页剪藏（`omn clip`）、数据库视图配置（`omn table view`）、画板与评论操作、原子化 JS 事务脚本（`omn run`）以及 MCP stdio 服务（`omn mcp` / `omn mcp --app`）。写入实时同步至已打开窗口，自动留存快照且零遥测。

1. **安装 Agent Skill**（[skills/oh-my-notes/SKILL.md](skills/oh-my-notes/SKILL.md)，需 Node.js）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # 或 -a codex；省略 -a 可交互选择
   ```

2. **将 `omn` 加入 `PATH`：** macOS 在应用内点击 **设置 › Agent › 安装命令行工具**（或 `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`）；Windows 安装版会自动加入 `PATH`。
3. **验证：** 执行 `omn ls` 列出已打开文件夹。也可以将 [docs/AGENT_INSTALL.md](docs/AGENT_INSTALL.md) 交给 Agent 自动配置（完整命令参考见 [skills/oh-my-notes/references/guide.md](skills/oh-my-notes/references/guide.md)）。

### Codex 与 Claude MCP 插件

暴露 `omn` 与 `omn_run` 工具（在支持 MCP Apps 的宿主侧栏中可直接打开编辑）：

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

**体量与运行时：** macOS 安装包约 18 MB · Windows 安装包约 14 MB · 纯原生 Rust + GPUI（无 Electron、无 WebView、无后台常驻服务）。

<sub>测试环境：Apple M5 Pro / 48 GiB，macOS 26.5，Release 构建。复现步骤、核心分配预算门禁（`tools/perf/check_core_budget.py`）与 5 场景 GUI 基准（`tools/perf/oh_my_notes_bench.py`）见 [docs/PERFORMANCE.md](docs/PERFORMANCE.md)。</sub>

### 工作区架构

| Crate | 路径 | 职责 |
|---|---|---|
| `oh_my_notes` | `.` | 桌面 GPUI 应用（通过 `omn` 软链或 `--cli` 同时提供命令行模式） |
| `fdl_core` | `crates/core` | 零 GPUI 依赖的文档、Markdown/DocxXML、SQLite 数据库、画板、Mermaid、网页剪藏与同步核心 |
| `oh_my_notes_cli` | `crates/cli` | 独立 `omn` CLI、JS 事务脚本引擎与 MCP 服务 |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows 控制台垫片（打包为 `omn.exe`） |

## 路线图

- [x] 富文档、实时 Markdown、智能代码块（实时 Markdown 预览、GFM 高亮、记忆默认配置、粘贴自动识别语言）、12 种手绘批注、离线 KaTeX 与 Mermaid
- [x] 嵌入式与独立 Excalidraw 白板（基于 `vello_cpu`，流畅承载 10,000+ 图形）
- [x] 多视图 SQLite 数据库与文件夹数据库（23 种字段类型；表格、看板、日历、甘特图、表单，共享 ViewConfig 与 `omn table view`）
- [x] 网页剪藏（应用内弹窗、Readability 正文提取、本地图片缓存、`omn clip`、`ohmynotes://clip`、零构建 MV3 扩展）
- [x] 多彩空间、全局收藏、多窗口、标签页、分屏、写作与 Vim 模式及系统原生拼写/语法检查
- [x] 原生液态玻璃、4 套主题、5 种纸张预设、热重载 CSS、10 种界面语言与无损迁移导入（Obsidian、Logseq、思源笔记、Typora、iA Writer）
- [x] `omn` 命令行、原子化 JS 事务脚本、Agent Skill 与 Codex / Claude MCP 插件
- [x] 自托管同步（S3、WebDAV、Google Drive、OneDrive、Dropbox、Cloudflare Worker 端到端加密与 Git 镜像）
- [x] 四大原生桌面平台：macOS Apple Silicon、macOS Intel、Windows x64、Windows ARM64

## 参与贡献

欢迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 反馈问题与建议。本地构建、测试分级、静态门禁（`python3 scripts/lint.py`）与规范见 [CONTRIBUTING.md](CONTRIBUTING.md) 与 [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md)。贡献者列表见 [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)。

## 开源许可

源代码基于 [MIT](LICENSE) 许可开源；内置图标 `assets/icons/`（MIT）与 `assets/editor-icons/`（MIT / Lucide ISC）遵循原有许可。**Oh-My-Notes** 名称与应用图标不在 MIT 授权范围内，fork 或二次发行时请予以替换。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
