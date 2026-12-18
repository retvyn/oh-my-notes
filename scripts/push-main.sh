#!/bin/sh
set -u
remote="${OH_MY_NOTES_PUSH_REMOTE:-${OH_MY_NOTE_PUSH_REMOTE:-origin}}"; lock="${OH_MY_NOTES_PUSH_LOCK:-${OH_MY_NOTE_PUSH_LOCK:-/tmp/oh-my-notes-push.lock}}"
self="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
cd "$(git rev-parse --show-toplevel)" || exit 2
say() { printf 'push-main: %s\n' "$*" >&2; }
[ -z "$(git status --porcelain --untracked-files=no)" ] || { say "有未提交的改动，先提交（或放进临时提交）再推。"; exit 2; }
[ -d "$(git rev-parse --git-path rebase-merge)" ] || [ -d "$(git rev-parse --git-path rebase-apply)" ] && { say "这个 worktree 里有没做完的 rebase，先处理掉。"; exit 2; }
sync() {
  git fetch -q "$remote" main || { say "fetch 失败"; return 2; }
  git merge-base --is-ancestor "$remote/main" HEAD && return 0
  if [ -n "$(git rev-list --merges -n 1 "$remote/main..HEAD")" ]; then
    if ! git merge -q --no-edit "$remote/main" >/dev/null 2>&1; then
      files="$(git diff --name-only --diff-filter=U | tr '\n' ' ')"; git merge --abort
      say "合并 $(git rev-parse --short "$remote/main") 有冲突：$files— 已还原，手动解决后再跑。"; return 2
    fi
    say "已合并 $(git rev-parse --short "$remote/main")"; return 0
  fi
  if ! git rebase -q "$remote/main" >/dev/null 2>&1; then
    files="$(git diff --name-only --diff-filter=U | tr '\n' ' ')"; git rebase --abort
    say "rebase 到 $(git rev-parse --short "$remote/main") 有冲突：$files— 已还原，手动解决后再跑。"; return 2
  fi
  say "已 rebase 到 $(git rev-parse --short "$remote/main")"
}
hook="$(git rev-parse --git-path hooks/pre-push)"
if [ -z "${OH_MY_NOTES_PUSH_LOCKED:-${OH_MY_NOTE_PUSH_LOCKED:-}}" ]; then
  sync || exit $?
  [ "$(git rev-list --count "$remote/main..HEAD")" -gt 0 ] || { say "没有要推的提交。"; exit 0; }
  if [ -x "$hook" ]; then
    say "先检查 $(git rev-parse --short HEAD)（不占推送队列）…"
    printf 'HEAD %s refs/heads/main %s\n' "$(git rev-parse HEAD)" "$(git rev-parse "$remote/main")" |
      OH_MY_NOTES_PUSH_LOCKED=1 OH_MY_NOTES_PRECHECK=1 "$hook" "$remote" "$(git remote get-url "$remote")" || { say "检查没过，没推。"; exit 1; }
  fi
  say "排队等推送锁…"
  OH_MY_NOTES_PUSH_LOCKED=1 exec lockf -k "$lock" "$self" "$@"
fi
n=0
while :; do
  n=$((n + 1))
  sync || exit $?
  [ "$(git rev-list --count "$remote/main..HEAD")" -gt 0 ] || { say "没有要推的提交。"; exit 0; }
  seen="$(git rev-parse "$remote/main")"
  if git push -q "$remote" HEAD:main; then say "已推 main：$(git rev-parse HEAD)（第 $n 次）"; exit 0; fi
  git fetch -q "$remote" main
  if [ "$(git rev-parse "$remote/main")" = "$seen" ]; then say "推送失败，main 没动：是检查没过或别的原因，见上面的输出。"; exit 1; fi
  [ $n -lt 20 ] || { say "试了 $n 次 main 都在动，停下。"; exit 2; }
  say "main 前进了（锁外的推送），再 rebase 再推…"
done
