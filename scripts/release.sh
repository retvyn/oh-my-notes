#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
while [ $# -gt 0 ]; do
  case "$1" in
    --target)
      [ $# -ge 2 ] || { echo "release.sh: --target requires a value" >&2; exit 2; }
      MACOS_TARGET=$2
      shift 2
      ;;
    --target=*)
      MACOS_TARGET=${1#*=}
      shift
      ;;
    *)
      echo "release.sh: unknown option: $1 (supported: --target <aarch64-apple-darwin|x86_64-apple-darwin>)" >&2
      exit 2
      ;;
  esac
done
: "${SIGNING_IDENTITY:?Set SIGNING_IDENTITY to your Developer ID Application identity}"
if [ "$SIGNING_IDENTITY" != - ]; then
  [ -n "${NOTARY_PROFILE:-}" ] || [ -n "${NOTARY_KEY_ID:-}" ] || { echo "Set NOTARY_PROFILE to a notarytool keychain profile, or NOTARY_KEY_ID and NOTARY_ISSUER to notarize with an App Store Connect API key" >&2; exit 1; }
fi
notarize() {
  if [ -n "${NOTARY_PROFILE:-}" ]; then xcrun notarytool submit "$1" --keychain-profile "$NOTARY_PROFILE" --wait --output-format json; return; fi
  if [ -n "${NOTARY_KEY_PATH:-}" ]; then
    xcrun notarytool submit "$1" --key "$NOTARY_KEY_PATH" --key-id "$NOTARY_KEY_ID" --issuer "${NOTARY_ISSUER:?Set NOTARY_ISSUER}" --wait --output-format json
    return
  fi
  local d rc=0; d=$(mktemp -d); chmod 700 "$d"
  (umask 077; security find-generic-password -s "${NOTARY_KEYCHAIN_ITEM:-ohmynotes-asc-api-key}" -w | base64 -d > "$d/AuthKey_$NOTARY_KEY_ID.p8")
  xcrun notarytool submit "$1" --key "$d/AuthKey_$NOTARY_KEY_ID.p8" --key-id "$NOTARY_KEY_ID" --issuer "${NOTARY_ISSUER:?Set NOTARY_ISSUER}" --wait --output-format json || rc=$?
  rm -rf "$d"; return $rc
}
export MACOSX_DEPLOYMENT_TARGET=13.0
host=$(rustc -vV | sed -n 's/^host: //p')
target=${MACOS_TARGET:-$host}
case "$target" in
  aarch64-apple-darwin) arch=arm64 ;;
  x86_64-apple-darwin) arch=x86_64 ;;
  *) echo "Unsupported macOS target: $target" >&2; exit 1 ;;
esac
export OH_MY_NOTES_COMMIT=$(git rev-parse HEAD)
binary="${CARGO_TARGET_DIR:-target}/dist/oh_my_notes"
if [ -n "${MACOS_TARGET:-}" ]; then
  cargo build --profile dist --locked --target "$target" -p oh_my_notes
  binary="${CARGO_TARGET_DIR:-target}/$target/dist/oh_my_notes"
else
  cargo build --profile dist --locked -p oh_my_notes
fi
lipo "$binary" -verify_arch "$arch"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=$(mktemp -d "$PWD/dist-release.XXXXXX")
app="$out/Oh My Notes.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/"
ln -s oh_my_notes "$app/Contents/MacOS/omn"
if [ "$target" = "$host" ] || { [ "$target" = x86_64-apple-darwin ] && arch -x86_64 /usr/bin/true 2>/dev/null; }; then
  "$app/Contents/MacOS/omn" --version | grep -q '^omn ' || { echo "Contents/MacOS/omn does not run as the command line" >&2; exit 1; }
else
  echo "Skipping Contents/MacOS/omn execution check (cross-compiled $target on $host without Rosetta 2)" >&2
fi
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$binary.dSYM/" "$out/dSYM-oh-my-notes-$version-macos-$arch.zip"
cp LICENSE "$app/Contents/Resources/"
icons="$out/AppIcon.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/branding/app-icon.png --out "$icons/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" assets/branding/app-icon.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/AppIcon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Oh My Notes</string>
<key>CFBundleDisplayName</key><string>Oh My Notes</string>
<key>CFBundleIdentifier</key><string>com.ohmynotes.app</string>
<key>CFBundleExecutable</key><string>oh_my_notes</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSDocumentsFolderUsageDescription</key><string>Oh My Notes 将默认笔记保存在文稿中的 Oh My Notes 文件夹。</string>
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
    <key>CFBundleURLName</key><string>com.ohmynotes.app.open</string>
    <key>CFBundleURLSchemes</key><array><string>ohmynotes</string><string>ohmynote</string></array>
  </dict></array>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
if [ "$SIGNING_IDENTITY" = - ]; then
  codesign --force --sign - "$app"
else
  codesign --force --options runtime --timestamp --sign "$SIGNING_IDENTITY" "$app"
fi
codesign --verify --deep --strict --verbose=2 "$app"
suffix=
if [ "$SIGNING_IDENTITY" = - ]; then
  suffix=${UNSIGNED_SUFFIX--unsigned}
  echo "Ad-hoc signed package without notarization."
else
  ditto -c -k --norsrc --noextattr --noqtn --keepParent "$app" "$out/notarization.zip"
  notarize "$out/notarization.zip" > "$out/notarization.json"
  python3 - "$out/notarization.json" <<'PYTHON'
import json, sys
result = json.load(open(sys.argv[1]))
if result.get("status") != "Accepted":
    raise SystemExit("Notarization was not accepted; see " + sys.argv[1])
print("Notarization accepted:", result["id"])
PYTHON
  xcrun stapler staple "$app"
  xcrun stapler validate "$app"
  spctl --assess --type execute --verbose=2 "$app"
fi
archive="$out/oh-my-notes-$version-macos-$arch$suffix.zip"
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$app" "$archive"
if unzip -l "$archive" | grep '/\._' >/dev/null; then echo "AppleDouble entries in $archive" >&2; exit 1; fi
(cd "$out" && shasum -a 256 "$(basename "$archive")" > "$(basename "$archive").sha256")
dmg="$out/oh-my-notes-$version-macos-$arch$suffix.dmg"
SIGNING_IDENTITY="$SIGNING_IDENTITY" scripts/make-dmg.sh "$app" "$dmg"
if [ "$SIGNING_IDENTITY" = - ]; then
  codesign --force --sign - "$dmg"
else
  codesign --force --timestamp --sign "$SIGNING_IDENTITY" "$dmg"
  notarize "$dmg" > "$out/notarization-dmg.json"
  python3 - "$out/notarization-dmg.json" <<'PYTHON'
import json, sys
result = json.load(open(sys.argv[1]))
if result.get("status") != "Accepted":
    raise SystemExit("DMG notarization was not accepted; see " + sys.argv[1])
print("DMG notarization accepted:", result["id"])
PYTHON
  xcrun stapler staple "$dmg"
  xcrun stapler validate "$dmg"
  spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
fi
codesign --verify --strict --verbose=2 "$dmg"
hdiutil verify -quiet "$dmg"
mount=$(mktemp -d)
hdiutil attach -quiet -readonly -nobrowse -noautoopen -mountpoint "$mount" "$dmg"
check=0
codesign --verify --deep --strict "$mount/Oh My Notes.app" && [ -L "$mount/Applications" ] || check=1
hdiutil detach -quiet "$mount"; rmdir "$mount"
[ $check = 0 ] || { echo "$dmg: the app inside does not verify" >&2; exit 1; }
(cd "$out" && shasum -a 256 "$(basename "$dmg")" > "$(basename "$dmg").sha256")
if [ "$SIGNING_IDENTITY" != - ] && [ "${UPLOAD_SYMBOLS:-0}" = 1 ]; then
  symbols_arch=$arch; [ "$arch" = arm64 ] && symbols_arch=aarch64
  scripts/upload-symbols.sh "$version" "macos-$symbols_arch" "$out/dSYM-oh-my-notes-$version-macos-$arch.zip"
fi
printf 'Release artifacts: %s (download), %s (in-app update)\nDebug symbols (keep, do not publish): %s\n' "$dmg" "$archive" "$out/dSYM-oh-my-notes-$version-macos-$arch.zip"
