use crate::fail::{R, fail};

pub const HELP: &str = "omn — read, search, edit and script an Oh My Notes library

  omn ls [FOLDER] [-r] [--kind doc|md|board|table|folder] [--sort path|place|modified|created|title]
  omn find WORDS… [--in FOLDER] [--limit N]
  omn outline DOC                      headings with refs and sizes
  omn read DOC[#REF] [--section] [--as md|text|xml|json] [--max-chars N]
  omn blocks DOC[#REF] [--kind K] [--grep TEXT] [--done|--undone]
  omn links DOC                        mentions out of and into DOC
  omn path DOC|FOLDER [--relative]     where it is on disk (Oh My Notes' 复制路径)
  omn check                            broken links, unreadable files, unused assets

  omn new TITLE [--in FOLDER | --child-of DOC] [--md TEXT|-] [--kind doc|md|board|table] [--open]
  omn new [TITLE] --template NAME [--in FOLDER]   从模板新建 ({{date}} {{title}}… filled)
  omn templates [--in FOLDER]          the templates; `omn template save ITEM` makes one
  omn mkdir NAME [--in FOLDER]
  omn insert DOC [--after|--before|--into|--end-of REF | --start | --end] --md TEXT|-
  omn replace DOC#REF [--section] --md TEXT|-
  omn delete DOC#REF [--section]
  omn move DOC#REF --after|--before|--into REF [--section]
  omn set DOC#REF [--text TEXT] [--done|--undone] [--kind K] [--seq-auto|--no-seq-auto] [--align A] [--bg C] [--color C] [--highlight C] [--wrap|--nowrap COLS]
  omn replace-text DOC FIND WITH [--regex]   查找和替换 › 全部替换
  omn tidy-spacing DOC                 整理本文空格
  omn comments [DOC] [--in FOLDER] [--status open|solved|all]   评论: a page's, or every page's
  omn comment DOC#REF TEXT [--quote PHRASE] | omn comment DOC --page TEXT   a new one
  omn comment reply|edit|react|solve|reopen|delete DOC ID …   answer, react, settle or remove one
  omn rename ITEM TITLE | omn rm ITEM…   ITEM: a document, or a folder (FOLDER/)
  omn mv ITEM… FOLDER | omn mv ITEM --before|--after ITEM | --start | --end [--in FOLDER]
  omn duplicate ITEM [TITLE]           a copy beside it (\"TITLE 副本\")
  omn pin|unpin ITEM…                  the sidebar's 置顶 list
  omn lock|unlock ITEM…                read-only lock on a document or folder
  omn info ITEM                        文档信息: where, times, 字数, size
  omn props DOC [--icon E] [--cover FILE] [--width W] [--reading on|off] [--refs on|off] …
  omn convert DOC --to md|doc [--force]   转换为 Markdown / Oh My Notes 文档
  omn export DOC --to FILE.md|FILE.svg [--all] [--force]   下载为

  omn table DOC[#REF] [--view V] [--where 'F OP V']…   a 数据库's rows, filtered
  omn table add|update|delete|import …  rows;  table field|view|new|rename|remove … its shape
  omn board DOC[#REF]                  a 画板's elements; board add|rm|set|align|group|… 
  omn history DOC [VERSION]            saved versions, or what changed since one
  omn history save|label|copy DOC …    版本历史's buttons
  omn restore DOC VERSION              put a document back as it was
  omn restore PATH --at TIME [--exact] a synced file or folder as it was then (removed files too)
  omn log [PATH] [--by WHO] [--since T] a synced folder's changes: who (which agent), which device, what
  omn show CHANGE [PATH]               one change, block by block
  omn diff [PATH] [FROM [TO]]          what differs, block by block, from a change or time to another or to now
  omn blame DOC                        who last changed each block, from which device, when
  omn revert CHANGE | --batch ID       undo a change, or an agent's whole round, as a new change
  omn trash [purge NAME…|empty] | omn untrash NAME…   the trash
  omn import PATH… [--in FOLDER]       files, a folder of notes, 思源笔记
  omn clip URL [--mode article|full|bookmark] [--in FOLDER] [--title T] [--tag TAG]… [--no-images] [--kind doc|md] [--html FILE|-] [--open]
                                         clip a web page into a note with source properties
  omn settings [--trash-days N] [--history-retention-days N]   a top-level folder's settings
  omn assets [clean [NAME…]]           pictures and files no document uses

  omn folders [add PATH | remove NAME | rename NAME NEW | order NAME…]   the sidebar's top-level folders
  omn open DOC[#REF] | --folder F | --trash   show it in Oh My Notes, at that block
  omn sync deploy|connect LINK|recover ADDR|server [ADDR]|pair|rotate-key|upgrade-server
  omn sync logout|status|check|devices|on F|off F|now [F]|mirror [URL]|storage [status|settings|now|test|export|import]|list-remote|clone LIB DEST|history DOC|restore DOC V|export DEST
                                         self-hosted cloud sync (`omn help sync`)

  omn run [FILE|-] [-e CODE]           a JavaScript script, as one transaction
  omn call OP [JSON]                   any operation by name (what run's lib calls)
  omn batch [JSON|-]                   several operations as one commit
  omn mcp                              serve these as MCP tools on stdio
  omn guide                            the full guide for agents
  omn guide import [--in FOLDER] [--lang zh|en]   the 开始指南 as a new folder
  omn help COMMAND                     one command in detail

Writes take --dry-run (show the diff, write nothing) and --expect-rev REV.
Paths start with a top-level folder: the first part is one of the folders Oh My Notes
has open on this computer (`omn ls` lists them), e.g. Oh My Notes/工作/周报.
DOC is such a path (extension optional), a path or title only one document
has, or an id. REF is what outline/blocks print (#3~k7f2: position and
fingerprint), a position (#2.1) or a heading's text; commands taking DOC#REF
also accept REF as the next positional argument (e.g. `omn delete DOC REF`).
New things go to the --in folder, else the first folder. Global: --library DIR (that folder on its
own, paths starting in it), --json (or --format json): output and errors as
JSON. Exit codes: 0 done; 2 usage, bad_args; 3 not_found, ambiguous, stale_ref;
4 stale_rev, conflict; 1 the rest (io, confirm, exists, bad_kind…).

omn ships inside Oh My Notes (https://github.com/retvyn/oh-my-notes). On macOS, Settings › 连接
Agent › 安装命令行工具 links it into ~/.local/bin (or link
/Applications/Oh My Notes.app/Contents/MacOS/omn there yourself); the Windows installer
puts it on the PATH. The agent skill: npx skills add retvyn/oh-my-notes.";

const COMMANDS: &[(&[&str], &str)] = &[
    (&["ls"], "omn ls [FOLDER] [-r] [--kind doc|md|board|table|folder] [--sort path|place|modified|created|title]

Lists a folder; with none, the top-level folders: those Oh My Notes has open, where each
is on disk and whether it opens (two of one name: use its key, which --json
shows, as the first part of a path). -r goes into subfolders. Each line:
path, [kind], last modified. --sort place: the sidebar's order (as dragged);
modified and created: newest first; the default is by path.

  omn ls 工作 -r --kind doc"),
    (&["find", "search"], "omn find WORDS… [--in FOLDER] [--limit N]

Documents holding every word (any case) in their title or text, best first,
each with up to 5 matching blocks and their refs. Default limit 20.

  omn find 季度 预算 --in 工作"),
    (&["outline"], "omn outline DOC

The document's rev, size and headings, each with its ref, level, seq_auto
(whether it numbers itself) and section size; a document without headings
lists its top-level blocks instead. Read this before reading or editing a
long document.

  omn outline 周报"),
    (&["read", "cat"], "omn read DOC[#REF] [--section|--no-heading] [--as md|text|xml|json] [--max-chars N]

The document (or the block REF; --section: the heading and its section;
--no-heading: the section without its heading) as
Markdown, plain text, DocxXML or JSON blocks. Prints at most 40000
characters unless --max-chars says otherwise (0: everything).

  omn read 周报#'本周进展' --section"),
    (&["blocks"], "omn blocks DOC[#REF] [--kind K] [--grep TEXT] [--done|--undone]

Blocks with ref, kind and text, filtered: --kind text|h1…h9|heading|bullet|
ordered|todo|code|quote|callout|table|image|board|datatable…, --grep (any
case), --done / --undone for todos. With #REF, only that block and its children.
A heading also carries level and seq_auto (whether it numbers itself).

  omn blocks 发布计划 --kind todo --undone"),
    (&["links"], "omn links DOC

@mentions of other documents in DOC (broken ones marked) and the documents
that mention DOC."),
    (&["path"], "omn path DOC|FOLDER [--relative]

Where a document or folder is on disk: the file itself (.xml, .md, a 画板's
.excalidraw, a 数据库's .sqlite; a folder with a 正文: that document's file), or the
folder. --relative: its path from its top-level folder. What Oh My Notes'
复制路径 and 复制相对路径 copy, and every command takes either back as DOC.

  omn path 周报
  omn read '/Users/me/Documents/Oh My Notes/工作/周报.xml'"),
    (&["check"], "omn check

The whole library: files that do not parse, mentions of documents that are
gone, empty documents, pictures and files no document uses."),
    (&["new"], "omn new TITLE [--in FOLDER | --child-of DOC] [--md TEXT|-] [--kind doc|md|board|table] [--fields A,B,… | --csv TEXT|-] [--open]

--open shows it in Oh My Notes once written, as 新建 there does (`omn open`).
--child-of: 新建子文档, a page under DOC (an Oh My Notes document), which becomes a
folder holding it, with DOC as the folder's 正文.

A new document (DocxXML; --kind md or --markdown for a .md file), its body
from Markdown; an empty board; or a 数据库 with the columns --fields names,
or from CSV text whose first row names them (types guessed from the values).

  omn new 会议纪要 --in 会议 --md '# 议题\\n- [ ] 预算'
  omn new 书单 --kind table --fields 书名,作者,状态
  omn new 架构图 --kind board

omn new [TITLE] --template NAME [--in FOLDER]: 从模板新建, a copy of template
NAME (`omn templates`) with {{date}} {{time}} {{weekday}} {{title}}
({{date:YYYY/MM/DD}}, {{time:HH:mm}}; 日期 时间 星期 标题 too) filled in; a
folder template comes with everything in it. TITLE renames the copy.

  omn new --template 周报 --in 工作"),
    (&["templates"], "omn templates [--in FOLDER]

The templates of FOLDER's top-level folder (else of each): what is in its
模板 / Templates folder at the top, documents, Markdown, boards, 数据库 or whole
folders. `omn new --template NAME` makes a page from one."),
    (&["template"], "omn template save ITEM

存为模板: a copy of ITEM (a document or a folder) in its top-level folder's
模板 folder (made if missing; Templates in English), for 新建 › 从模板新建."),
    (&["mkdir"], "omn mkdir NAME [--in FOLDER]"),
    (&["insert", "add"], "omn insert DOC [--after|--before|--into|--end-of REF | --start | --end] --md TEXT|-

New blocks from Markdown; at the end by default. DOC#REF alone means
--after REF. --into puts them inside REF (a list item, quote, callout,
column) after its last child; --end-of at the end of heading REF's section.
A document that is one empty line is replaced. [[path or title]] mentions
another document: in its own top-level folder first, then in the others (several
there: ambiguous; write [[id]]).

  omn insert 周报 --after '#3~k7f2' --md '- [ ] 补测试'
  omn insert 方案 --end-of 风险 --md '- 许可证需要审核，见 [[法务/清单]]'"),
    (&["replace"], "omn replace DOC#REF [--section] --md TEXT|-

The block (--section: the heading and its section) replaced by the Markdown."),
    (&["delete"], "omn delete DOC#REF [--section]"),
    (&["move"], "omn move DOC#REF --after|--before|--into|--end-of REF | --start | --end [--section]

  omn move 方案#'风险' --section --after '#2~m4qa'"),
    (&["set"], "omn set DOC#REF [--text TEXT] [--done|--undone] [--kind text|h1…h9|bullet|ordered|todo|quote|code]
      [--seq-auto|--no-seq-auto] [--align left|center|right] [--bg COLOR] [--color COLOR] [--highlight COLOR]
      [--wrap COLS] [--nowrap COLS]

Changes one block in place: its text (inline Markdown), a todo's state, its
kind, or that a heading numbers itself (--seq-auto, as typing \"1. \" on it
does in the app; --no-seq-auto turns it off; only headings take it); and as
the block menu's 对齐 and 颜色 do, its alignment, its fill (--bg: light-gray …
light-purple, medium-gray, gray, red, orange, yellow, green, blue, purple),
its text's color (--color: gray red orange yellow green blue purple) and
highlight (--highlight, the --bg colors). none clears one. A Markdown page
keeps no numbering, colors or alignment (bad_kind). On a table, --nowrap turns
自动换行 off for columns COLS (numbers from 1: 2,3; or all): their text keeps to
one line, cut with an ellipsis; --wrap turns it back on. Markdown pages keep it.

  omn set 发布计划#'#7~p2ka' --done
  omn set 周报#'本周进展' --seq-auto
  omn set 周报#风险 --bg light-red --color red
  omn set 周报#b12 --nowrap 2,3"),
    (&["replace-text", "substitute"], "omn replace-text DOC FIND WITH [--regex]

查找和替换 › 全部替换: every hit of FIND in the title and text (any case, as the
find box), replaced, as one change; inline objects are left alone. --regex:
FIND is a regular expression and WITH may use $1, ${name}.

  omn replace-text 周报 v1.2 v1.3
  omn replace-text 周报 '(\\d+)月' '$1 月' --regex"),
    (&["comments"], "omn comments [DOC] [--in FOLDER] [--status open|solved|all] [--all] [--solved]

评论: a page's threads, or (no DOC) those of every page in FOLDER and its
folders, the whole library without one; the open ones unless --status says
otherwise. Each has its id, status, what it is on (anchor: text, block, page,
or deleted when its words are gone — 原文已删除), the words (quote), the blocks
(refs) and every reply. --json for all of it.

  omn comments 周报
  omn comments --in 项目 --status all --json"),
    (&["comment"], "omn comment DOC#REF TEXT [--quote PHRASE [--occurrence N]] [--author NAME]
omn comment DOC --page TEXT
omn comment reply DOC ID TEXT | edit DOC ID --reply RID TEXT
omn comment react DOC ID EMOJI [--reply RID]
omn comment solve|reopen DOC ID | delete DOC ID [--reply RID]

A new 评论 on a block: on PHRASE in its words (the Nth time it is there), on
all of them, or on the block itself when it has none (an image, a code block, a
画板); --page: on the whole page (全文评论). TEXT may use Markdown inline
(links, **bold**). The author is --author, else $OH_MY_NOTES_AUTHOR, else your
account's name: an agent writes its own name. `reply` answers a thread,
`edit` changes a reply, `react` gives an emoji on a reply (the first without
--reply; again takes it back), `solve` and `reopen` settle it or open it again,
`delete` removes a reply (the first: the whole thread) or the thread.

  omn comment 周报#风险 '这里需要数据支持' --quote 进度落后
  omn comment reply 周报 c3k9x2m1q8z0a '已补充' --author Claude
  omn comment react 周报 c3k9x2m1q8z0a 👍
  omn comment solve 周报 c3k9x2m1q8z0a"),
    (&["tidy-spacing", "spacing"], "omn tidy-spacing DOC

整理本文空格: a space between Chinese and Latin letters or digits, everywhere
in the document (title, tables, folded text; not code), as the app's menu does."),
    (&["rename"], "omn rename ITEM TITLE

A document or a folder (FOLDER/: a trailing slash says it is the folder). The
file follows the title. Mentions in other documents keep working. A top-level
folder is renamed with `omn folders rename`."),
    (&["mv"], "omn mv ITEM… FOLDER
omn mv ITEM --before ITEM | --after ITEM | --start | --end [--in FOLDER]

Into FOLDER (a full path; a top-level folder's name alone: its top), as a
drag in the sidebar: documents and folders (FOLDER/), several at once in one
commit. Into another top-level folder the files go over and mentions of them
keep working. With a place, ITEM goes among its siblings in the sidebar's
order (`ls --sort place`): before or after one, first, last; --in moves it
there first.

  omn mv 工作/周报 工作/旧 工作/草稿/ 归档
  omn mv 工作/周报 --before 工作/月报"),
    (&["rm"], "omn rm ITEM…

To the trash (a folder with what it holds), kept there as long as `omn
settings` says (30 days unless changed); `omn untrash` brings it back."),
    (&["table"], "omn table DOC[#REF] [--table T] [--view V] [--where 'FIELD OP VALUE']… [--any]
      [--sort FIELD[:desc]]… [--group FIELD]… [--fields A,B] [--limit N] [--offset N]
      [--stats [sum,average…]] [--as json|csv|md]
omn table add DOC[#REF] --set Field=Value … | --rows JSON|-
omn table update DOC[#REF] ROW --set Field=Value … | --rows JSON|-
omn table update DOC --where COND… --set Field=Value …
omn table delete DOC[#REF] ROW… | --where COND…
omn table duplicate DOC[#REF] ROW… | --where COND…     each copy right below its row
omn table move DOC[#REF] ROW… --before ROW | --after ROW | --to N|start|end
omn table import DOC (--csv FILE|- | --rows JSON|-) [--create-fields]
omn table field add DOC NAME --type T [--options A,B] [--formula EXPR] [--link TABLE [--two-way] [--single]]
      [--lookup LINKFIELD.FIELD [--rollup R]] [--format F] [--after FIELD]
omn table field change DOC NAME [--name NEW] [--type T] [--options A,B] [--add-option X] [--remove-option X]
      [--rename-option OLD=NEW] [--formula EXPR] [--link TABLE] [--lookup L.F] [--format F]
omn table field rename DOC NAME NEW  |  omn table field delete DOC NAME…
omn table field duplicate DOC NAME   复制字段: \"NAME 副本\" after it, its cells copied
omn table view DOC                   the views and their settings
omn table view add DOC NAME [--kind grid|kanban|calendar|gantt|form]
omn table view set DOC NAME [--where COND]… [--any] [--sort F[:desc]]… [--group F]… [--hide A,B]
      [--show A,B] [--nowrap A,B] [--wrap A,B] [--order A,B…] [--stack F] [--date F] [--end F] [--scale day|week|month] [--required A,B] [--desc TEXT] [--stats F=sum,…] [--clear filter|sort|group|stats|hidden|scale|required|desc]
omn table view rename DOC NAME NEW  |  omn table view delete DOC NAME
omn table new DOC NAME [--fields A,B | --csv FILE|-]   another table in the file
omn table rename DOC NAME NEW  |  omn table remove DOC NAME [--force]

A 数据库 file, or the 数据库 block REF in a document; --table picks one of
its tables (the first by default). Rows have ids that last (r12).

Reading: every row in the table's order, or with --view a view's 筛选, 排序,
分组 and hidden fields; --where / --sort / --group add to the view (their
sorts and groups come first). OP: = != ~ (contains) !~ > >= < <= empty
notempty before after, or 等于 不等于 包含 不包含 为空 不为空 早于 晚于; only those
the field's type takes (the error lists them). Conditions hold together;
--any: any of the given ones. A date compares with a day (2026-11-26) or one
relative to today: today, yesterday, tomorrow, this_week, last_week,
next_week, this_month, last_month, next_month, past_7, next_7, past_30,
next_30, or any number: past_14 (今天, 本周, 过去 7 天内 …). Grouped output comes in sections (JSON:
groups with field, value, count, rows). --stats gives each column's 统计
(numbers sum/average/min/max, dates earliest/latest, checkboxes
checked/unchecked, the rest filled/unique, or the view's own), or the ones
named. --as csv|md prints the shown rows and fields as CSV or a Markdown
table. The output lists the file's tables and views, and each field's type,
options, formula, link or lookup.

Writing: values are text as the app shows them, written as if pasted:
numbers, dates, checkboxes (true/false), select options (new ones are
added), several joined with commas; a link (关联) takes the other table's
rows by their first field's text, or by id (r12). Computed fields
(formula, lookup, auto_number, created/modified time) cannot be written.
--rows takes [{\"Field\": value}]; for update each needs \"_id\". import
adds rows by column name: a column no field has is an error unless
--create-fields (its type guessed from the values).

Fields: types by key or the app's name (single_select or 单选, link or 关联…):
text single_select multi_select person date attachment number checkbox url
formula lookup auto_number phone email location barcode progress currency
rating link created_time modified_time. A formula is checked before it is
saved (bad_formula, with where). A type change converts the cells and says
how many could not be. --format: plain, thousands, percent, a digit
(decimals), currency=$, stars=N, prefix=X, time, a date format (dash, cn…).
The first field cannot be deleted; the last view and the last table cannot
be removed; a table other tables link to needs --force (those links turn to
text). A view's --nowrap fields keep their text to one line, cut with an
ellipsis, in any row height (自动换行 off; --wrap turns it back on). The subcommand words come first: a document called view, new, field…
is named by its file name (view.sqlite) or path.

  omn table 书单 --view 在读 --where '评分 >= 9' --sort 评分:desc
  omn table 书单 --where '读完 = this_month' --stats --as md
  omn table update 书单 --where '状态 = 想读' --set 状态=在读
  omn table field add 书单 作家 --type link --link 作者 --two-way
  omn table view set 书单 看板 --group 状态 --hide 备注
  omn table view set 书单 表格 --nowrap 简介"),
    (&["board"], "omn board DOC[#REF] [--full]
omn board add DOC[#REF] --elements JSON|- [--replace]
omn board rm DOC[#REF] ID…
omn board set DOC ID… [--x N] [--y N] [--stroke #hex] [--fill #hex|none] [--opacity 0-100] [--link URL|none]
omn board duplicate|front|back|forward|backward|group|ungroup|lock|unlock DOC ID…
omn board align DOC left|right|top|bottom|center|middle ID…
omn board distribute DOC x|y ID…  |  omn board flip DOC x|y ID…

A 画板 file, or the board block REF in a document. `board` lists elements
(id, type, position, size, text or label, arrow ends) and their bounds;
--full adds the scene as Excalidraw JSON. `board add` takes Excalidraw
element skeletons, as convertToExcalidrawElements does: type (rectangle,
ellipse, diamond, text, arrow, line, frame), x, y, optional width, height,
label: {text}, text (for text), strokeColor, backgroundColor, id (to point
arrows at), start/end: {id} for arrows. An arrow with both start and end ids
and no x/y is drawn edge-to-edge and bound to both shapes (ids may name
elements already on the board). New elements go on top; --replace
clears the board first. The rest are the selection's menu: set moves
elements (their labels with them) and colors them; duplicate (the copy
offset, as ⌘D), the layer order, 组合 (an element in a group brings its
group, as a click does), 对齐 (2 or more), 分布 (3 or more), 翻转, 锁定.

  omn board add 架构图 --elements '[{\"type\":\"rectangle\",\"id\":\"a\",\"x\":0,\"y\":0,\"label\":{\"text\":\"App\"}},{\"type\":\"rectangle\",\"id\":\"b\",\"x\":300,\"y\":0,\"label\":{\"text\":\"CLI\"}},{\"type\":\"arrow\",\"x\":100,\"y\":35,\"start\":{\"id\":\"a\"},\"end\":{\"id\":\"b\"}}]'"),
    (&["history"], "omn history DOC [VERSION]
omn history save DOC [--label NAME]
omn history label DOC VERSION [NAME]
omn history copy DOC VERSION [TITLE]

The versions kept of DOC, newest first (each save keeps the text it
replaced; all versions since creation are kept by default unless a retention
duration is configured in `omn settings`). Manual deletion of version history
is disallowed to protect rollback safety. With VERSION (its name, or 1 for
the newest, 2 …): what changed from it to now. The rest are 版本历史's
buttons: save (保存当前版本, named or not), label (重命名; no NAME clears
it), copy (另存为副本: a new document from that version, \"<title>（<name or time>）\" by default)."),
    (&["restore"], "omn restore DOC VERSION
omn restore PATH --at TIME [--exact] [--all] [--dry-run]

DOC put back as it was at VERSION. What it has now is kept as a version
first, so a restore can itself be undone.
--at: a file or folder of a synced folder (FOLDER/path, or a path on disk;
FOLDER alone for all of it) as the cloud's history had it at TIME (see
`omn help log`), files removed since put back too; files made since stay
unless --exact. The restoring goes up as a new change, so it can be undone
the same way. Oh My Notes' own files (.ohmynote/) stay as they are unless --all.

  omn restore Notes/周报 --at yesterday
  omn restore Notes --at \"2026-12-08 15:00\" --dry-run"),
    (&["log"], "omn log [PATH] [--in FOLDER] [--by WHO] [--since TIME] [--limit N] [--all] [--json]

A synced folder's changes, newest first, from the cloud's history: each with
its id, time, who made it (the agent, from the CLI or MCP; your own edits
just name the device) and from which device, and the files it touched. PATH
(FOLDER/path, a path on disk, or FOLDER) keeps the changes that touched it,
a file removed since included; without it, --in FOLDER or the only synced
folder. --by keeps those whose writer or device has WHO in it. Oh My Notes' own
files (.ohmynote/) are left out unless --all.
TIME: 2h, 3d, 1w (ago), yesterday, 15:00 (today), 2026-12-08 15:00.
A CHANGE (show, diff, restore --at): an id or its start, @0 the newest, @1
the one before …, or a TIME (the last change by then).

  omn log Notes/周报 --by claude
  omn show @0"),
    (&["show"], "omn show CHANGE [PATH] [--in FOLDER] [--all] [--json]

What one change (see `omn help log`) did: for each file, a page's blocks
added (+), removed (-) and changed (~, before → after); other text by line;
anything else by size. PATH keeps one file or folder."),
    (&["blame"], "omn blame DOC [--limit N] [--json]

Each block of a synced page (DocxXML or Markdown) with the change it last
changed in: its id, when, who (the agent, or the device for your own edits).
Blocks changed on disk and not synced yet say so. It looks back over the
newest N versions (60); a block the same in all of them names the oldest.

  omn blame Notes/周报"),
    (&["revert"], "omn revert CHANGE [PATH] [--take PATH]… [--dry-run] [--json]
omn revert --batch ID [PATH] [--take PATH]… [--dry-run]

Undo a change (see `omn help log`), or with --batch every change one
round of an agent made (a CLI, MCP or script process is one round, or what
OH_MY_NOTES_BATCH named; `omn log --json` shows each change's batches), as a new
change, which can itself be undone. PATH keeps one file or folder. A file
changed since is merged block by block where it is a DocxXML page (the
round's blocks undone, later edits kept); where that can't be done it is
left as it is and listed, unless --take names it (then the later changes to
it are undone too; they stay in the history).

  omn revert --batch 3f9a1c2b7d0e --dry-run
  omn revert @0"),
    (&["diff"], "omn diff [PATH] [FROM [TO]] [--in FOLDER] [--all] [--json]

What differs in a synced folder or one of its files, from FROM (a change or
time, see `omn help log`; the last change without it) to TO (another; the
files as they are now without it), as `omn show` shows it.

  omn diff Notes/周报 yesterday
  omn diff Notes @3 @0"),
    (&["trash"], "omn trash [--in FOLDER]
omn trash purge NAME… --force  |  omn trash empty --force

What is in the trash (kept 30 days unless `omn settings` says otherwise),
with ids for `omn untrash`. Each top-level folder has its own; untrash puts
a document back where it was. purge (彻底删除) and empty (清空回收站) delete
for good: they need --force (else error confirm), or --dry-run to see what
would go."),
    (&["untrash"], "omn untrash NAME…

Brings the documents and folders called NAME (or with that id) back from the trash, to where they were."),
    (&["import"], "omn import PATH… [--in FOLDER]

Copies into the library, the originals left alone: a file — Markdown (.md,
.txt; pictures beside it are copied in), DocxXML (.xml), CSV/TSV (as a
数据库), .excalidraw (as a 画板); a folder of notes (Obsidian, Typora, any
Markdown) as a folder, its sub-folders, front matter and file times kept,
![[embeds]] found as Obsidian finds them, hidden folders and node_modules
skipped; or 思源笔记 (a workspace, its data folder, a notebook, a .sy.zip),
several notebooks inside one folder, each database a 数据表 (related ones in
one file), with a report of what changed form (siyuan in the JSON: degraded,
block_refs, broken_refs, tables, table_losses, databases …)."),
    (&["settings"], "omn settings [--in FOLDER] [--trash-days N] [--history-retention-days N] [--set KEY=VALUE]…

设置 › 文档库 for each top-level folder (or the one --in names): how many days
the trash keeps things (1–30), how long document version history is retained
(0 = forever by default, or number of days such as 7, 30, 90, 180, 365).
Also shows where 快速笔记 go (the app's preference; set it in the app), and
设置 › 编辑, which --set changes (the app takes it when it next comes forward):
  backspace_to_title, cjk_spacing, markdown_shortcuts, auto_pair,
  smart_punctuation, calculate, vim, vim_switch_input, code_wrap,
  typewriter, smooth_caret, paragraph_focus, page_numbers, spell_check,
  grammar_check   on | off
  insert_menu list | tiles          quick_new last | document | markdown
  code_indent 4 | 2 | tab           paste formatting | text
  image_width original | 25 | 50 | 75 | 100
  image_align center | left         comments_pane always | when_needed
e.g. omn settings --set code_wrap=on --set code_indent=2"),
    (&["assets"], "omn assets | omn assets clean [NAME…]

清理未使用的图片和附件: the files in .assets no document uses, with sizes;
clean moves them (or the ones named) out, as the app does."),
    (&["info"], "omn info ITEM

文档信息: path, id, kind, top-level folder, created and modified, pinned, the
file on disk; created as the row under the app's title says it (a date in the
front matter, created or date, first); for a document 字数 and 字符数 (as the app counts), bytes, versions
kept and rev; for a folder how many documents and folders it holds."),
    (&["props"], "omn props DOC [--icon EMOJI|none] [--cover FILE|none] [--cover-x N] [--cover-y N]
      [--width standard|wide|full] [--reading on|off] [--refs on|off] [--outline on|off]
      [--info-row off|created,modified]
      [--set KEY=VALUE]… [--type KEY=text|list|number|checkbox|date|datetime]…
      [--add KEY=ITEM]… [--remove KEY=ITEM]… [--rename OLD=NEW]… [--unset KEY]…
      [--yaml TEXT]

A document's own settings, shown, or set: 文档图标, 封面 (a picture copied
in; -1…1 places it), 页宽, 阅读模式, 显示引用列表, the pinned 目录, the
文档信息 row under the title. Icon and cover are an Oh My Notes document's.

属性 (a Markdown file's front matter, an Oh My Notes document's <properties>), as
the panel under the title edits them: --set gives a value (in the type the
property has; a new one's from what it looks like: 5, 2026-12-05, true…;
tags and aliases take items split at commas); --type changes a type,
keeping what fits; --add and --remove change a list's items; --rename and
--unset; --yaml replaces them all with that YAML. Each flag repeats; only
the lines of what changed are rewritten in the file.

  omn props 周报 --icon 📝 --width wide
  omn props 三体 --set 状态=在读 --add tags=科幻,小说 --type 评分=number"),
    (&["convert"], "omn convert DOC --to md|doc [--force]

转换为 Markdown / 转换为 Oh My Notes 文档: the file changes format (its text before is
kept as a version). What the other format cannot hold (colors, columns,
icon and cover…; front matter the other way) is listed in error confirm;
--force goes ahead."),
    (&["export"], "omn export DOC --to FILE.md [--all] [--force]
omn export BOARD --to FILE.svg|FILE.excalidraw
omn export --git DEST [--in FOLDER]

下载为 → Markdown: 仅文本, or with --all 所有内容 (pictures, files and each
画板's SVG and .excalidraw in assets/ beside it). A 画板 exports as SVG or
Excalidraw. An existing file needs --force. PDF and printing need the app; a
数据库 exports with `omn table DOC --as csv`.

--git: the folder and its whole history as a Git repository in DEST (new or
empty; several folders: one each in DEST/<name>), one commit per version, by
who wrote it, from which device, at its time: the cloud's history, so the
folder must sync (`omn sync on`). Versions whose
contents are gone (older history thinned) are left out. Run again on the same
DEST: what is new is added, and files you changed there are left as they are."),
    (&["batch"], "omn batch [JSON|-]

A JSON list of operations, [{\"op\": NAME, \"args\": {…}}, …] (the names
`omn call` takes), from the argument or stdin, run in order as one
commit: if one fails, nothing is written. The output has each one's result
under results, and what was written under changes.

  echo '[{\"op\":\"mkdir\",\"args\":{\"name\":\"归档\"}},{\"op\":\"mv\",\"args\":{\"doc\":\"周报\",\"folder\":\"归档\"}}]' | omn batch"),
    (&["run"], "omn run [FILE|-] [-e CODE] [--timeout SECS] [--dry-run]

A JavaScript script against `lib` (call `help()` or `help(\"name\")` inside a
script to print the TypeScript API below). The whole script is one transaction:
if it throws or times out (60 s), nothing is written. Top-level await and
return work; a returned value is printed.

  omn run -e 'return lib.find(\"预算\").results.map(r => r.path)'"),
    (&["call"], "omn call OP [JSON|-]

Any operation by its name with JSON arguments, as `lib.call` in a script.
Operations: ls find load outline read blocks links check history trash_list
info props settings assets (reading; props and settings also write);
insert replace remove move set create mkdir rename mv trash pin unpin lock unlock
duplicate restore untrash import convert replace_text tidy_spacing
comments comment_add comment_reply comment_edit comment_react comment_solve
comment_reopen comment_delete
trash_purge version_save version_label version_copy
assets_clean table table_add table_update table_delete table_duplicate
table_move table_import table_field_add table_field_change
table_field_duplicate table_field_delete table_views table_view_add
table_view_set table_view_rename table_view_delete table_new table_rename
table_remove board board_add board_remove board_set board_act; export
(shell only). Arguments are the commands' options by name, the
document as \"doc\" and a block as \"at\". `load` is what lib.doc does:
a document's path, title and rev loaded into the script (not shown in the
app; that is `omn open`).

  omn call blocks '{\"doc\": \"周报\", \"kind\": \"todo\", \"done\": false}'"),
    (&["mcp"], "omn mcp [--library DIR]

An MCP server on stdin/stdout with two tools: `omn` (a command line) and
`omn_run` (a script). For agents that speak MCP but have no shell. E.g. in
an MCP client's settings: {\"command\": \"omn\", \"args\": [\"mcp\"]}
Accepts --app as a compatibility no-op flag."),
    (&["folders"], "omn folders [ls] | omn folders add PATH [--force] | omn folders remove NAME|PATH|KEY
omn folders rename NAME|PATH|KEY NEW | omn folders order NAME|KEY…

The top-level folders Oh My Notes' sidebar lists on this computer (主页), as
添加文件夹 / 从侧栏移除 in the app keep them: each line is name, path on disk,
key, and `default` for the one new things go to. `add` opens a folder where it
is (nothing is copied; a hidden .ohmynote folder is made in it); it must exist,
not be open already, not be inside one that is open, not hold one, and not be
a disk's top, the home folder or a system folder. A folder with a great many
files (dependencies and build output not counted) asks first, as the app does:
--force adds it anyway.
`remove` takes it off the sidebar; its files stay as they are. `rename`
renames the folder on disk (重命名); `order` puts the ones named first, in
that order, as a drag in the sidebar. A running
Oh My Notes shows the change within a few seconds. --dry-run checks, writes nothing.

  omn folders add ~/Documents/Notes
  omn folders remove Notes"),
    (&["sync"], "omn sync deploy [--wrangler | --token-stdin] [--account ID] [--name N] [--domain HOST] [--storage auto|do|r2] [--region R] [--quota-gb N]
omn sync connect LINK | connect ADDR KEY | connect - | recover ADDR [--wrangler | --token-stdin] | server [ADDR] | pair | rotate-key | upgrade-server [--account ID] [--name N] [--wrangler | --token-stdin]
omn sync logout [--everywhere] | status [--json] | check [--json]
omn sync devices [--json] | devices sign-out ID
omn sync on FOLDER [--join LIBRARY [--merge]] | off FOLDER | now [FOLDER] [--merge]
omn sync conflicts [FOLDER] [--json] | resolve DOC --keep mine|theirs|both
omn sync list-remote | clone LIBRARY DEST | history DOC | restore DOC VERSION | export DEST
omn sync space [LIBRARY [--history | --duplicates] [--type T] [--sort S] [--limit N] [--offset N]] [--json]
omn sync space clear LIBRARY [--older-than 30d | --deleted | --internal | --path P…] | remove LIBRARY | purge LIBRARY
omn sync mirror [URL --in FOLDER [--branch B] [--token -] | --in FOLDER [--repo OWNER/NAME | --create NAME] [--branch B]] [--now] [--off] [--force]
omn sync storage [status] [--in FOLDER] [--json] | settings [--set KEY=VALUE]… [--passphrase P] [--json]
omn sync storage now [BACKEND] [--in FOLDER] [--override-protect] [--force] [--json] | test BACKEND [--json]
omn sync storage export [--backend B]… [--backends none] [--uri] [--qr] [--include-secrets] [--passphrase P] [--no-options] [--no-encryption] [--no-status-bar] [--json]
omn sync storage import FILE|URI|- [--passphrase P] [--dry-run] [--json]
omn sync e2ee [status] | setup | recover [--code CODE] | recovery-code | pair [--qr] | join [CODE] | allow [ID] [--wait S] | request | remove DEVICE | encrypt FOLDER

Self-hosted cloud sync on your own Cloudflare account (Oh My Notes does not offer hosted storage).
This computer's CLI and app share one device session (kept in the system keychain) and
one set of synced folders.
`deploy` puts Oh My Notes' sync server on your own Cloudflare account and connects this
computer to it. It needs a Cloudflare API token, piped in with
--token-stdin or in CLOUDFLARE_API_TOKEN; with neither it prints the page that makes one
with the right permissions. --wrangler takes wrangler's sign-in instead (`npx wrangler
login`, one Allow in the browser; needs Node.js). --account ID picks a Cloudflare
account when your login has several. --domain HOST serves it on a custom
domain in the account (useful where workers.dev is blocked); --region picks where the
data lives (enam, wnam, sam, weur, eeur, apac, oc, afr, me; default: near this computer).
It prints a link that connects any device: `connect LINK` on another computer (`connect -`
reads from stdin), or `pair` for a one-time link and QR code. `rotate-key` makes a new
key; `recover ADDR` recovers access with your Cloudflare account; `upgrade-server`
updates the Worker to this version; `server [ADDR]` shows or switches between your
connected self-hosted servers; `logout` disconnects this device (local files stay).
`devices` lists and removes connected devices.
`on` uploads a top-level folder (resumable) and keeps it synced; --join links it to a
library already on your server; with --merge both sides merge cleanly. `off` stops;
the files stay. `now` syncs one folder, or every synced one. `conflicts` lists edits to
review; `resolve` decides one (`--keep mine|theirs|both`). `list-remote` lists remote
libraries; `clone` downloads one into DEST; `history`/`restore` view and restore cloud
versions; `export` downloads every library into DEST.
`space` shows usage on your server and clears old history (`space clear`/`remove`/`purge`).
`mirror URL --in FOLDER` pushes the folder's history one-way to a Git repository.
`e2ee` manages end-to-end encryption keys (`setup`, `pair`, `join`, `request`, `allow`,
`recover`, `recovery-code`, `remove`, `encrypt`).
`check` reports proxy routing and whether your configured self-hosted server is reachable.

  omn sync deploy --token-stdin < token.txt
  npx wrangler login && omn sync deploy --wrangler
  omn sync on Notes
  OH_MY_NOTES_MIRROR_TOKEN=github_pat_… omn sync mirror https://github.com/me/notes --in Notes
  omn sync history Notes/周报.xml && omn sync restore Notes/周报.xml 2"),
    (&["open"], "omn open DOC[#REF] [--dry-run] | omn open --folder FOLDER | omn open --trash

Shows the document in Oh My Notes, scrolled to the block REF names and with that
block selected (REF as `omn read` takes it: #3~k7f2, #2.1 or a heading's
text), a folder's page (a top-level folder's name opens its own), or the
trash (after `omn rm`, say). `omn new … --open` opens what it made. Oh My Notes
is launched if it isn't running. It goes through a ohmynotes:// link, which only
navigates: it prints the link; --dry-run prints it without opening it. The
link goes to the installed Oh My Notes (a development preview does not take them). With
--library DIR, that folder must be open in Oh My Notes (`omn folders add`).

  omn open 工作/周报#风险
  omn open --folder 工作/项目"),
    (&["clip"], "omn clip URL [--mode article|full|bookmark] [--in FOLDER] [--title TITLE] [--tag TAG]… [--no-images] [--markdown|--kind doc|md] [--html FILE|-] [--open] [--dry-run] [--json]

Clips a web page into a new note with structured properties (source, clipped, author,
published, site, tags). Default mode is `article` (main-content extraction); `full` keeps
the full body or piped selection HTML verbatim; `bookmark` creates a compact card with
lead image, excerpt and canonical link. Images are downloaded into .assets/ by default
(--no-images keeps remote URLs). Pass --html FILE or --html - to clip local or piped DOM
HTML without fetching the page over HTTP.

  omn clip https://example.com/post --in Reading --tag web --open
  cat page.html | omn clip https://example.com/post --html - --mode full --kind md"),
    (&["lock", "unlock"], "omn lock ITEM…\nomn unlock ITEM…\n\nTurns the read-only lock on or off for a document, subfolder, or top-level folder.\nLocked items refuse edits, renames, moves, conversions, and deletes until unlocked.\n"),
    (&["duplicate", "cp"], "omn duplicate ITEM [TITLE]

创建副本: a copy of the document (a 画板, a 数据库, a folder's 正文 too) or
the folder (FOLDER/, with all it holds) beside it, titled TITLE or \"<title> 副本\" as the app names it. Links inside the
copy still point where they pointed.

  omn duplicate 工作/周报 \"周报 模板\""),
    (&["pin", "unpin"], "omn pin ITEM… | omn unpin ITEM…

添加到「置顶」/ 从「置顶」移除: the document or folder shows in the sidebar's 置顶
list (`ls --json` says `pinned`). The file itself is not touched.

  omn pin 工作/周报"),
    (&["guide", "skill"], "omn guide
omn guide import [--in FOLDER] [--lang zh|en]

The full guide for agents: addressing, every command, the script API,
examples. It matches this omn; the agent skill (npx skills add
retvyn/oh-my-notes) carries the same guide as its reference.

`guide import` is Settings › About › Import the latest guide (设置 › 关于 ›
导入最新的开始指南): the Getting started guide (开始指南) that comes with this
version, as a new folder at the top of a top-level folder: \"Oh My Notes Guide\",
or \"Oh My Notes 指南\" in Chinese, numbered when the name is taken. Nothing there
is overwritten; pictures the library already has under another file of the
same name go to .assets/guides-2/ (and so on). --in picks the top-level folder
(default: the one Oh My Notes first put the guide in, else the first); --lang
the guide's language (default: Oh My Notes', Chinese for 简体中文, else English).

  omn guide import --in \"Oh My Notes\" --lang en"),
];

pub const SCRIPT_API: &str = r#"type Anchor = string | { id?: string; ref?: string };
type Where = "start" | "end" | { after?: Anchor; before?: Anchor; into?: Anchor; endOf?: Anchor; to?: "start" | "end" };
type TableTarget = { at?: Anchor; table?: string };
type RowRef = string | { _id: string };
type Cond = string | { field: string; op?: string; value?: unknown };
type RefHit = { ref: string; id: string };
type Block = { ref: string; id: string; kind: string; depth: number; text: string; level?: number; seq_auto?: boolean; done?: boolean; lang?: string; src?: string; nowrap?: number[]; children?: number; table?: string; row?: number; col?: number };
type CommentThread = { id: string; status: "open" | "solved"; anchor: "text" | "block" | "page" | "deleted"; quote: string; refs: string[]; author: string; at: string; replies: { id: string; author: string; at: string; edited?: string; text: string; reactions?: { emoji: string; by: string[] }[] }[]; solved_by?: string; solved_at?: string };

interface Library {
  ls(folder?: string | { folder?: string; recursive?: boolean; kind?: string }, opts?: { recursive?: boolean; kind?: string }): { path: string; id?: string; title?: string; kind: string; modified?: string; created?: string; pinned?: boolean; locked?: boolean; locked_by?: "own" | "folder" | "top"; icon?: string; top?: boolean; dir?: string; key?: string; available?: boolean; documents?: number; default?: boolean; error?: string }[];
  find(query: string, opts?: { folder?: string; in?: string; limit?: number }): { total: number; results: { path: string; title: string; rev: string; hits: { ref: string; kind: string; text: string }[]; more_hits?: number }[] };
  doc(path: string, opts?: { rev?: string }): Doc;
  create(title: string, opts?: { folder?: string; in?: string; md?: string; markdown?: boolean; kind?: "doc" | "md" | "board" | "table"; csv?: string; fields?: string[] | string }): Doc | { path: string; kind: "table"; new: true };
  mkdir(name: string, opts?: { folder?: string; in?: string }): { path: string; mkdir: true };
  check(): { documents: number; issues: { path: string; code: string; message: string }[] };
  trash(): { id: string; title: string; folder: string; deleted: string }[];
  untrash(name: string): { title: string; id: string; folder: string; untrash: true };
  purge(name: string | true, opts?: { force?: boolean }): { id: string; title: string; folder: string }[];
  rename(path: string, title: string): { path: string; id: string; kind: string; rename: string };
  move(path: string, folder?: string, opts?: { before?: string; after?: string; to?: "start" | "end" }): { path: string; id: string; kind: string; to: string; across?: boolean };
  remove(path: string): { path: string; id: string; kind: string; trash: true };
  pin(path: string, on?: boolean): { path: string; id: string; kind: string; pinned: boolean };
  duplicate(path: string, title?: string): { path: string; id: string; kind: string; duplicate: string };
  info(path: string): Record<string, unknown>;
  comments(folder?: string | { folder?: string; status?: "open" | "solved" | "all" }, opts?: { status?: "open" | "solved" | "all" }): { path: string; rev: string; comments: CommentThread[] }[];
  settings(opts?: { folder?: string; in?: string; trashDays?: number; historyRetentionDays?: number }): { folders: { folder: string; key: string; trash_days: number; history_retention_days: number }[]; quick_note_folder?: string; editing: Record<string, unknown> };
  unusedAssets(): { path: string; name: string; size: number }[];
  call<T = unknown>(op: string, args?: Record<string, unknown>): T;
}

interface Doc {
  readonly key: string;
  readonly path: string;
  readonly title: string;
  readonly kind: "doc" | "md" | "board" | "table";
  readonly rev: string;
  readonly block_count: number;
  readonly new: boolean;
  outline(): { path: string; title: string; kind: string; rev: string; block_count: number; chars: number; headings: { ref: string; level: number; seq_auto: boolean; text: string; chars: number }[]; top?: { ref: string; kind: string; text: string }[] };
  markdown(at?: Anchor, opts?: { section?: boolean; heading?: boolean }): string;
  text(at?: Anchor, opts?: { section?: boolean; heading?: boolean }): string;
  blocks(filter?: { kind?: string; grep?: string; done?: boolean; within?: Anchor }): Block[];
  block(at: Anchor): Block;
  section(at: Anchor): Block[];
  insert(md: string, where?: Where): RefHit[];
  append(md: string): RefHit[];
  prepend(md: string): RefHit[];
  replace(at: Anchor, md: string, opts?: { section?: boolean }): RefHit[];
  remove(at: Anchor, opts?: { section?: boolean }): number;
  move(at: Anchor, where: Where, opts?: { section?: boolean }): RefHit[];
  setText(at: Anchor, text: string): void;
  setDone(at: Anchor, done?: boolean): void;
  setKind(at: Anchor, kind: string): void;
  style(at: Anchor, s?: { align?: "left" | "center" | "right"; bg?: string; color?: string; highlight?: string }): void;
  replaceText(find: string, withText?: string, opts?: { regex?: boolean }): number;
  tidySpacing(): number;
  rename(title: string): void;
  moveTo(folder?: string, opts?: { before?: string; after?: string; to?: "start" | "end" }): void;
  trash(): void;
  pin(on?: boolean): void;
  duplicate(title?: string): void;
  links(): { path: string; out: { to: string | null; broken: boolean; text: string }[]; back: { from: string; title: string; text: string[] }[] };
  info(): Record<string, unknown>;
  props(p?: { icon?: string; cover?: string; coverX?: number; coverY?: number; width?: "standard" | "wide" | "full"; reading?: boolean | string; refs?: boolean | string; outline?: boolean | string; infoRow?: string | string[] }): Record<string, unknown>;
  convert(to: "md" | "doc", opts?: { force?: boolean }): Record<string, unknown>;
  history(version?: string | number): Record<string, unknown>;
  restore(version: string | number): void;
  saveVersion(label?: string): void;
  labelVersion(version: string | number, label?: string): void;
  copyVersion(version: string | number, title?: string): void;
  comments(opts?: { status?: "open" | "solved" | "all" }): CommentThread[];
  comment(at: Anchor | null, text: string, opts?: { quote?: string; occurrence?: number; page?: boolean; author?: string }): CommentThread;
  reply(id: string, text: string, opts?: { author?: string }): CommentThread;
  editReply(id: string, replyId: string, text: string): CommentThread;
  react(id: string, emoji: string, opts?: { reply?: string; author?: string }): CommentThread;
  solve(id: string, opts?: { author?: string }): CommentThread;
  reopen(id: string): CommentThread;
  deleteComment(id: string, replyId?: string): void;
  table(opts?: TableTarget & { view?: string; where?: Cond | Cond[]; any?: boolean; sort?: string | string[]; group?: string | string[]; fields?: string | string[]; stats?: boolean | string | string[]; as?: "json" | "csv" | "md"; limit?: number; offset?: number }): Record<string, unknown>;
  addRows(rows: Record<string, unknown> | Record<string, unknown>[], opts?: TableTarget): string[];
  updateRows(rows: (Record<string, unknown> & { _id: string })[], opts?: TableTarget): string[];
  updateRow(row: RowRef, set: Record<string, unknown>, opts?: TableTarget): string[];
  deleteRows(rows: RowRef | RowRef[], opts?: TableTarget): number;
  updateWhere(where: Cond | Cond[], set: Record<string, unknown>, opts?: TableTarget & { any?: boolean; view?: string }): string[];
  deleteWhere(where: Cond | Cond[], opts?: TableTarget & { any?: boolean; view?: string }): string[];
  duplicateRows(rows: RowRef | RowRef[], opts?: TableTarget): string[];
  moveRows(rows: RowRef | RowRef[], where?: { before?: string; after?: string; to?: number | "start" | "end" }, opts?: TableTarget): string[];
  importRows(rows: string | Record<string, unknown>[], opts?: TableTarget & { createFields?: boolean }): Record<string, unknown>;
  addField(name: string, type?: string, opts?: TableTarget & { options?: string[]; formula?: string; link?: string; lookup?: string; rollup?: string; format?: string; after?: string; description?: string; twoWay?: boolean; single?: boolean }): Record<string, unknown>;
  changeField(name: string, changes?: TableTarget & { name?: string; type?: string; options?: string[]; addOptions?: string[]; removeOptions?: string[]; renameOptions?: Record<string, string> | string[]; formula?: string; link?: string; lookup?: string; rollup?: string; format?: string; description?: string; single?: boolean }): Record<string, unknown>;
  duplicateField(name: string, opts?: TableTarget): string;
  deleteFields(names: string | string[], opts?: TableTarget): Record<string, unknown>;
  views(opts?: TableTarget): Record<string, unknown>[];
  addView(name: string, opts?: TableTarget & { kind?: "grid" | "kanban" | "calendar" | "gantt" | "form" }): Record<string, unknown>;
  setView(name: string, set?: TableTarget & { where?: Cond | Cond[]; any?: boolean; sort?: string | string[]; group?: string | string[]; hide?: string[]; show?: string[]; nowrap?: string[]; wrap?: string[]; order?: string[]; stack?: string; date?: string; end?: string; scale?: "day" | "week" | "month"; required?: string[]; desc?: string; stats?: Record<string, string>; clear?: string | string[] }): Record<string, unknown>;
  renameView(name: string, to: string, opts?: TableTarget): void;
  deleteView(name: string, opts?: TableTarget): void;
  addTable(name: string, opts?: { at?: Anchor; fields?: string[]; csv?: string }): Record<string, unknown>;
  renameTable(name: string, to: string, opts?: { at?: Anchor }): void;
  removeTable(name: string, opts?: { at?: Anchor; force?: boolean }): void;
  board(opts?: { at?: Anchor; full?: boolean }): { path: string; rev: string; elements: Record<string, unknown>[]; bounds?: { x: number; y: number; w: number; h: number }; scene?: unknown };
  addToBoard(elements: Record<string, unknown>[], opts?: { at?: Anchor; replace?: boolean }): string[];
  removeFromBoard(ids: string | string[], opts?: { at?: Anchor }): number;
  boardAction(action: string, ids: string | string[], opts?: { at?: Anchor }): Record<string, unknown>;
  setOnBoard(ids: string | string[], set?: { x?: number; y?: number; stroke?: string; fill?: string; opacity?: number; link?: string }, opts?: { at?: Anchor }): Record<string, unknown>;
}

declare const lib: Library;
declare function help(name?: string): void;
declare function print(...args: unknown[]): void;
declare const console: { log(...a: unknown[]): void; info(...a: unknown[]): void; warn(...a: unknown[]): void; error(...a: unknown[]): void };"#;

pub fn of(cmd: Option<&str>) -> R<String> {
    let Some(c) = cmd else { return Ok(format!("{HELP}\n")) };
    COMMANDS.iter().find(|(names, _)| names.contains(&c)).map(|(_, t)| {
        if c == "run" { format!("{t}\n\n{SCRIPT_API}\n") } else { format!("{t}\n") }
    })
        .ok_or_else(|| fail("usage", format!("no command {c:?}")).hint("`omn help` lists them"))
}
