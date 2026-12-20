<p align="center">
  <img src="assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes 图标">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>本地优先、快到跟手的桌面笔记工作台。</b><br>
  基于 Rust + GPUI 原生绘制，面向 macOS 与 Windows：真实文件夹与多彩空间、实时排版 Markdown 与手绘批注、离线数学公式与 Mermaid 图表、Excalidraw 白板、SQLite 数据库与 AI Agent 工具链。免费开源，默认零遥测。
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
> Oh-My-Notes 目前处于 **Beta 阶段**，仍在快速迭代。遇到问题或有功能建议，欢迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 反馈。目前我们更推荐先提 issue 再讨论 PR，以便保持高效评审。

## 为什么选择 Oh-My-Notes

- **普通文件，零锁定。** 侧栏里的每个文件夹都是磁盘上真实的目录：Markdown 是 `.md`，富文本文档是 `.xml`，白板是 `.excalidraw`，数据库是 `.sqlite`。原地接入现有目录，与 Obsidian、VS Code、Git 无缝共存；哪天不用 Oh-My-Notes，所有文件都在原地。
- **120 Hz 原生 GPU 渲染。** 整个界面由 Rust 与 [GPUI](https://www.gpui.rs/) 直接通过 GPU 绘制，没有 Electron，也不是 WebView 套壳。在 100 万字混合文档中连续打字，每帧中位耗时仅 `5.06 ms`（120 Hz 屏幕单帧预算为 `8.3 ms`）。
- **空间、标签页与自由分屏。** 将顶层文件夹组织为多彩**空间（Spaces）**并置顶**全局收藏**，支持多窗口、浏览器式标签页与水平/垂直自由分屏，也可随时切入专注、打字机、阅读或 **Vim** 模式。
- **写作、手绘批注、画板与数据库合一。** 实时排版 Markdown、12 种手绘文字批注、离线 KaTeX 数学公式与 Mermaid 图表、嵌入式 Excalidraw 白板与 SQLite 数据库，全部收进一个轻量的原生程序里。
- **默认隐私，零遥测。** 无需账号、没有官方托管云、崩溃日志仅留本地磁盘、默认不主动联网。更新检查、自部署同步与可选字体下载在未显式配置前均保持关闭。

## 功能

### 写作与手绘批注

<p align="center">
  <img src="docs/images/readme-write.webp" width="100%" alt="Oh-My-Notes 中打开的一篇笔记，包含标题、配图以及原生渲染的行内与块级 KaTeX 数学公式。">
</p>

- **实时 Markdown 与富文本文档：** 敲下 `#`、`-`、`[]` 或 `>` 即时排版，输入 `/` 唤出全量插入菜单：1–9 级标题、列表、待办、引用、高亮块、多栏布局、支持合并单元格的表格、语法高亮代码块、封面图、文档属性、目录大纲、子页面、提醒、倒计时与行内评论。支持 `@提及` 与 `[[双链]]` 反向引用；富文本采用飞书 DocxXML 格式存储，从网页或飞书粘贴时完整保留结构。
- **12 种手绘文字批注：** 支持波浪线、圈出、荧光笔、手绘下划线、直线、点状下划线、双下划线、手绘删除线、打叉、箭头、括号与方框共 12 种笔触与 7 种配色，带平滑手绘展开动效（遵循系统“减弱动态效果”设置）。
- **离线 KaTeX 公式与 Mermaid 图表：** 行内/块级 LaTeX 数学公式（`katex-rs`）与纯 Rust 渲染的 Mermaid 图表（`pele-rs`）全部离线原生绘制，并自动适配浅色/深色主题配色。
- **写作模式、Vim 模式与原生拼写检查：** 内置专注模式、打字机模式、段落聚焦（`⌘⇧F`）、阅读模式、平滑光标与仅放大正文。按 `⌘⇧J`（Windows 为 `Ctrl+Shift+J`）开启 **Vim 模式**（普通/插入/可视模式、块状光标、Flash 跳转、Which-Key 键位提示，以及回到普通模式自动切回英文输入法）。支持按需开启 **macOS / Windows 系统原生拼写与语法检查**，自动识别语言并支持本地自定义词典。

### 无限画板

<p align="center">
  <img src="docs/images/readme-board.webp" width="100%" alt="Oh-My-Notes 画板：示意图、数据图表与照片排布在分区中，配有手写标注、连线箭头与便签。">
</p>

内置 Excalidraw 兼容白板：既可以直接嵌入笔记正文，也能保存为独立的 `.excalidraw` 文件并与 excalidraw.com 互通。工具涵盖基础图形、AutoShape 自动识别、智能吸附箭头、手绘画笔、文字、便签、分区、图片与裁切、套索、油漆桶填充、激光笔、吸色器、流程图快捷连线、Mermaid 转画板与图形素材库。基于 GPUI + `vello_cpu` 混合渲染，超过 10,000 个图形依然丝滑，支持触控板双指缩放。

### 多彩空间、标签页、分屏与真实文件夹

- **多彩空间与全局收藏：** 为每个顶层文件夹自定义主题色、着色强度与图标/Emoji；用 `⌃⌘1`–`⌃⌘9`（macOS）或 `Alt+1`–`Alt+9`（Windows）瞬间切换空间，跨空间置顶**全局收藏**。
- **标签页、自由分屏与多窗口：** 支持固定标签页（`⌘T` 新建、`⌘⇧T` 恢复关闭标签、`⌘1`–`⌘9` 跳转）、可拖拽分割线的水平与垂直分屏、多独立窗口、窗口置顶，以及 macOS 全局快速笔记（`⌥ Space`）。
- **真实文件夹视图与检索：** 子文件夹以叠放笔记卡片或可排序列表展示，支持多层嵌套与可撤销拖拽、原地打开单个 `.md` 文件、`⌘J` 全局标题与正文搜索、文档内正则查找替换，以及可自定义保留天数的回收站。

### 结构化 SQLite 数据库

支持独立的 `.sqlite` 数据库，也能将任意文件夹直接作为**文件夹数据库**视图浏览与编辑。内置 **23 种字段类型**（文本、单选、多选、人员、日期、附件、数字、复选框、超链接、公式、查找引用、自动编号、电话、邮箱、位置、条码、进度、货币、评分、关联、创建时间、更新时间，以及**笔记列**——每个单元格都是一篇真实笔记），支持筛选、排序、分组、列统计与 CSV 导入。

### 原生液态玻璃、主题与 10 种界面语言

- **液态玻璃与原生毛玻璃：** macOS 原生 Liquid Glass / Vibrancy 与 Windows DWM 窗口材质，提供透明度滑块与**全局液态玻璃**开关（进入全屏时自动恢复不透明）。
- **主题、纸张预设与自定义 CSS：** 内置 4 套文档风格（**飞书**、**Craft**、**Notion**、**Obsidian**）与 5 种**纸张预设**（**默认**、**暖纸**、**羊皮纸**、**青苔**、**岩灰**），自动推算深色模式（`⌃⌘D`），支持独立选择界面/正文/代码字体，也支持实时热重载的自定义 CSS（见 [docs/THEMES.md](docs/THEMES.md)）。
- **10 种界面语言与全自定义快捷键：** 英文、简体中文、繁体中文、日文、韩文、法文、西班牙文、阿拉伯文（完整 RTL 与连写排版）、土耳其文与越南文。按 `⌘ /`（Windows 为 `Ctrl + /`）可查看、改绑或清除任意快捷键。

### 导入、导出与版本历史

- **无损迁移旧笔记：** 通过 **文件 › 从其他应用导入…** 自动发现本机的 **Obsidian**（保留 `[[双链]]`）、**Logseq**、**iA Writer**、**Typora** 与 **思源笔记**工作空间（数据库自动转为数据表），也可直接导入任意 Markdown 文件夹，绝不修改原文件。
- **多格式导出：** 支持导出为 Markdown、HTML、SVG（画板）、PDF，或直接打印。
- **本地版本历史与清理：** 每次保存自动留存快照（默认 20 份，最高 30 份），支持原地对比改动、命名快照与一键还原；可在「设置 › 同步」或通过 `omn assets clean` 清理无引用图片与附件。

## 下载

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-macos.svg" height="54" alt="下载 macOS 版（Apple Silicon 与 Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="docs/images/download-windows.svg" height="54" alt="下载 Windows 版（x64 与 ARM64）"></a>
</p>

| 平台 | 架构 | 安装包 | 系统要求 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13 及以上 |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13 及以上 |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809) 及以上 |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS（Apple Silicon 与 Intel）：** 打开对应架构的 `.dmg`，将 **Oh My Notes** 拖入「应用程序」后启动。`.zip` 包含同一个 `.app` 应用包。
- **Windows（`x64` 与 `ARM64` 安装版）：** 运行 `-setup.exe`，默认仅安装到当前用户目录，自动将 `omn.exe` 加入 `PATH`，卸载不会删除你的笔记。首次启动如遇 SmartScreen 提示，点击 **更多信息 → 仍要运行**。
- **Windows（`x64` 与 `ARM64` 便携版）：** 解压 `-portable.zip` 直接运行 `oh_my_notes.exe`。配置、日志与缓存保存在程序旁的 `data/` 目录，文档库位置由你决定。

所有发行版与 `SHA256SUMS.txt` 校验文件均发布于 [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases)。如需针对任一平台从源码构建或打包，见 [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md)。

首次启动会直接打开「文稿」中的 **Oh My Notes** 文件夹，并附带一套交互式**开始指南**，十分钟带你熟悉核心功能；已有的笔记不会被覆盖。

## 同步与备份

Oh-My-Notes 不提供官方托管云存储，你的数据完全掌握在自己手中：

1. **内置云存储同步（设置 › 同步）：** 直接接入你自己的 **S3 兼容存储桶**（AWS S3、Cloudflare R2、MinIO、阿里云 OSS、Backblaze B2）、**WebDAV 服务器**（Nextcloud、坚果云、NAS）、**Google Drive**、**OneDrive** 或 **Dropbox**，支持客户端加密、冲突策略配置、大批量删除保护、定时自动同步与二维码配置迁移。
2. **自部署 Cloudflare Worker：** 将私有实时同步服务部署在你自己的 Cloudflare 账号上（D1 + Durable Objects + 可选 R2），支持端到端加密（E2EE）与块级历史审计（`omn log`、`omn diff`、`omn blame`、`omn revert`）。可在应用内「设置 › 同步 › 部署到 Cloudflare」一键部署、通过 `omn sync deploy` 部署，或点击 [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) 按钮部署。中国大陆自定义域名配置与详细步骤见 [docs/selfhost/README.md](docs/selfhost/README.md)。
3. **Git 镜像与本地同步：** 使用 `omn sync mirror` 将文件夹镜像推送至 Git 仓库，或配合 iCloud 云盘、Syncthing、Git 直接同步磁盘文件。

## 与 AI Agent 协作

随应用附带的命令行工具 `omn` 与桌面端共用同一套 `fdl_core` 引擎，可按大纲与块级粒度读取和编辑文档库，支持乐观锁（`--expect-rev`）与 `--dry-run` 差异预览、移动文档时自动重写双链、操作数据库/画板/评论、通过 `omn run` 执行原子化 JavaScript 事务脚本，并内置 MCP stdio 服务（`omn mcp` / `omn mcp --app`）。Agent 的改动会实时呈现在已打开的窗口中，每次写入自动留存历史快照，且默认零遥测。

1. **安装 Agent Skill**（[skills/oh-my-notes/SKILL.md](skills/oh-my-notes/SKILL.md)，需要 Node.js）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # 或 -a codex；省略 -a 可交互选择
   ```

2. **将 `omn` 加入 `PATH`：**
   - **macOS：** 在应用内点击 **设置 › Agent › 安装命令行工具**（软链至 `~/.local/bin`），或手动执行 `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`。
   - **Windows：** 安装程序会自动把 `omn.exe` 加入 `PATH`（重开终端生效）。
3. **验证：** 运行 `omn ls` 列出 Oh-My-Notes 当前打开的文件夹。

你也可以直接把 [docs/AGENT_INSTALL.md](docs/AGENT_INSTALL.md) 交给 Agent 让它自动完成配置（完整脚本与命令参考见 [skills/oh-my-notes/references/guide.md](skills/oh-my-notes/references/guide.md)）。

### Codex 与 Claude MCP 插件

安装插件后即可为 Agent 提供 `omn` / `omn_run` 工具，并在支持 MCP Apps 的宿主侧栏中直接打开 Oh-My-Notes 编辑同一份笔记：

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

详细配置（含 Windows 原生 `omn.exe` MCP 注册方式）见 [integrations/codex/README.md](integrations/codex/README.md) 与 [integrations/claude/README.md](integrations/claude/README.md)。

## 性能与架构

在一篇 **1,001,307 字符**、549 章的混合文档中连续操作 100 次的每帧处理耗时：

| 操作 | P50 | P95 |
|---|---:|---:|
| 连续输入 | **5.06 ms** | 5.78 ms |
| 连续退格 | **4.99 ms** | 5.55 ms |
| 连续滚动 | **2.08 ms** | 4.14 ms |

120 Hz 显示器的单帧预算为 `8.3 ms`；即使在百万字文档下的 P95 仍保有充裕余量。

| 指标 | 数值 |
|---|---|
| macOS 安装包 | 约 18 MB |
| Windows 安装包 | 约 14 MB |
| 运行时 | 纯原生 Rust + GPUI — 无 Electron、无 WebView 壳、无后台常驻服务 |

<sub>测试环境：Apple M5 Pro / 48 GiB，macOS 26.5，Release 构建。完整复现步骤、核心分配预算门禁（`tools/perf/check_core_budget.py`）与 5 场景 GUI 基准（`tools/perf/oh_my_notes_bench.py`）见 [docs/PERFORMANCE.md](docs/PERFORMANCE.md)。</sub>

### 工作区架构

| Crate | 路径 | 职责 |
|---|---|---|
| `oh_my_notes` | `.` | 桌面 GPUI 应用（通过 `omn` 软链或 `--cli` 同时提供命令行模式） |
| `fdl_core` | `crates/core` | 零 GPUI 依赖的文档、Markdown/DocxXML、SQLite 数据库、画板、Mermaid 与同步核心 |
| `oh_my_notes_cli` | `crates/cli` | 独立 `omn` CLI、JS 事务脚本引擎与 MCP 服务 |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows 控制台垫片（打包为 `omn.exe`） |

## 路线图

- [x] 富文本文档与原地 Markdown 编辑（标题、高亮块、表格、分栏、代码、属性、评论、双向链接）
- [x] 12 种手绘文字批注、离线 KaTeX 公式与原生 Rust Mermaid 图表
- [x] 嵌入式与独立 Excalidraw 画板（基于 `vello_cpu`，流畅承载 10,000+ 图形）
- [x] 多彩空间、全局收藏、多窗口、浏览器式标签页与水平/垂直自由分屏
- [x] SQLite 数据库（23 种字段类型、表格视图与文件夹数据库）
- [x] 写作模式（专注、打字机、段落聚焦、阅读）、Vim 模式与系统原生拼写/语法检查
- [x] 原生液态玻璃、4 套内置主题、5 种纸张预设、实时 CSS 主题与 10 种界面语言
- [x] 从 Obsidian、Logseq、思源笔记、Typora、iA Writer 与任意 Markdown 文件夹导入
- [x] `omn` 命令行工具、原子化 JS 脚本、Agent Skill 与 Codex / Claude MCP 插件
- [x] 自托管同步（S3、WebDAV、Google Drive、OneDrive、Dropbox、Cloudflare Worker 端到端加密与 Git 镜像）
- [x] 四大桌面发行目标：macOS Apple Silicon、macOS Intel、Windows x64、Windows ARM64
- [x] 更多数据库视图（看板、日历、甘特图、表单）
- [x] 网页剪藏

## 参与贡献

欢迎在 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) 反馈问题与建议。本地构建、测试分级、静态检查门禁（`python3 scripts/lint.py`）与代码规范见 [CONTRIBUTING.md](CONTRIBUTING.md) 与 [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md)。贡献者列表见 [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)。

## 开源许可

项目源代码基于 [MIT](LICENSE) 协议开源。内置开源图标（`assets/icons/` 为 MIT，`assets/editor-icons/` 为 MIT / Lucide ISC）遵循其原有开源许可。

**Oh-My-Notes** 名称与应用图标不在 MIT 授权范围内，二次发行或 fork 时请予以替换。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
