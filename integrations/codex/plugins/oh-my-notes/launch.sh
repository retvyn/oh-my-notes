#!/bin/sh
for q in "$OH_MY_NOTES_BIN" "$OH_MY_NOTE_BIN" "$(command -v omn 2>/dev/null)" "$HOME/.local/bin/omn" "/Applications/Oh My Notes.app/Contents/MacOS/omn" "$HOME/Applications/Oh My Notes.app/Contents/MacOS/omn" "/Applications/Oh My Note.app/Contents/MacOS/omn" "$HOME/Applications/Oh My Note.app/Contents/MacOS/omn"; do
  [ -n "$q" ] && [ -x "$q" ] && exec "$q" mcp --app "$@"
done
echo "omn: command not found. Install it in Oh My Notes: Settings › Agent › Install Command (设置 › Agent › 安装命令行工具), or set OH_MY_NOTES_BIN." >&2
exit 127
