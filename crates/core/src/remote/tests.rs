use super::safe_path;

#[test]
fn unsafe_paths_are_not_written() {
    for p in ["a.xml", "方案/方案.xml", ".assets/x.png", ".ohmynote/meta/d.json", "CON_.md", "console.md", "COM0.md"] { assert!(safe_path(p), "{p}") }
    for p in ["", "/etc/passwd", "../x.xml", "a/../../x", "a//b", "./a", "a\\b.xml", "c:x.xml", "a?.md", "trail. /x.md", "x.md.", "CON", "CON.md", "CON .txt", "NUL.xml", "a/nul .md", "aux.md", "a/PRN.txt", "PRN..txt", "COM1.md", "COM1 .xml", "LPT9"] { assert!(!safe_path(p), "{p}") }
}
