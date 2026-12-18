---
name: oh-my-notes
description: Read, search, edit and organize the user's Oh My Notes notes library (documents, Markdown notes, boards, databases — 数据库) with the `omn` command line tool. Use it whenever a task touches the user's notes or knowledge base — "my notes", "my library", "Oh My Notes", "Oh-My-Notes", 笔记, 笔记库, 文档库, 知识库, 周报, 会议纪要, 待办, 数据库 — to find or summarize something in them, write a new note, update or reorganize existing ones, collect todos, query or fill a data table, draw a diagram on a board, or read, answer and resolve the comments the user left on a document (评论, 批注, "address my comments", "处理批注"). Edit the library through `omn`, not by writing its files directly.
---

# Oh My Notes: the user's notes library

Oh My Notes keeps notes as plain files in the folders the user opened in it:
`.xml` documents, `.md` notes, `.excalidraw` boards and `.sqlite` 数据库. The
user edits them in the app; you work on the same files with `omn`, which
keeps them valid, rewrites links when a document moves, keeps every replaced
text as a version, and refuses to overwrite a change made since you read.

## First: is `omn` there?

Run `omn version`. If it is not found, it ships inside the Oh My Notes app:

- **macOS**: ask the user to click Settings › Agent › Install Command (设置 › Agent › 安装命令行工具) in
  Oh My Notes (it links `omn` into `~/.local/bin`), or link it yourself:
  `mkdir -p ~/.local/bin && ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`
  (the app may be in `~/Applications` instead). If `~/.local/bin` is not on
  the PATH, add `export PATH="$HOME/.local/bin:$PATH"` to `~/.zshrc` (or the
  user's shell profile) and call `~/.local/bin/omn` until a new shell.
- **Windows**: the installer puts `omn.exe` on the user's PATH (open a new
  terminal); otherwise it is in the install folder beside `oh_my_notes.exe`,
  `%LOCALAPPDATA%\Programs\Oh My Notes\` by default.
- No Oh My Notes, or an app without `omn` in it: ask the user to install the
  latest Oh My Notes release from https://github.com/retvyn/oh-my-notes/releases
  (or build from source per `docs/BUILD_PLATFORMS.md`) and open it once.

Then `omn ls` lists the folders the app has open: you are set.

## Commands

```
omn ls [FOLDER] [-r] [--kind doc|md|board|table]   what is there (no folder: the top folders)
omn find WORDS… [--in FOLDER]        documents holding every word, with matching blocks and refs
omn outline DOC                      headings with refs and sizes: read this before a long document
omn read DOC#REF --section           one section (refs look like #3~k7f2); the whole: omn read DOC
omn blocks DOC --kind todo --undone  blocks by kind, text, state
omn new TITLE [--in FOLDER] --md '…' a new document from Markdown (--kind md|board|table)
omn insert DOC --end-of HEADING --md '…'   add to a section (or --after REF, --start, --end)
omn replace DOC#REF --section --md '…'     rewrite a block or a heading's section
omn set DOC#REF --text '…' | --done  change one block
omn run script.js                    a JavaScript script against `lib`: many steps, one transaction
omn folders add PATH                 put a folder in the app's sidebar (where it is); folders remove NAME
omn open DOC#REF                     show the user a document in the app, at that block
```

Paths start at a top folder's name (`Oh My Notes/工作/周报`, extension optional);
a title only one document has works too. New content is Markdown;
`[[path or title]]` links another document. Reads print the document's
**rev**: pass it back with `--expect-rev REV` when you write. Every write
takes `--dry-run`. Use `omn run` instead of many commands when the steps
do not need your judgement in between.

**数据库.** Rows have ids (`r12`); values are text as the app shows them and
are written as if pasted.

```
omn table 书单                                      tables, views, fields and rows
omn table 书单 --view 在读 --where '评分 >= 8' --sort 评分:desc --fields 书名,评分
omn table 书单 --group 状态 --stats --as md         grouped, with each column's 统计
omn table add 书单 --set 书名=三体 --set 状态=在读
omn table update 书单 --where '状态 = 想读' --set 状态=在读 --dry-run
omn table delete 书单 r12
omn table field add 书单 评分 --type rating          fields, views, tables: omn help table
```

**评论 (comments) and 批注.** The user selects words in Oh My Notes and comments
on them; you read the open comments, make the change each asks for, reply
under your own name and resolve it:

```
omn comments 周报                    open comments: id, the block ref, the words, every reply
omn comments --in 项目               every document's in a folder (none: the whole library); --status all
omn read 周报#2~xs96                 the block a comment is on (refs are in the listing)
omn comment reply 周报 cl9w7ikg5flx2 '已改：补上了延误原因' --author Claude
omn comment solve 周报 cl9w7ikg5flx2 --author Claude
omn comment 周报#2 '这个数字有出处吗？' --quote 两周 --author Claude   a comment of your own on those words
```

Always pass `--author` with your own name (Claude, Codex…), so the user can
tell your replies from theirs. Read `references/guide.md`, "Comments", before
working through someone's comments.

For everything else (the script API, conditions and date ranges, boards,
history, imports) read `references/guide.md` next to this file, or run
`omn guide`; `omn help COMMAND` shows one command.

## Working in someone's library

These are the user's own notes; they may have the app open while you work.

- Read before you write: `outline`, then only the sections you need.
- Prefer adding over rewriting. Do not delete, move, rename, restore or
  rewrite whole sections of existing documents unless the user asked for it.
- For a change across several documents, or a large one, run it with
  `--dry-run` first and show the user the diff when it is not clearly what they asked.
- Put new documents where the user said; if they did not say, where related
  documents are, and tell them where.
- After writing, tell the user what changed: the paths, and what was added or changed.
- If you got it wrong, undo it: `omn history DOC`, then `omn restore DOC 1`.
- On `stale_ref`, `stale_rev` or `conflict` the document changed since you read
  it (the user may be typing in it): read it again and redo the edit; never force it.
- Never write the library's files directly, and leave its `.ohmynote/` folder alone.
