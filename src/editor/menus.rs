use crate::model::{BlockId, BlockKind};

use super::core::{Core, TITLE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashKind {
    Text,
    Heading(u8),
    Ordered,
    Bullet,
    Code,
    Quote,
    Divider,
    Link,
    Todo,
    Image,
    Table,
    Grid,
    Callout,
    Formula,
    Countdown,
    Button,
    File,
    Reminder,
    Board,
    DataTable,
    Embed,
}

pub struct SlashItem {
    pub kind: SlashKind,
    pub label: &'static str,
    pub icon: &'static str,
    pub color: u32,
    pub group: usize,
    pub keywords: &'static [&'static str],
}

pub struct SlashGroup {
    pub title: &'static str,
    pub keywords: &'static [&'static str],
}

pub const GRID_COLS: usize = 6;
pub const GROUPS: [SlashGroup; 4] = [
    SlashGroup { title: "基础", keywords: &["基础", "basic", "jichu", "jc"] },
    SlashGroup { title: "常用", keywords: &["常用", "common", "changyong", "cy"] },
    SlashGroup { title: "团队协作", keywords: &["团队协作", "collaboration", "tuanduixiezuo", "tdxz"] },
    SlashGroup { title: "小应用", keywords: &["小应用", "miniapp", "xiaoyingyong", "xyy"] },
];

pub const BLUE: u32 = 0x336df4;
pub const INDIGO: u32 = 0x5b65f5;
pub const GREEN: u32 = 0x35bd4b;
pub const ORANGE: u32 = 0xff811a;
pub const YELLOW: u32 = 0xffc60a;
pub const TEAL: u32 = 0x2dbeab;
pub const NEUTRAL: u32 = 0x2b2f36;
pub const WATHET: u32 = 0x1295ca;

pub const SLASH_ITEMS: &[SlashItem] = &[
    SlashItem {
        kind: SlashKind::Text,
        label: "文本",
        icon: "type", color: BLUE,
        group: 0,
        keywords: &["正文", "文字", "text", "zhengwen", "zw", "wenben", "wb", "wenzi", "wz"],
    },
    SlashItem {
        kind: SlashKind::Heading(1),
        label: "一级标题",
        icon: "heading-1", color: BLUE,
        group: 0,
        keywords: &["yijibiaoti", "yjbt", "大标题", "标题1", "heading1", "header1", "h1"],
    },
    SlashItem {
        kind: SlashKind::Heading(2),
        label: "二级标题",
        icon: "heading-2", color: BLUE,
        group: 0,
        keywords: &["erjibiaoti", "ejbt", "中标题", "标题2", "heading2", "header2", "h2"],
    },
    SlashItem {
        kind: SlashKind::Heading(3),
        label: "三级标题",
        icon: "heading-3", color: BLUE,
        group: 0,
        keywords: &["sanjibiaoti", "sjbt", "小标题", "标题3", "heading3", "header3", "h3"],
    },
    SlashItem {
        kind: SlashKind::Heading(4),
        label: "四级标题",
        icon: "heading-4", color: BLUE,
        group: 0,
        keywords: &["sijibiaoti", "sjbt", "标题4", "heading4", "header4", "h4"],
    },
    SlashItem {
        kind: SlashKind::Heading(5),
        label: "五级标题",
        icon: "heading-5", color: BLUE,
        group: 0,
        keywords: &["wujibiaoti", "wjbt", "标题5", "heading5", "header5", "h5"],
    },
    SlashItem {
        kind: SlashKind::Ordered,
        label: "有序列表",
        icon: "list-ordered", color: INDIGO,
        group: 0,
        keywords: &["youxuliebiao", "yxlb", "numbered", "ordered", "list"],
    },
    SlashItem {
        kind: SlashKind::Bullet,
        label: "无序列表",
        icon: "list", color: INDIGO,
        group: 0,
        keywords: &["wuxuliebiao", "wxlb", "bullet", "unordered", "list"],
    },
    SlashItem { kind: SlashKind::Todo, label: "任务", icon: "todo", color: INDIGO, group: 0, keywords: &["todo", "renwu", "rw"] },
    SlashItem { kind: SlashKind::Code, label: "代码块", icon: "braces", color: GREEN, group: 0, keywords: &["code", "daimakuai", "dmk"] },
    SlashItem {
        kind: SlashKind::Quote,
        label: "引用",
        icon: "quote", color: BLUE,
        group: 0,
        keywords: &["quote", "yinyong", "yy", "cite"],
    },
    SlashItem { kind: SlashKind::Callout, label: "高亮块", icon: "callout", color: ORANGE, group: 0, keywords: &["callout", "gaoliangkuai", "glk", "highlight"] },
    SlashItem {
        kind: SlashKind::Divider,
        label: "分隔线",
        icon: "divider", color: ORANGE,
        group: 0,
        keywords: &["分割线", "divider", "fengexian", "fgx", "line"],
    },
    SlashItem {
        kind: SlashKind::Link,
        label: "链接",
        icon: "link", color: BLUE,
        group: 0,
        keywords: &["lianjie", "lj", "link", "url", "hyperlink"],
    },
    SlashItem { kind: SlashKind::Todo, label: "任务", icon: "todo", color: INDIGO, group: 1, keywords: &["todo", "renwu", "rw"] },
    SlashItem { kind: SlashKind::Image, label: "图片", icon: "image", color: YELLOW, group: 1, keywords: &["image", "tupian", "tp"] },
    SlashItem {
        kind: SlashKind::File,
        label: "视频或文件",
        icon: "paperclip", color: WATHET,
        group: 1,
        keywords: &["视频", "文件", "附件", "shipinhuowenjian", "sphwj", "shipin", "wenjian", "fujian", "file", "video", "attachment"],
    },
    SlashItem { kind: SlashKind::Table, label: "表格", icon: "table", color: TEAL, group: 1, keywords: &["table", "biaoge", "bg"] },
    SlashItem {
        kind: SlashKind::Grid,
        label: "分栏",
        icon: "columns-2", color: INDIGO,
        group: 1,
        keywords: &["column", "fenlan", "fl", "grid", "buju"],
    },
    SlashItem {
        kind: SlashKind::Callout,
        label: "高亮块",
        icon: "callout", color: ORANGE,
        group: 1,
        keywords: &["callout", "gaoliangkuai", "glk", "highlight"],
    },
    SlashItem {
        kind: SlashKind::Formula,
        label: "公式",
        icon: "sigma", color: NEUTRAL,
        group: 1,
        keywords: &["gongshi", "gs", "latex", "formula", "equation", "math"],
    },
    SlashItem { kind: SlashKind::DataTable, label: "数据库", icon: "doc-table", color: TEAL, group: 1, keywords: &["数据库", "数据表", "多维表格", "shujuku", "sjk", "shujubiao", "sjb", "duoweibiaoge", "database", "bitable", "datatable", "base"] },
    SlashItem { kind: SlashKind::Board, label: "画板", icon: "board", color: GREEN, group: 1, keywords: &["画板", "huaban", "hb", "board", "whiteboard", "excalidraw", "draw"] },
    SlashItem { kind: SlashKind::Embed, label: "嵌入文档", icon: "doc", color: BLUE, group: 1, keywords: &["embed", "qianru", "qr", "page", "doc", "wiki", "![["] },
    SlashItem { kind: SlashKind::Button, label: "按钮", icon: "button", color: BLUE, group: 1, keywords: &["按钮", "anniu", "an", "button"] },
    SlashItem {
        kind: SlashKind::Reminder,
        label: "日期提醒",
        icon: "alarm-clock", color: ORANGE,
        group: 2,
        keywords: &["日期提醒", "riqitixing", "rqtx", "reminder", "tixing", "date"],
    },
    SlashItem { kind: SlashKind::Countdown, label: "倒计时", icon: "timer", color: ORANGE, group: 3, keywords: &["倒计时", "djs", "timer", "daojishi", "countdown"] },
];

pub fn markdown_ok(kind: SlashKind) -> bool {
    !matches!(kind, SlashKind::File | SlashKind::Grid | SlashKind::Callout | SlashKind::Button | SlashKind::Reminder | SlashKind::Countdown | SlashKind::Board | SlashKind::DataTable)
}

pub fn basic_visible(kind: SlashKind, grid: bool, with_text: bool) -> bool {
    match kind {
        SlashKind::Text => !grid || with_text,
        SlashKind::Todo => grid && !with_text,
        SlashKind::Callout => grid,
        _ => true,
    }
}

pub fn basic_tip(kind: SlashKind) -> (Option<&'static str>, Option<&'static str>) {
    let turn = |label: &str| TURN_ITEMS.iter().find(|t| t.label == label).map(|t| (t.keys.map(|k| crate::shortcuts::hint(t.action, k)), t.md));
    match kind {
        SlashKind::Text => turn("正文"),
        SlashKind::Heading(l) => turn(["一级标题", "二级标题", "三级标题", "四级标题", "五级标题"][(l.clamp(1, 5) - 1) as usize]),
        SlashKind::Ordered => turn("有序列表"),
        SlashKind::Bullet => turn("无序列表"),
        SlashKind::Code => turn("代码块"),
        SlashKind::Quote => turn("引用"),
        SlashKind::Divider => Some((Some(crate::shortcuts::hint("editor::InsertDivider", "⌘ + ⌥ + S")), Some("---"))),
        SlashKind::Link => Some((Some(crate::shortcuts::hint("editor::Link", "⌘ + K")), None)),
        _ => None,
    }
    .unwrap_or((None, None))
}
pub struct TileGroup {
    pub title: &'static str,
    pub kinds: &'static [SlashKind],
}

pub const TILES: &[TileGroup] = &[
    TileGroup { title: "文本", kinds: &[SlashKind::Text, SlashKind::Heading(1), SlashKind::Heading(2), SlashKind::Heading(3), SlashKind::Heading(4), SlashKind::Heading(5)] },
    TileGroup { title: "列表与块", kinds: &[SlashKind::Bullet, SlashKind::Ordered, SlashKind::Todo, SlashKind::Quote, SlashKind::Callout, SlashKind::Code, SlashKind::Divider] },
    TileGroup { title: "媒体", kinds: &[SlashKind::Image, SlashKind::File, SlashKind::Link, SlashKind::Embed, SlashKind::Formula] },
    TileGroup { title: "表格与画板", kinds: &[SlashKind::Table, SlashKind::Grid, SlashKind::DataTable, SlashKind::Board] },
    TileGroup { title: "小应用", kinds: &[SlashKind::Button, SlashKind::Reminder, SlashKind::Countdown] },
];

pub fn tile_hint(kind: SlashKind) -> Option<String> {
    Some(match kind {
        SlashKind::Heading(l) => "#".repeat(l.clamp(1, 5) as usize),
        SlashKind::Ordered => "1.".into(),
        SlashKind::Bullet => "-".into(),
        SlashKind::Todo => "[]".into(),
        SlashKind::Code => "```".into(),
        SlashKind::Quote => ">".into(),
        SlashKind::Divider => "---".into(),
        SlashKind::Formula => "$$".into(),
        SlashKind::Link => crate::shortcuts::hint("editor::Link", "⌘ + K").replace(" + ", ""),
        _ => return None,
    })
}

pub fn item_of(kind: SlashKind) -> usize { SLASH_ITEMS.iter().position(|it| it.kind == kind).unwrap_or(0) }

pub fn tile_rows(g: &[usize]) -> usize { g.len() + 1 }

pub fn tile_columns(groups: &[Vec<usize>], cols: usize) -> Vec<std::ops::Range<usize>> {
    let n = groups.len();
    let cols = cols.clamp(1, n.max(1));
    let h: Vec<usize> = groups.iter().map(|g| tile_rows(g)).collect();
    let mut best = vec![vec![(usize::MAX, n); n + 1]; cols + 1];
    best[0][n] = (0, n);
    for k in 1..=cols {
        for i in (0..n).rev() {
            let mut sum = 0;
            for j in i + 1..=n {
                sum += h[j - 1];
                let rest = best[k - 1][j].0;
                if rest == usize::MAX { continue }
                let m = sum.max(rest);
                if m < best[k][i].0 { best[k][i] = (m, j) }
            }
        }
    }
    let (mut out, mut i, mut k) = (vec![], 0, cols);
    while i < n && k > 0 {
        let j = best[k][i].1;
        out.push(i..j);
        i = j;
        k -= 1;
    }
    out
}

const PINYIN: &[(char, &str)] = &[
    ('一', "yi"), ('三', "san"), ('二', "er"), ('五', "wu"), ('亮', "liang"), ('代', "dai"), ('件', "jian"),
    ('任', "ren"), ('倒', "dao"), ('入', "ru"), ('公', "gong"), ('分', "fen"), ('列', "lie"), ('务', "wu"), ('四', "si"),
    ('图', "tu"), ('块', "kuai"), ('嵌', "qian"), ('序', "xu"), ('库', "ku"), ('式', "shi"), ('引', "yin"), ('或', "huo"),
    ('按', "an"), ('据', "ju"), ('接', "jie"), ('提', "ti"), ('数', "shu"), ('文', "wen"), ('无', "wu"),
    ('日', "ri"), ('时', "shi"), ('有', "you"), ('期', "qi"), ('本', "ben"), ('板', "ban"), ('档', "dang"), ('标', "biao"),
    ('栏', "lan"), ('格', "ge"), ('片', "pian"), ('用', "yong"), ('画', "hua"), ('码', "ma"), ('级', "ji"),
    ('线', "xian"), ('表', "biao"), ('视', "shi"), ('计', "ji"), ('醒', "xing"), ('钮', "niu"), ('链', "lian"),
    ('隔', "ge"), ('频', "pin"), ('题', "ti"), ('高', "gao"),
];

fn pinyin(label: &str) -> Option<String> {
    label.chars().map(|c| if c.is_ascii() { Some(c.to_ascii_lowercase().to_string()) } else { PINYIN.iter().find(|(k, _)| *k == c).map(|(_, p)| p.to_string()) }).collect()
}

pub fn filter_slash(query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..SLASH_ITEMS.len()).collect();
    }
    let prefix = |words: &[&str]| words.iter().any(|w| w.to_lowercase().starts_with(&q));
    let contains = |words: &[&str]| words.iter().any(|w| w.to_lowercase().contains(&q));
    let mut ranked: Vec<(u8, usize)> = vec![];
    for (i, it) in SLASH_ITEMS.iter().enumerate() {
        let extra = if it.kind == SlashKind::Embed { super::embed::slash_embed_item().2 } else { &[] };
        let item_words: Vec<&str> = [it.label, crate::settings::localize(it.label, true)]
            .into_iter()
            .chain(it.keywords.iter().copied())
            .chain(extra.iter().copied())
            .collect();
        let group_words = GROUPS[it.group].keywords;
        let rank = if prefix(&item_words) || pinyin(it.label).is_some_and(|p| p.starts_with(&q)) {
            0
        } else if prefix(group_words) {
            1
        } else if contains(&item_words) {
            2
        } else if contains(group_words) {
            3
        } else {
            continue;
        };
        ranked.push((rank, i));
    }
    ranked.sort_by_key(|(r, _)| *r);
    ranked.into_iter().map(|(_, i)| i).collect()
}

pub struct TurnItem {
    pub label: &'static str,
    pub action: &'static str,
    pub icon: &'static str,
    pub keys: Option<&'static str>,
    pub tip: &'static str,
    pub md: Option<&'static str>,
    pub kind: fn() -> BlockKind,
}

pub const TURN_ITEMS: &[TurnItem] = &[
    TurnItem { label: "正文", action: "editor::TurnText", icon: "type", keys: Some("⌘ + ⌥ + 0"), tip: "正文", md: None, kind: || BlockKind::Text },
    TurnItem { label: "一级标题", action: "editor::TurnH1", icon: "heading-1", keys: Some("⌘ + ⌥ + 1"), tip: "一级标题", md: Some("# 空格"), kind: || heading(1) },
    TurnItem { label: "二级标题", action: "editor::TurnH2", icon: "heading-2", keys: Some("⌘ + ⌥ + 2"), tip: "二级标题", md: Some("## 空格"), kind: || heading(2) },
    TurnItem { label: "三级标题", action: "editor::TurnH3", icon: "heading-3", keys: Some("⌘ + ⌥ + 3"), tip: "三级标题", md: Some("### 空格"), kind: || heading(3) },
    TurnItem { label: "四级标题", action: "editor::TurnH4", icon: "heading-4", keys: Some("⌘ + ⌥ + 4"), tip: "四级标题", md: Some("#### 空格"), kind: || heading(4) },
    TurnItem { label: "五级标题", action: "editor::TurnH5", icon: "heading-5", keys: Some("⌘ + ⌥ + 5"), tip: "五级标题", md: Some("##### 空格"), kind: || heading(5) },
    TurnItem { label: "有序列表", action: "editor::TurnOrdered", icon: "list-ordered", keys: Some("⌘ + Shift + 7"), tip: "有序列表", md: Some("1. 空格"), kind: || BlockKind::Ordered { seq: None } },
    TurnItem { label: "无序列表", action: "editor::TurnBullet", icon: "list", keys: Some("⌘ + Shift + 8"), tip: "无序列表", md: Some("- 空格 或 * 空格"), kind: || BlockKind::Bullet },
    TurnItem { label: "任务", action: "editor::TurnTodo", icon: "todo", keys: Some("⌘ + ⌥ + T"), tip: "任务列表", md: Some("[] 空格"), kind: || BlockKind::Todo { done: false } },
    TurnItem { label: "代码块", action: "editor::TurnCode", icon: "braces", keys: Some("⌘ + ⌥ + C"), tip: "代码块", md: Some("``` 空格 或 ``` 代码语言 空格"), kind: || code_block("Plain Text") },
    TurnItem { label: "引用", action: "editor::TurnQuote", icon: "quote", keys: Some("⌘ + Shift + >"), tip: "引用", md: Some("> 空格"), kind: || BlockKind::Quote },
    TurnItem { label: "高亮块", action: "", icon: "callout", keys: None, tip: "高亮块", md: None, kind: || callout(None) },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuShape {
    Text,
    Code,
    Callout,
    Other,
}

impl MenuShape {
    pub fn of(kind: &BlockKind) -> Self {
        match kind {
            BlockKind::Text
            | BlockKind::Heading { .. }
            | BlockKind::Ordered { .. }
            | BlockKind::Bullet
            | BlockKind::Todo { .. }
            | BlockKind::Quote => MenuShape::Text,
            BlockKind::Code { .. } => MenuShape::Code,
            BlockKind::Callout { .. } => MenuShape::Callout,
            _ => MenuShape::Other,
        }
    }

    pub fn turn_items(self) -> Vec<&'static TurnItem> {
        let keep = |t: &&TurnItem| match self {
            MenuShape::Text => true,
            MenuShape::Code => t.label != "高亮块",
            MenuShape::Callout => !matches!(t.label, "代码块" | "引用"),
            MenuShape::Other => false,
        };
        TURN_ITEMS.iter().filter(keep).collect()
    }
}

pub fn heading(level: u8) -> BlockKind {
    BlockKind::Heading { level, seq_auto: false }
}

pub fn justify_offered(core: &Core, id: BlockId) -> bool {
    id != TITLE
        && !core.is_in_table(id)
        && core.kind_of(id).is_some_and(|k| {
            MenuShape::of(k) == MenuShape::Text && !matches!(k, BlockKind::Heading { .. } | BlockKind::Quote)
        })
}

pub fn code_block(lang: &str) -> BlockKind {
    BlockKind::new_code(Some(lang))
}

pub fn callout(emoji: Option<&str>) -> BlockKind {
    BlockKind::Callout {
        emoji: emoji.map(str::to_string).unwrap_or_else(random_emoji),
        bg: Some(crate::model::ColorName("light-orange".into())),
        border: Some(crate::model::ColorName("orange".into())),
        text_color: None,
        md: None,
    }
}

pub fn same_kind(a: &BlockKind, b: &BlockKind) -> bool {
    match (a, b) {
        (BlockKind::Heading { level: x, .. }, BlockKind::Heading { level: y, .. }) => x == y,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

pub const CALLOUT_EMOJI: [&str; 30] = [
    "💡", "👍", "🌟", "🎉", "📌", "📚", "✏️", "✍️", "❤️", "📍", "🥖", "⚽", "🎹", "🎼", "⛱️", "🎨", "🥇", "🏆", "🎁", "🌅",
    "🏕️", "🏖️", "🏝️", "🚅", "🥛", "🌰", "🍰", "🍞", "🦄", "🐵",
];

pub fn random_index(n: usize) -> usize {
    let r = uuid::Uuid::new_v4().as_u128();
    (r % n as u128) as usize
}

pub fn random_emoji() -> String {
    CALLOUT_EMOJI[random_index(CALLOUT_EMOJI.len())].to_string()
}

use crate::lang::LANGS;

pub fn filter_languages(q: &str) -> Vec<&'static str> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return LANGS.iter().map(|l| l.0).collect();
    }
    let mut exact = vec![];
    let mut prefix = vec![];
    let mut rest = vec![];
    for &(name, token, aliases) in LANGS {
        let low = name.to_lowercase();
        if low == q || token == q || aliases.contains(&q.as_str()) {
            exact.push(name);
        } else if low.starts_with(&q) || token.starts_with(&q) || aliases.iter().any(|a| a.starts_with(&q)) {
            prefix.push(name);
        } else if low.contains(&q) || token.contains(&q) || aliases.iter().any(|a| a.contains(&q)) {
            rest.push(name);
        }
    }
    exact.extend(prefix);
    exact.extend(rest);
    exact
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_columns_balance() {
        let groups: Vec<Vec<usize>> = TILES.iter().map(|g| g.kinds.iter().map(|k| item_of(*k)).collect()).collect();
        let tallest = |cols: usize| tile_columns(&groups, cols).iter().map(|r| groups[r.clone()].iter().map(|g| tile_rows(g)).sum::<usize>()).max().unwrap();
        assert_eq!(tile_columns(&groups, 5).len(), 5);
        assert_eq!(tallest(5), 8);
        assert_eq!(tallest(4), 9);
        assert_eq!(tallest(3), 14);
        assert_eq!(tile_columns(&groups, 3).iter().map(|r| r.len()).sum::<usize>(), TILES.len());
        for g in TILES { for k in g.kinds { assert_eq!(SLASH_ITEMS[item_of(*k)].kind, *k) } }
    }

    #[test]
    fn slash_pinyin_prefix() {
        for it in SLASH_ITEMS {
            assert!(pinyin(it.label).is_some(), "{} has a character PINYIN lacks", it.label);
        }
        assert_eq!(pinyin("表格").as_deref(), Some("biaoge"));
        for (q, want) in [("biao", "表格"), ("biaog", "表格"), ("fenl", "分栏"), ("daoji", "倒计时"), ("gaoliang", "高亮块"), ("shujuk", "数据库")] {
            let r = filter_slash(q);
            assert!(r.iter().any(|i| SLASH_ITEMS[*i].label == want), "{q} should find {want}");
        }
        assert_eq!(SLASH_ITEMS[filter_slash("biaog")[0]].label, "表格");
    }

    #[test]
    fn slash_ranking() {
        let r = filter_slash("bg");
        assert_eq!(SLASH_ITEMS[r[0]].label, "表格");
        let r = filter_slash("cy");
        assert!(r.iter().all(|i| SLASH_ITEMS[*i].group == 1));
        assert_eq!(r.len(), 11);
        for q in ["embed", "qianru", "![["] {
            let m = filter_slash(q);
            assert!(m.iter().any(|i| SLASH_ITEMS[*i].kind == SlashKind::Embed), "{q}");
        }
        assert!(filter_slash("zzz").is_empty());
        assert_eq!(SLASH_ITEMS[filter_slash("djs")[0]].label, "倒计时");
        let r = filter_slash("list");
        assert_eq!(SLASH_ITEMS[r[0]].label, "有序列表");
    }

    #[test]
    fn justify_only_on_plain_body_paragraphs() {
        let c = Core::new(crate::docxml::parse(
            "<title>T</title><h1>h</h1><ul><li>列表体<p>列表里的段落</p></li></ul>\
             <blockquote><p>引用里的段落</p></blockquote>\
             <callout emoji=\"💡\"><p>高亮块里的段落</p></callout>\
             <table><tr><td><p>格</p></td></tr></table><p>正文</p>",
        ).unwrap());
        let find = |text: &str| {
            c.block_order(false).into_iter().find(|id| c.text_of(*id).is_some_and(|t| t.text == text)).unwrap()
        };
        assert!(!justify_offered(&c, TITLE), "文档标题不提供");
        let heading = c.block_order(false).into_iter().find(|id| matches!(c.kind_of(*id), Some(BlockKind::Heading { .. }))).unwrap();
        assert!(!justify_offered(&c, heading));
        let quote = c.block_order(false).into_iter().find(|id| matches!(c.kind_of(*id), Some(BlockKind::Quote))).unwrap();
        assert!(!justify_offered(&c, quote), "引用容器自己没有正文");
        assert!(!justify_offered(&c, find("格")), "表格单元格跳过");
        let item = c.block_order(false).into_iter().find(|id| c.kind_of(*id).is_some_and(|k| k.is_list())).unwrap();
        assert!(justify_offered(&c, item), "列表体有自己的正文");
        assert!(justify_offered(&c, find("引用里的段落")));
        assert!(justify_offered(&c, find("高亮块里的段落")));
        assert!(justify_offered(&c, find("正文")));
    }

    #[test]
    fn filter_languages_matches_aliases_and_ranks_exact_first() {
        for (q, want) in [
            ("js", "JavaScript"),
            ("ts", "TypeScript"),
            ("py", "Python"),
            ("cpp", "C++"),
            ("yml", "YAML"),
            ("md", "Markdown"),
            ("cs", "C#"),
            ("objc", "Objective-C"),
            ("sh", "Bash"),
            ("shell", "Shell"),
            ("asm", "Assembly language"),
            ("tex", "LaTeX"),
        ] {
            let matches = filter_languages(q);
            assert_eq!(matches.first().copied(), Some(want), "query {q:?} got {matches:?}");
        }
    }
}
