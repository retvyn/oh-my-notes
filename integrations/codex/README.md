# Oh My Notes in Codex

A Codex plugin exposing the `omn` and `omn_run` stdio MCP tools (`omn mcp`): read, search, and edit your local
Oh My Notes documents, databases, boards, comments, and history through `fdl_core` while open Oh My Notes windows
stay live-synced. `--app` is accepted as a compatibility no-op flag for existing configs.

## Install

You need Oh My Notes with its `omn` command on your PATH (macOS: 设置 › Agent › 安装命令行工具, Settings › Agent ›
Install Command; Windows: the installer's PATH option adds `omn.exe`).

```sh
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes
```

Or add the marketplace, then install **Oh My Notes** from the ChatGPT app's Plugins page. Start a **new** thread
(a thread keeps the tools it started with) and ask to list or search your Oh My Notes library. Everything stays local
on your computer: `omn` reads and writes only your open Oh My Notes folders.

Update: `codex plugin marketplace upgrade oh-my-notes`. Uninstall: `codex plugin remove oh-my-notes@oh-my-notes`,
`codex plugin marketplace remove oh-my-notes`.

## Not yet

- **Windows x64:** the bundled `.mcp.json` launches `launch.sh` via `/bin/sh` (macOS). On Windows, register
  `omn.exe` directly as your MCP server command (`"command": "omn.exe", "args": ["mcp"]`, or the full path
  `%LOCALAPPDATA%\Programs\Oh My Notes\omn.exe`) so Codex gets the `omn` and `omn_run` tools natively.
- Not in OpenAI's public plugin directory, which takes only remote servers.

## Local testing

To test from a local checkout (`codex plugin marketplace add <checkout>`), add an `env` block to the server in
`plugins/oh-my-notes/.mcp.json` before installing: `OH_MY_NOTES_BIN` (a built `omn`) and `OH_MY_NOTES_HOME`
(a temporary test library). Because Codex copies the plugin into `~/.codex/plugins/cache`, remove and re-add it,
stop old `omn mcp` processes, and start a new thread after edits.
