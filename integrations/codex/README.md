# Oh My Notes in Codex

A Codex plugin: Oh My Notes itself in the thread's side panel (the ChatGPT app's Codex), editing your real notes
beside the conversation. Select a passage, table rows or cells, or shapes on a board and press **问 Codex**
(Ask Codex): it goes into the composer as a quote with where it is, so Codex can find it with `omn`.
Codex also gets the `omn` and `omn_run` tools, and changes it makes show in the panel as they land.

## Install

You need Oh My Notes with its `omn` command on your PATH (macOS: 设置 › Agent › 安装命令行工具, Settings › Agent ›
Install Command; Windows: the installer's PATH option adds `omn.exe`).

```sh
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes
```

Or add the marketplace, then install **Oh My Notes** from the ChatGPT app's Plugins page. Start a **new** thread
(a thread keeps the tools it started with) and ask "Open my Oh My Notes notes".

The first time the panel opens, `omn` downloads the matching web build of Oh My Notes (about 30 MB, signed,
kept in Oh My Notes' local data for that version). After that it works offline. Everything stays on your
computer: the panel talks only to `omn` on 127.0.0.1, and nothing reaches the conversation unless you
press 问 Codex or Codex reads it with its tools.

Update: `codex plugin marketplace upgrade oh-my-notes`. Uninstall: `codex plugin remove oh-my-notes@oh-my-notes`,
`codex plugin marketplace remove oh-my-notes`.

## Not yet

- **Windows x64:** the bundled `.mcp.json` launches `launch.sh` via `/bin/sh` (macOS). On Windows, register
  `omn.exe` directly as your MCP server command (`"command": "omn.exe", "args": ["mcp", "--app"]`, or the full path
  `%LOCALAPPDATA%\Programs\Oh My Notes\omn.exe`) so Codex gets the `omn` and `omn_run` tools natively.
- Codex in the terminal has no side panel: there you get the `omn` tools only.
- Not in OpenAI's public plugin directory, which takes only remote servers.

## Local testing

To test from a local checkout (`codex plugin marketplace add <checkout>`), add an `env` block to the server in
`plugins/oh-my-notes/.mcp.json` before installing: `OH_MY_NOTES_BIN` (a built `omn`), `OH_MY_NOTES_WEB_DIR`
(or `OH_MY_NOTES_WEB_URL`), and `OH_MY_NOTES_HOME` (a temporary test library). Because Codex copies the plugin into
`~/.codex/plugins/cache`, remove and re-add it, stop old `omn mcp --app` processes, and start a new thread after edits.
