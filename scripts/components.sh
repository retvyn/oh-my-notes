#!/bin/zsh
set -e
cd "${0:A:h}/.."
use_temp="${OH_MY_NOTES_TEMP:-${OH_MY_NOTE_TEMP:-0}}"
build_only="${OH_MY_NOTES_BUILD_ONLY:-${OH_MY_NOTE_BUILD_ONLY:-0}}"
for arg in "$@"; do
  case "$arg" in
    --temp) use_temp=1 ;;
    --build-only) build_only=1 ;;
    *) echo "components.sh: unknown option: $arg (supported: --temp, --build-only)" >&2; exit 2 ;;
  esac
done
cargo build --release --locked ${DEVTOOLS:+--features devtools}
bin="$PWD/target/release/oh_my_notes"
if [ "$build_only" = 1 ]; then
  echo "components.sh: built $bin (OH_MY_NOTES_BUILD_ONLY=1)"
  exit 0
fi
if [ "$use_temp" = 1 ]; then
  comp_home=$(mktemp -d "${TMPDIR:-/tmp}/oh-my-notes-components.XXXXXX")
else
  comp_home="${OH_MY_NOTES_HOME:-${OH_MY_NOTE_HOME:-${TMPDIR:-/tmp}/oh-my-notes-components}}"
  mkdir -p "$comp_home"
fi
unset OH_MY_NOTES_FOLDERS OH_MY_NOTE_FOLDERS OH_MY_NOTE_HOME
export OH_MY_NOTES_HOME="$comp_home"
export OH_MY_NOTES_LOG_DIR="${OH_MY_NOTES_LOG_DIR:-${OH_MY_NOTE_LOG_DIR:-$comp_home/.ohmynote/logs}}"
export OH_MY_NOTES_NO_TELEMETRY=1
pkill -f "^$bin --components" || true
(nohup "$bin" --components >/tmp/oh-my-notes-components.log 2>&1 &)
echo "组件库面板已打开：$bin --components (OH_MY_NOTES_HOME=$OH_MY_NOTES_HOME)"
