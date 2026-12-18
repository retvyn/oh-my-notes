#!/bin/zsh
set -euo pipefail
skel=$1 out=$2 tag=$3 bin=${4:-}
rm -rf "$out"
ditto "$skel" "$out"
[[ -n $bin ]] && cp "$bin" "$out/Contents/MacOS/oh_my_notes"
plist="$out/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set CFBundleIdentifier com.ohmynotes.app.perf-$tag" -c "Set CFBundleName Oh My Notes perf $tag" "$plist"
/usr/libexec/PlistBuddy -c "Set CFBundleDisplayName Oh My Notes perf $tag" "$plist" 2>/dev/null || true
codesign --force --deep --sign - "$out" 2>/dev/null
xattr -cr "$out"
shasum -a 256 "$out/Contents/MacOS/oh_my_notes"
