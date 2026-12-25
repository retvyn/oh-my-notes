use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

fn main() {
    let xiaolai = std::env::var_os("CARGO_FEATURE_EMBED_XIAOLAI").is_some();
    let skip: Vec<&str> = SKIP.iter().copied().chain((!xiaolai).then_some("fonts/excalidraw/Xiaolai-Regular.ttf.zlib")).collect();
    embed("assets", "assets.rs", &skip);
    build_l10n();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") { windows_resources(); }
}

fn windows_resources() {
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let icon = root.join("assets/branding/app-icon.ico").to_string_lossy().replace('\\', "/");
    println!("cargo:rerun-if-changed={}", root.join("assets/branding/app-icon.ico").display());
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut numbers: Vec<&str> = version.split('-').next().unwrap_or(&version).split('.').collect();
    numbers.resize(4, "0");
    let numbers = numbers.join(",");
    let rc = format!(r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Oh My Notes\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "ProductName", "Oh My Notes\0"
      VALUE "ProductVersion", "{version}\0"
      VALUE "OriginalFilename", "oh_my_notes.exe\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#);
    let source = out.join("oh-my-notes.rc");
    let resource = out.join("oh-my-notes.res");
    std::fs::write(&source, rc).unwrap();
    let status = std::process::Command::new("rc.exe").arg("/nologo").arg("/fo").arg(&resource).arg(&source).status().expect("Windows SDK rc.exe is required; build from a Visual Studio developer shell");
    assert!(status.success(), "Windows resource compilation failed");
    println!("cargo:rustc-link-arg-bin=oh_my_notes={}", resource.display());
}

const SKIP: &[&str] = &["branding/app-icon-dev.png", "branding/app-icon.png", "branding/app-icon.ico", "branding/meadow-bg.png", "branding/readme-backdrop.webp", "themes/"];

fn embed(source: &str, output: &str, skip: &[&str]) {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join(source);
    let mut files = vec![];
    collect(&root, &root, &mut files);
    let matches = |list: &[&str], rel: &str| list.iter().any(|s| if s.ends_with('/') { rel.starts_with(s) } else { rel == *s });
    files.retain(|(rel, _)| !matches(skip, rel));
    files.sort();
    let mut out = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (rel, abs) in files {
        println!("cargo:rerun-if-changed={abs}");
        writeln!(out, "    ({rel:?}, include_bytes!({abs:?})),").unwrap();
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").unwrap()).join(output);
    std::fs::write(dest, out).unwrap();
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(root, &p, out);
        } else {
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.push((rel, p.to_string_lossy().into_owned()));
        }
    }
}

fn build_l10n() {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).to_path_buf();
    let out_dir = Path::new(&std::env::var("OUT_DIR").unwrap()).to_path_buf();
    println!("cargo:rerun-if-changed=src/l10n/strings.tsv");
    let text = std::fs::read_to_string(root.join("src/l10n/strings.tsv")).unwrap();
    let mut lines = text.lines();
    let header = lines.next().expect("src/l10n/strings.tsv is empty");
    assert_eq!(header, "zh\tzh_tw\tja\tko\tfr\tes\tar\ttr\tvi", "unexpected src/l10n/strings.tsv header");

    let mut pool = Vec::<u8>::new();
    let mut intern = HashMap::<String, u32>::new();
    let mut pack = |s: &str| -> u32 {
        if s.is_empty() { return 0; }
        if let Some(&v) = intern.get(s) { return v; }
        let off = pool.len();
        let len = s.len();
        assert!(len < 2048, "l10n string exceeds 2047 bytes: {len}");
        assert!(off < (1 << 21), "l10n pool exceeds 2 MiB: {off}");
        pool.extend_from_slice(s.as_bytes());
        let packed = ((off as u32) << 11) | (len as u32);
        intern.insert(s.to_owned(), packed);
        packed
    };

    let mut keys = Vec::<u32>::new();
    let mut key_bytes = Vec::<Vec<u8>>::new();
    let mut vals = Vec::<[u32; 8]>::new();
    let mut templates = Vec::<u16>::new();
    let mut seen = HashSet::<String>::new();

    for (idx, line) in lines.enumerate() {
        if line.is_empty() { continue; }
        let mut fields = line.split('\t');
        let raw_zh = fields.next().expect("missing zh column");
        let zh = unescape_tsv(raw_zh);
        assert!(!zh.is_empty(), "empty zh key at strings.tsv line {}", idx + 2);
        assert!(seen.insert(zh.clone()), "duplicate zh key at strings.tsv line {}: {zh:?}", idx + 2);
        let row_idx = keys.len();
        assert!(row_idx < u16::MAX as usize, "l10n table exceeds 65534 rows");
        if zh.contains('{') { templates.push(row_idx as u16); }
        keys.push(pack(&zh));
        key_bytes.push(zh.into_bytes());
        let mut row = [0u32; 8];
        for slot in &mut row {
            let raw = fields.next().unwrap_or_else(|| panic!("expected 9 columns at strings.tsv line {}", idx + 2));
            if !raw.is_empty() {
                let decoded = unescape_tsv(raw);
                *slot = pack(&decoded);
            }
        }
        assert!(fields.next().is_none(), "extra columns at strings.tsv line {}", idx + 2);
        vals.push(row);
    }

    let buckets_len = (keys.len() * 2).next_power_of_two().max(8192);
    let mask = buckets_len - 1;
    let mut buckets = vec![u16::MAX; buckets_len];
    for (row_idx, bytes) in key_bytes.iter().enumerate() {
        let mut slot = (fnv1a(bytes) as usize) & mask;
        while buckets[slot] != u16::MAX {
            slot = (slot + 1) & mask;
        }
        buckets[slot] = row_idx as u16;
    }

    std::fs::write(out_dir.join("l10n_pool.bin"), &pool).unwrap();

    let mut code = String::with_capacity(256 * 1024);
    code.push_str("static POOL: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/l10n_pool.bin\"));\n");
    writeln!(code, "static BUCKETS: [u16; {}] = [", buckets.len()).unwrap();
    for chunk in buckets.chunks(32) {
        for &b in chunk { write!(code, "{b},").unwrap(); }
        code.push('\n');
    }
    code.push_str("];\n");
    writeln!(code, "static KEYS: [u32; {}] = [", keys.len()).unwrap();
    for chunk in keys.chunks(16) {
        for &k in chunk { write!(code, "{k},").unwrap(); }
        code.push('\n');
    }
    code.push_str("];\n");
    writeln!(code, "static VALS: [[u32; 8]; {}] = [", vals.len()).unwrap();
    for row in &vals {
        writeln!(code, "[{},{},{},{},{},{},{},{}],", row[0], row[1], row[2], row[3], row[4], row[5], row[6], row[7]).unwrap();
    }
    code.push_str("];\n");
    code.push_str("static TEMPLATES: &[u16] = &[\n");
    for chunk in templates.chunks(32) {
        for &t in chunk { write!(code, "{t},").unwrap(); }
        code.push('\n');
    }
    code.push_str("];\n");
    std::fs::write(out_dir.join("l10n_table.rs"), code).unwrap();
}

fn unescape_tsv(s: &str) -> String {
    if !s.contains('\\') { return s.to_owned(); }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next().expect("dangling backslash in strings.tsv") {
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            other => panic!("unsupported escape \\{other} in strings.tsv"),
        }
    }
    out
}

const fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h
}
