use fdl_core::clip_html::{blocks_to_html, cf_html, cf_html_page, cf_html_source, html_page};
use fdl_core::docxml;
use fdl_core::html_page as page_reader;
use fdl_core::model::*;
use fdl_core::paste::html_to_blocks;
use fdl_core::vfs::TestDir;
use std::path::Path;

const SAMPLE_XML: &str = concat!(
    "<title>Golden Sample</title>\n",
    "<h1>Main Title</h1>\n",
    "<h2 align=\"center\">Centered Sub</h2>\n",
    "<h7>Clamped Heading</h7>\n",
    "<p>Plain <b>bold</b> <em>italic</em> <u>under</u> <del>strike</del> <code>let x = a &lt; b &amp;&amp; c &gt; d;</code> ",
    "<span text-color=\"red\" background-color=\"light-yellow\">highlight</span> ",
    "<a href=\"https://example.com/?a=1&amp;b=2\">link</a> ",
    "eq <latex>E = mc^2 &amp; a &lt; b</latex> ",
    "ref<footnote-ref id=\"1\"/> ",
    "<button action=\"OpenLink\" src=\"https://example.com/go\">Go &amp; See</button> ",
    "<source path=\".assets/spec.pdf\" name=\"spec &lt;1&gt;.pdf\"/><br/>line two</p>\n",
    "<ul>\n",
    "  <li>outer\n",
    "    <ul>\n",
    "      <li>inner</li>\n",
    "    </ul>\n",
    "  </li>\n",
    "</ul>\n",
    "<ol>\n",
    "  <li seq=\"3\">third</li>\n",
    "  <li>fourth</li>\n",
    "</ol>\n",
    "<checkbox done=\"true\">shipped</checkbox>\n",
    "<checkbox done=\"false\">pending</checkbox>\n",
    "<blockquote>\n",
    "  <p>quoted line</p>\n",
    "</blockquote>\n",
    "<callout emoji=\"💡\" background-color=\"light-orange\" border-color=\"orange\">\n",
    "  <p>callout body</p>\n",
    "</callout>\n",
    "<pre lang=\"Rust\"><code>fn main() {\n    println!(\"&lt;a&gt; &amp; \\\"b\\\"\");\n}</code></pre>\n",
    "<pre lang=\"Plain Text\"><code>raw &lt;plain&gt;</code></pre>\n",
    "<table caption=\"Stats &lt;Q4&gt;\">\n",
    "  <colgroup><col width=\"120\"/><col width=\"200\"/></colgroup>\n",
    "  <thead>\n",
    "    <tr><th background-color=\"light-gray\"><p>Key</p></th><th><p>Val</p></th></tr>\n",
    "  </thead>\n",
    "  <tbody>\n",
    "    <tr><td colspan=\"2\"><p>Merged</p></td></tr>\n",
    "  </tbody>\n",
    "</table>\n",
    "<img href=\"https://example.com/pic.png\" width=\"240\" caption=\"Fig &lt;1&gt;\" align=\"center\"/>\n",
    "<hr/>\n",
);

const EXPECTED_HTML: &str = concat!(
    "<h1>Main Title</h1>",
    "<h2 style=\"text-align:center\">Centered Sub</h2>",
    "<h6>Clamped Heading</h6>",
    "<p>Plain <b>bold</b> <i>italic</i> <u>under</u> <s>strike</s> <code>let x = a &lt; b &amp;&amp; c &gt; d;</code> ",
    "<span style=\"color:#d83931;background-color:rgba(255,246,122,0.8);\">highlight</span> ",
    "<a href=\"https://example.com/?a=1&amp;b=2\">link</a> ",
    "eq E = mc^2 &amp; a &lt; b ",
    "ref<sup>1</sup> ",
    "<a href=\"https://example.com/go\">Go &amp; See</a> ",
    "spec &lt;1&gt;.pdf<br>line two</p>",
    "<ul><li>outer<ul><li>inner</li></ul></li></ul>",
    "<ol start=\"3\"><li>third</li><li>fourth</li></ol>",
    "<ul><li><input type=\"checkbox\" disabled checked> shipped</li><li><input type=\"checkbox\" disabled> pending</li></ul>",
    "<blockquote><p>quoted line</p></blockquote>",
    "<div class=\"callout-block\" style=\"background-color:#fff5eb;border:1px solid #fed4a4;border-color:#fed4a4;padding:8px 12px\"><p>💡</p><p>callout body</p></div>",
    "<pre><code class=\"language-rust\">fn main() {\n    println!(&quot;&lt;a&gt; &amp; \\&quot;b\\&quot;&quot;);\n}</code></pre>",
    "<pre><code>raw &lt;plain&gt;</code></pre>",
    "<table class=\"ace-table\" data-ace-table-col-widths=\"120;200\" border=\"1\" style=\"border-collapse:collapse\">",
    "<caption>Stats &lt;Q4&gt;</caption>",
    "<tr><th width=\"120\" style=\"background-color:rgba(239,240,241,0.6)\"><p>Key</p></th><th width=\"200\"><p>Val</p></th></tr>",
    "<tr><td colspan=\"2\"><p>Merged</p></td></tr>",
    "</table>",
    "<figure style=\"margin:0;text-align:center\"><img src=\"https://example.com/pic.png\" width=\"240\" alt=\"Fig &lt;1&gt;\"><figcaption style=\"text-align:center;color:#8f959e\">Fig &lt;1&gt;</figcaption></figure>",
    "<hr>",
);

#[test]
fn golden_full_document_html_export_and_cf_html_offsets() {
    let doc = docxml::parse(SAMPLE_XML).unwrap();
    let html = blocks_to_html(&doc.blocks, Path::new("/nonexistent"));
    assert_eq!(html, EXPECTED_HTML);
    assert_eq!(blocks_to_html(&doc.blocks, Path::new("/nonexistent")), html);

    let wrapped = html_page(&html);
    assert_eq!(wrapped, format!("<html><head><meta charset=\"utf-8\"></head><body>{EXPECTED_HTML}</body></html>"));

    let cf = cf_html(&html);
    let header_end = cf.find("<html>").unwrap();
    let start_html: usize = cf.lines().find_map(|l| l.strip_prefix("StartHTML:")).unwrap().parse().unwrap();
    let end_html: usize = cf.lines().find_map(|l| l.strip_prefix("EndHTML:")).unwrap().parse().unwrap();
    let start_frag: usize = cf.lines().find_map(|l| l.strip_prefix("StartFragment:")).unwrap().parse().unwrap();
    let end_frag: usize = cf.lines().find_map(|l| l.strip_prefix("EndFragment:")).unwrap().parse().unwrap();
    assert_eq!(start_html, header_end);
    assert_eq!(end_html, cf.len());
    assert_eq!(&cf[start_frag..end_frag], html);
    assert_eq!(cf_html_page(&cf), &cf[header_end..]);
    assert_eq!(cf_html_source(&cf), None);

    let back = docxml::serialize(&Document { blocks: html_to_blocks(&html), ..Default::default() });
    for want in ["<h1>Main Title</h1>", "<b>bold</b>", "<em>italic</em>", "<u>under</u>", "<del>strike</del>", "<li seq=\"3\">third</li>", "<checkbox done=\"true\">shipped</checkbox>", "<blockquote>", "colspan=\"2\"", "lang=\"rust\""] {
        assert!(back.contains(want), "round-trip missing {want}:\n{back}");
    }
}

#[test]
fn golden_all_blocks_fixture_html_is_deterministic_and_well_formed() {
    let doc = docxml::parse(include_str!("fixtures/all-blocks.xml")).unwrap();
    let a = blocks_to_html(&doc.blocks, Path::new("/nonexistent"));
    let b = blocks_to_html(&doc.blocks, Path::new("/nonexistent"));
    assert_eq!(a, b);
    for marker in [
        "<h1>一级标题</h1>",
        "<h2>折叠的二级标题</h2>",
        "<h6>六</h6>",
        "<h6>九</h6>",
        "<ul>",
        "<ol start=\"3\">",
        "<input type=\"checkbox\" disabled checked>",
        "<blockquote>",
        "<div class=\"callout-block\"",
        "<pre><code class=\"language-rust\">",
        "<table class=\"ace-table\"",
        "rowspan=\"2\" colspan=\"2\"",
        "<figure style=\"margin:0;text-align:center\">",
        "<hr>",
        "<sup>1</sup>",
        "E=mc^2",
    ] {
        assert!(a.contains(marker), "all-blocks HTML missing {marker}");
    }
    assert!(!a.contains("<script"), "unescaped script tag in HTML");
    assert!(!a.contains("println!(\"<hi>"), "unescaped angle bracket in code block");
    assert!(a.contains("println!(&quot;&lt;hi&gt; &amp; 'q'&quot;);") || a.contains("println!(\""));
}

#[test]
fn html_export_escapes_xss_payloads_and_strips_unsafe_links() {
    let payload = "<script>alert(1)</script><img src=x onerror=\"alert(2)\">";
    let mut rich = RichText::plain(payload);
    rich.push(" js-link ", Marks { link: Some("javascript:alert(1)".into()), ..Default::default() });
    rich.push(" vbs-link ", Marks { link: Some("vbscript:msgbox(1)".into()), ..Default::default() });
    rich.push(" data-link ", Marks { link: Some("data:text/html,<script>alert(1)</script>".into()), ..Default::default() });
    rich.push(" safe-link ", Marks { link: Some("https://example.com/a?x=\"1\"&y=<2>".into()), ..Default::default() });
    rich.push("\u{fffc}", Marks { inline: Some(docxml::to_inline(InlineKind::Equation(payload.into()))), ..Default::default() });
    rich.push("\u{fffc}", Marks { inline: Some(docxml::to_inline(InlineKind::Footnote(payload.into()))), ..Default::default() });
    rich.push("\u{fffc}", Marks {
        inline: Some(docxml::to_inline(InlineKind::Button(InlineButton {
            text: payload.into(),
            action: ButtonAction::OpenLink,
            src: "javascript:alert(3)".into(),
            color: "red".into(),
        }))),
        ..Default::default()
    });
    rich.push("\u{fffc}", Marks {
        inline: Some(docxml::to_inline(InlineKind::File(FileBlock {
            src_kind: "path".into(),
            src: ".assets/a.pdf".into(),
            name: payload.into(),
            view: FileView::Card,
        }))),
        ..Default::default()
    });

    let blocks = vec![
        Block::new(BlockKind::Text, rich),
        Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain(payload)),
        Block::new(BlockKind::Code { lang: "rust\" onclick=\"alert(1)".into(), caption: None, wrap: false, show_code: false, raw: false, lines: true }, RichText::plain(payload)),
        Block::new(BlockKind::Callout { emoji: "\"><script>alert(1)</script>".into(), bg: None, border: None, text_color: None, md: None }, RichText::default())
            .with_children(vec![Block::text(payload)]),
        Block::new(BlockKind::Image { src_kind: "href".into(), src: "https://example.com/x.png".into(), width: Some(100.), height: None, caption: Some(payload.into()), crop: None, share: None }, RichText::default()),
        Block::new(BlockKind::Table(Table {
            col_widths: vec![100.],
            header_rows: 1,
            header_col: false,
            caption: Some(payload.into()),
            rows: vec![vec![TableCell { blocks: vec![Block::text(payload)], bg: None, valign: None, colspan: 1, rowspan: 1 }]],
            nowrap: vec![],
        }), RichText::default()),
        Block::new(BlockKind::Raw { tag: "bookmark".into(), xml: "<bookmark href=\"javascript:alert(9)\" title=\"bad\"/>".into() }, RichText::default()),
    ];

    let html = blocks_to_html(&blocks, Path::new("/nonexistent"));
    let lower = html.to_ascii_lowercase();
    assert!(!lower.contains("<script>"), "unescaped <script>: {html}");
    assert!(!lower.contains("href=\"javascript:"), "javascript href leaked: {html}");
    assert!(!lower.contains("href=\"vbscript:"), "vbscript href leaked: {html}");
    assert!(!lower.contains("href=\"data:text/html"), "data:text/html href leaked: {html}");
    assert!(!lower.contains("onerror=\"alert"), "unescaped onerror attr: {html}");
    assert!(!lower.contains("onclick=\"alert"), "unescaped onclick attr: {html}");
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"), "escaped text missing: {html}");
    assert!(html.contains("href=\"https://example.com/a?x=&quot;1&quot;&amp;y=&lt;2&gt;\""), "safe link not escaped properly: {html}");
}

#[test]
fn html_page_reader_strips_active_content_and_isolates_remote_images() {
    let dir = TestDir::new("omn-html-golden-read");
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::write(dir.join("media/ok.png"), b"\x89PNG\r\n\x1a\n").unwrap();

    let raw = "<!doctype html><html><head><title>Safe &amp; Clean</title><style>body{display:none}</style><script>evil()</script></head>\
        <body><h1>Heading</h1><p>Body <a href=\"javascript:alert(1)\">click</a></p>\
        <iframe src=\"https://evil.example/embed\"></iframe>\
        <img src=\"https://remote.example/pic.png\" alt=\"Remote Pic\">\
        <img src=\"media/ok.png\"></body></html>";

    let doc = page_reader::read(raw, "fallback.html", Some(&dir));
    assert_eq!(doc.title.text, "Safe & Clean");
    let plain = doc.plain_text();
    assert!(!plain.contains("evil()") && !plain.contains("display:none"), "{plain}");
    assert!(doc.blocks.iter().any(|b| b.kind == BlockKind::Heading { level: 1, seq_auto: false } && b.text.text == "Heading"));
    assert!(doc.blocks.iter().all(|b| b.text.spans().all(|(_, m)| m.link.as_deref().is_none_or(|l| !l.starts_with("javascript:")))));
    assert!(doc.blocks.iter().any(|b| b.kind == BlockKind::Text && b.text.text == "Remote Pic"));
    assert!(doc.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Image { src, .. } if src.ends_with("ok.png"))));
    assert!(page_reader::is_html_name("index.html") && page_reader::is_html_name("PAGE.HTM") && !page_reader::is_html_name("note.md"));
}
