#!/bin/zsh
set -e
cd "$(dirname "$0")/.."
use_temp="${OH_MY_NOTES_TEMP:-${OH_MY_NOTE_TEMP:-0}}"
if [[ "${1:-}" == "--temp" ]]; then
  use_temp=1
  shift
fi
dx="${DX:-$(command -v dx || print "$HOME/.cargo/bin/dx")}"
[[ -x $dx ]] || { print -u2 "hot.sh: dx not found; cargo install dioxus-cli@0.7.10 --locked"; exit 1; }
[[ "$("$dx" --version)" == *0.7.10* ]] || print -u2 "hot.sh: dx is $("$dx" --version), the app is built against subsecond 0.7.10"
if [[ "$use_temp" == "1" ]]; then
  unset OH_MY_NOTE_HOME
  export OH_MY_NOTES_HOME="$(mktemp -d "${TMPDIR:-/tmp}/oh-my-notes-hot.XXXXXX")"
  print -u2 "hot.sh: isolated temporary library ($OH_MY_NOTES_HOME)"
fi
hot_home="${OH_MY_NOTES_HOME:-${OH_MY_NOTE_HOME:-}}"
if [[ -n $hot_home ]]; then
  unset OH_MY_NOTES_FOLDERS OH_MY_NOTE_FOLDERS
  export OH_MY_NOTES_LOG_DIR="${OH_MY_NOTES_LOG_DIR:-${OH_MY_NOTE_LOG_DIR:-$hot_home/.ohmynote/logs}}"
  export OH_MY_NOTES_CLOUD_HOME="${OH_MY_NOTES_CLOUD_HOME:-${OH_MY_NOTE_CLOUD_HOME:-$hot_home/.ohmynote/cloud}}"
else
  export OH_MY_NOTES_CLOUD_HOME="${OH_MY_NOTES_CLOUD_HOME:-${OH_MY_NOTE_CLOUD_HOME:-$HOME/Library/Application Support/oh-my-notes-preview/cloud}}"
fi
exec "$dx" serve --hot-patch --platform macos --bin oh_my_notes --features "hotpatch${HOT_FEATURES:+ $HOT_FEATURES}" --profile hot --open true "$@"
