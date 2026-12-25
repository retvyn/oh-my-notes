use std::fmt::Write;
use std::path::Path;

fn main() {
    let xiaolai = std::env::var_os("CARGO_FEATURE_EMBED_XIAOLAI").is_some();
    let skip: Vec<&str> = SKIP.iter().copied().chain((!xiaolai).then_some("fonts/excalidraw/Xiaolai-Regular.ttf.zlib")).collect();
    embed("assets", "assets.rs", &skip);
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
