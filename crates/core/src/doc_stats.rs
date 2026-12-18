use crate::model::Document;

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x2fa1f
        | 0x3040..=0x30ff | 0xac00..=0xd7af)
}

pub fn word_count(s: &str) -> usize {
    let mut n = 0;
    let mut in_word = false;
    for c in s.chars() {
        let wordy = c.is_alphanumeric() && !is_cjk(c) || (in_word && matches!(c, '\'' | '’' | '-' | '.' | '_'));
        if wordy {
            if !in_word {
                n += 1;
            }
            in_word = true;
            continue;
        }
        in_word = false;
        if c.is_whitespace() || c.is_ascii() || c == '\u{fffc}' {
            continue;
        }
        n += 1;
    }
    n
}

pub fn char_count(s: &str) -> usize {
    s.chars().filter(|c| !c.is_whitespace() && *c != '\u{fffc}').count()
}

pub fn doc_text(doc: &Document) -> String {
    format!("{}\n{}", doc.title.text, doc.plain_text())
}

pub fn created(recorded: u64, props: Option<&str>) -> u64 {
    props.and_then(|y| crate::markdown::front_matter_times(&format!("---\n{y}")).0).unwrap_or(recorded)
}

#[cfg(test)]
mod tests {
    use super::{char_count, created, word_count};

    #[test]
    fn created_prefers_the_front_matter() {
        assert_eq!(created(500, None), 500);
        assert_eq!(created(500, Some("title: x\ntags: [a]")), 500);
        assert_eq!(created(500, Some("created: 1970-01-02T00:00:00Z")), 86_400);
        assert_eq!(created(500, Some("date: 1970-01-03T00:00:00Z\ncreated: 1970-01-02T00:00:00Z")), 86_400, "created before date");
        assert_eq!(created(0, Some("date: 1970-01-03T00:00:00Z")), 2 * 86_400);
        assert_eq!(created(500, Some("created: someday")), 500);
    }

    #[test]
    fn counts_like_feishu() {
        assert_eq!(word_count("你好，世界！"), 6);
        assert_eq!(word_count("hello world 2025"), 3);
        assert_eq!(word_count("飞书 docs, v1.5 版本."), 6);
        assert_eq!(char_count("飞书 docs, v1.5"), 11);
        assert_eq!(char_count("  \n"), 0);
    }
}
