#!/bin/zsh
set -e
cd "$(dirname "$0")/.."
use_temp="${OH_MY_NOTES_TEMP:-${OH_MY_NOTE_TEMP:-0}}"
build_only="${OH_MY_NOTES_BUILD_ONLY:-${OH_MY_NOTE_BUILD_ONLY:-0}}"
for arg in "$@"; do
  case "$arg" in
    --temp) use_temp=1 ;;
    --build-only) build_only=1 ;;
    *) echo "preview.sh: unknown option: $arg (supported: --temp, --build-only)" >&2; exit 2 ;;
  esac
done
if [ -d "$HOME/Documents/Oh My Notes" ]; then
  default_library="$HOME/Documents/Oh My Notes"
elif [ -d "$HOME/Documents/Oh My Note" ]; then
  default_library="$HOME/Documents/Oh My Note"
else
  default_library="$HOME/Documents/Oh My Notes"
fi
located=$(python3 -c 'import json,os,sys
for p in sys.argv[1:]:
    if os.path.isfile(p):
        v = json.load(open(p)).get("path", "")
        if v:
            print(v)
            break
' "$HOME/Library/Application Support/oh-my-notes/library.json" "$HOME/Library/Application Support/oh-my-note/library.json" 2>/dev/null || true)
installed="${located:-$default_library}"
pinned_library=""
if [ -f dist-preview/library-path ]; then
  custom_path=$(cat dist-preview/library-path 2>/dev/null || true)
  if [ -n "$custom_path" ] && [ "$custom_path" != "$installed" ] && [ "$custom_path" != "$HOME/Documents/Oh My Notes" ] && [ "$custom_path" != "$HOME/Documents/Oh My Note" ]; then
    pinned_library="$custom_path"
  fi
fi
env_home="${OH_MY_NOTES_HOME:-${OH_MY_NOTE_HOME:-}}"
launch_home=""
if [ "$build_only" != 1 ]; then
  if [ "$use_temp" = 1 ]; then
    launch_home=$(mktemp -d "${TMPDIR:-/tmp}/oh-my-notes-preview.XXXXXX")
    echo "preview.sh: isolated temporary library ($launch_home)"
  elif [ -n "$env_home" ]; then
    launch_home="$env_home"
    echo "preview.sh: isolated library for this launch ($launch_home)"
  elif [ -n "$pinned_library" ]; then
    echo "preview.sh: pinned library from dist-preview/library-path ($pinned_library)"
  else
    echo "preview.sh: the installed app's library ($installed), found as installed"
  fi
fi
app="$PWD/dist-preview/Oh My Notes Preview.app"
bin="$app/Contents/MacOS/oh_my_notes"
old="$PWD/dist-preview/Oh My Note.app"
old_preview="$PWD/dist-preview/Oh My Note Preview.app"
if [ "$build_only" != 1 ]; then
  pkill -f "^$bin" || true
  pkill -f "^$app/Contents/MacOS/oh_my_note" || true
  pkill -f "^$old/Contents/MacOS/oh_my_note" || true
  pkill -f "^$old_preview/Contents/MacOS/oh_my_note" || true
  sleep 1
fi
[ -d "$old" ] && rm -rf "$old"
[ -d "$old_preview" ] && rm -rf "$old_preview"
rm -f "$app/Contents/MacOS/oh_my_note" "$app/Contents/MacOS/oh_my_note.bin"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp assets/branding/app-icon-dev.png "$app/Contents/Resources/app-icon.png"
icon_tmp=$(mktemp -d)
iconset="$icon_tmp/app-icon.iconset"
mkdir -p "$iconset"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/branding/app-icon-dev.png --out "$iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) assets/branding/app-icon-dev.png --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/app-icon.icns"
rm -rf "$icon_tmp"
profile="${PREVIEW_PROFILE:-release}"
[ -f "target/$profile/oh_my_notes" ] || { echo "preview.sh: no target/$profile/oh_my_notes (cargo build --profile $profile --bin oh_my_notes)" >&2; exit 1; }
cp "target/$profile/oh_my_notes" "$bin.bin"
if [ -n "$pinned_library" ]; then
  printf '#!/bin/zsh\nunset OH_MY_NOTES_FOLDERS OH_MY_NOTE_FOLDERS\n_omn_home="${OH_MY_NOTES_HOME:-${OH_MY_NOTE_HOME:-}}"\nif [ -z "$_omn_home" ]; then export OH_MY_NOTES_HOME=%q; _omn_home="$OH_MY_NOTES_HOME"; fi\nexport OH_MY_NOTES_LOG_DIR="${OH_MY_NOTES_LOG_DIR:-${OH_MY_NOTE_LOG_DIR:-$_omn_home/.ohmynote/logs}}"\nexport OH_MY_NOTES_CLOUD_HOME="${OH_MY_NOTES_CLOUD_HOME:-${OH_MY_NOTE_CLOUD_HOME:-$_omn_home/.ohmynote/cloud}}"\nexec "${0:A:h}/oh_my_notes.bin" "$@"\n' "$pinned_library" > "$bin"
else
  cat > "$bin" <<'WRAPPER'
#!/bin/zsh
_omn_home="${OH_MY_NOTES_HOME:-${OH_MY_NOTE_HOME:-}}"
if [ -z "$_omn_home" ]; then
  export OH_MY_NOTES_CLOUD_HOME="${OH_MY_NOTES_CLOUD_HOME:-${OH_MY_NOTE_CLOUD_HOME:-$HOME/Library/Application Support/oh-my-notes-preview/cloud}}"
else
  export OH_MY_NOTES_LOG_DIR="${OH_MY_NOTES_LOG_DIR:-${OH_MY_NOTE_LOG_DIR:-$_omn_home/.ohmynote/logs}}"
  export OH_MY_NOTES_CLOUD_HOME="${OH_MY_NOTES_CLOUD_HOME:-${OH_MY_NOTE_CLOUD_HOME:-$_omn_home/.ohmynote/cloud}}"
fi
exec "${0:A:h}/oh_my_notes.bin" "$@"
WRAPPER
fi
chmod +x "$bin"
ln -sf oh_my_notes.bin "$app/Contents/MacOS/omn"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Oh My Notes Preview</string>
  <key>CFBundleDisplayName</key><string>Oh My Notes Preview</string>
  <key>CFBundleIdentifier</key><string>local.ohmynotes.preview</string>
  <key>CFBundleExecutable</key><string>oh_my_notes</string>
  <key>CFBundleIconFile</key><string>app-icon.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSDocumentsFolderUsageDescription</key><string>Oh My Notes 将默认笔记保存在「文稿」里的 Oh My Notes 文件夹。</string>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>Markdown</string>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSHandlerRank</key><string>Alternate</string>
    <key>LSItemContentTypes</key><array><string>net.daringfireball.markdown</string></array>
    <key>CFBundleTypeExtensions</key><array><string>md</string><string>markdown</string><string>mdown</string></array>
  </dict><dict>
    <key>CFBundleTypeName</key><string>Folder</string>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSHandlerRank</key><string>Alternate</string>
    <key>LSItemContentTypes</key><array><string>public.folder</string></array>
  </dict></array>
  <key>CFBundleURLTypes</key><array><dict>
    <key>CFBundleURLName</key><string>local.ohmynotes.preview.open</string>
    <key>CFBundleURLSchemes</key><array><string>ohmynotes</string><string>ohmynote</string></array>
  </dict></array>
</dict></plist>
PLIST

sign_id="${PREVIEW_SIGN_IDENTITY:-$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(Apple Development[^"]*\)".*/\1/p' | head -1)}"
if [ -n "$sign_id" ]; then
  codesign --force --sign "$sign_id" --identifier local.ohmynotes.preview "$bin.bin" >/dev/null 2>&1 || sign_id=
fi
codesign --force --sign "${sign_id:--}" "$app" >/dev/null 2>&1 || true
if [ "$build_only" = 1 ]; then
  echo "preview.sh: built $app (OH_MY_NOTES_BUILD_ONLY=1)"
  exit 0
fi
# The Dock and Finder cache a bundle's icon by path: tell them it changed.
touch "$app"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app" 2>/dev/null || true
if [ -n "$launch_home" ]; then
  (unset OH_MY_NOTES_FOLDERS OH_MY_NOTE_FOLDERS OH_MY_NOTE_HOME; export OH_MY_NOTES_HOME="$launch_home"; nohup "$bin" >/tmp/oh-my-notes-preview.log 2>&1 &)
elif [ -n "$pinned_library" ]; then
  (nohup "$bin" >/tmp/oh-my-notes-preview.log 2>&1 &)
else
  (unset OH_MY_NOTES_HOME OH_MY_NOTE_HOME; nohup "$bin" >/tmp/oh-my-notes-preview.log 2>&1 &)
fi
sleep 2; pgrep -fl "^$bin"
