# Oh My Notes in Claude

The same MCP server as the [Codex plugin](../codex/README.md), `omn mcp`: the `omn` and `omn_run`
tools (read, search, and edit your notes, tables, and boards through Oh My Notes' `fdl_core` engine).
`--app` is still accepted as a compatibility no-op flag for existing configurations.

## Claude Code

You need Oh My Notes with its `omn` command on your PATH (设置 › Agent › 安装命令行工具 on macOS).

```sh
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

(In a session: `/plugin marketplace add retvyn/oh-my-notes`, then `/plugin install oh-my-notes@oh-my-notes`.)

## Claude app (chat)

Add the server to Claude Desktop's config and restart Claude:

- **macOS** (`~/Library/Application Support/Claude/claude_desktop_config.json`):

```json
{ "mcpServers": { "oh-my-notes": { "command": "/Users/<you>/.local/bin/omn", "args": ["mcp"] } } }
```

- **Windows x64** (`%APPDATA%\Claude\claude_desktop_config.json`, using `omn.exe` from the Oh My Notes installer's PATH or `%LOCALAPPDATA%\Programs\Oh My Notes\omn.exe`):

```json
{ "mcpServers": { "oh-my-notes": { "command": "omn.exe", "args": ["mcp"] } } }
```

## Development

`launch.sh` finds `omn` (`OH_MY_NOTES_BIN`, PATH, `~/.local/bin`, the app). To try a build, add an `env` to the
server in `plugins/oh-my-notes/.mcp.json` before installing from a local checkout (`claude plugin marketplace add
<checkout>`): `OH_MY_NOTES_BIN`, `OH_MY_NOTES_HOME`.
