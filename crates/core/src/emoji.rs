pub const TSV: &str = include_str!("emoji.tsv");

pub fn by_id(id: &str) -> Option<&'static str> {
    TSV.lines().find_map(|l| {
        let mut f = l.split('\t').skip(1);
        (f.next()? == id).then(|| f.next()).flatten()
    })
}

pub fn is_emoji(s: &str) -> bool {
    static SET: std::sync::LazyLock<std::collections::HashSet<&'static str>> =
        std::sync::LazyLock::new(|| TSV.lines().filter_map(|l| l.split('\t').nth(2)).collect());
    SET.contains(s)
}
