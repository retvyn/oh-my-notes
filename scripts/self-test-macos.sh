#!/bin/bash
set -euo pipefail
zip=${1:?usage: self-test-macos.sh <package.zip> [output dir]}
out=${2:-$(mktemp -d "${TMPDIR:-/tmp}/oh-my-notes-self-test.XXXXXX")}
mkdir -p "$out"
out=$(cd "$out" && pwd)
place=$(mktemp -d "${TMPDIR:-/tmp}/oh-my-notes 自检 安装.XXXXXX")
trap 'rm -rf "$place"' EXIT
unzip -q "$zip" -d "$place"
app="$place/Oh My Notes.app"
codesign --verify --deep --strict "$app"
if codesign -dv "$app" 2>&1 | grep -q '^TeamIdentifier=[A-Z0-9]'; then
  spctl --assess --type execute "$app"
fi
[ -L "$app/Contents/MacOS/omn" ] && OH_MY_NOTES_NO_TELEMETRY=1 "$app/Contents/MacOS/omn" version | grep -q '^omn [0-9]' || { echo "Contents/MacOS/omn does not run as the command line" >&2; exit 1; }
status=0
"$app/Contents/MacOS/oh_my_notes" --self-test "$out/run" "$out/report.json" || status=$?
echo "self-test output: $out"
exit "$status"
