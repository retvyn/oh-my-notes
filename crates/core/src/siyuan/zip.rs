use std::io::Cursor;
use std::path::{Component, Path, PathBuf};

pub fn files(zip: &[u8]) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let mut arc = crate::zip_io::ZipArchive::open(Cursor::new(zip), zip.len() as u64).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(arc.entries.len());
    for entry in arc.entries.clone() {
        if entry.is_dir || entry.is_symlink { continue }
        let name = entry.name.replace('\\', "/");
        if name.ends_with('/') { continue }
        let rel = PathBuf::from(&name);
        if !rel.components().all(|c| matches!(c, Component::Normal(_))) { continue }
        let bytes = arc.read_entry_bytes(&entry, 512 * 1024 * 1024).map_err(|e| e.to_string())?;
        out.push((rel, bytes));
    }
    Ok(out)
}

pub fn unpack(zip: &[u8], dir: &Path) -> anyhow::Result<()> {
    for (rel, bytes) in files(zip).map_err(anyhow::Error::msg)? {
        let to = dir.join(rel);
        if let Some(p) = to.parent() { crate::vfs::create_dir_all(p)?; }
        crate::vfs::write(to, bytes)?;
    }
    Ok(())
}

pub fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
    crate::zip_io::pack_bytes(|z| {
        for (name, data) in files {
            z.add_bytes(name, data, 0)?;
        }
        Ok(())
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_packed_zip_unpacks_to_the_same_files_and_skips_escapes() {
        let zip = super::pack(&[("笔记本/a.sy", b"{\"x\":1}"), ("笔记本/assets/b.png", &[0u8; 300]), ("../evil", b"x")]);
        let got = super::files(&zip).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, std::path::PathBuf::from("笔记本/a.sy"));
        assert_eq!(got[0].1, b"{\"x\":1}");
        assert_eq!(got[1].1, vec![0u8; 300]);
        assert!(super::files(b"not a zip").is_err());
    }
}
