use crate::vfs::PathExt as _;
use std::path::Path;

use base64::Engine;

use crate::model::{Block, BlockKind};

const MAX_BYTES: u64 = 20 * 1024 * 1024;

pub fn absorb(blocks: &mut [Block], root: &Path) -> usize {
    let mut n = 0;
    for b in blocks.iter_mut() {
        n += absorb(&mut b.children, root);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                n += absorb(&mut cell.blocks, root);
            }
        }
        let BlockKind::Image { src_kind, src, .. } = &mut b.kind else { continue };
        let Some((bytes, ext)) = inline_image(src) else { continue };
        let stem = format!("b64-{}", hash_hex(&bytes));
        let dir = crate::store::Store::assets_in(root);
        if crate::vfs::create_dir_all(&dir).is_err() || !dir.fs_symlink_metadata().is_ok_and(|m| m.is_dir()) { continue; }
        let mut chosen = None;
        for seq in 1u32..=9_999 {
            let candidate_name = if seq == 1 { format!("{stem}.{ext}") } else { format!("{stem}-{seq}.{ext}") };
            let path = dir.join(&candidate_name);
            match path.fs_symlink_metadata() {
                Ok(m) => {
                    if !m.is_file() {
                        break;
                    }
                    if m.len() == bytes.len() as u64 && crate::vfs::read(&path).is_ok_and(|existing| existing == bytes) {
                        chosen = Some(candidate_name);
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if crate::store::write_atomic(&path, &bytes).is_ok() {
                        chosen = Some(candidate_name);
                    }
                    break;
                }
                Err(_) => break,
            }
        }
        let Some(name) = chosen else {
            continue;
        };
        *src = format!("{}/{name}", dir.file_name().unwrap_or_default().to_string_lossy());
        *src_kind = "src".into();
        n += 1;
    }
    n
}

fn inline_image(src: &str) -> Option<(Vec<u8>, &'static str)> {
    let data = src.strip_prefix("data:image/")?;
    let (head, payload) = data.split_once(',')?;
    if !head.ends_with(";base64") {
        return None;
    }
    let mime = head.trim_end_matches(";base64");
    let payload = payload.trim();
    if payload.len() as u64 / 4 * 3 > MAX_BYTES {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(payload).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let ext = sniff(&bytes).or(match mime {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/bmp" => Some("bmp"),
        _ => None,
    })?;
    Some((bytes, ext))
}

pub(crate) fn sniff(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        [b'B', b'M', ..] => Some("bmp"),
        _ => None,
    }
}

pub fn image_mime(b: &[u8]) -> Option<&'static str> {
    Some(match sniff(b)? { "png" => "image/png", "jpg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", _ => "image/bmp" })
}

fn hash_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(32);
    for b in &digest[..16] {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(payload: &[u8]) -> String {
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(payload))
    }

    fn image_block(src: &str) -> Block {
        Block::new(
            BlockKind::Image { src_kind: "src".into(), src: src.into(), width: None, height: None, caption: None, crop: None, share: None },
            Default::default(),
        )
    }

    fn src_of(b: &Block) -> &str {
        match &b.kind {
            BlockKind::Image { src, .. } => src,
            _ => "",
        }
    }

    #[test]
    fn inline_images_become_assets_once() {
        let root = crate::vfs::TestDir::new("omn-b64");
        let bytes = b"\x89PNG\r\n\x1a\npayload";
        let mut blocks = vec![image_block(&png(bytes))];

        assert_eq!(absorb(&mut blocks, &root), 1);
        let src = src_of(&blocks[0]).to_string();
        assert!(src.starts_with(".assets/b64-") && src.ends_with(".png"), "{src}");
        assert_eq!(crate::vfs::read(root.join(&src)).unwrap(), bytes);

        let mut again = vec![image_block(&png(bytes))];
        assert_eq!(absorb(&mut again, &root), 1);
        assert_eq!(src_of(&again[0]), src);
        assert_eq!(crate::vfs::read_dir(root.join(".assets")).unwrap().count(), 1);
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_is_not_a_picture_stays_inline() {
        let root = crate::vfs::TestDir::new("omn-b64");
        crate::vfs::create_dir_all(root.join("assets")).unwrap();
        let cases = [
            "data:image/svg+xml;base64,PHN2Zz4=".to_string(),
            "data:image/png;base64,<not base64>".to_string(),
            "data:image/png;base64,aGVsbG8=".to_string(),
            "data:image/png,notbase64".to_string(),
            "https://example.com/a.png".to_string(),
            "assets/pasted.png".to_string(),
        ];
        let mut blocks: Vec<Block> = cases.iter().map(|c| image_block(c)).collect();
        assert_eq!(absorb(&mut blocks, &root), 0);
        for (b, c) in blocks.iter().zip(&cases) {
            assert_eq!(src_of(b), c);
        }
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_in_the_asset_folder_are_not_written_through() {
        let tmp = crate::vfs::TestDir::new("omn-b64");
        let (root, outside) = (tmp.join("lib"), tmp.join("outside"));
        crate::vfs::create_dir_all(&root).unwrap();
        crate::vfs::create_dir_all(&outside).unwrap();
        let bytes = b"\x89PNG\r\n\x1a\nlinked";
        std::os::unix::fs::symlink(&outside, root.join(".assets")).unwrap();
        let mut blocks = vec![image_block(&png(bytes))];
        assert_eq!(absorb(&mut blocks, &root), 0);
        assert!(src_of(&blocks[0]).starts_with("data:"), "left inline");
        assert_eq!(crate::vfs::read_dir(&outside).unwrap().count(), 0, "nothing written elsewhere");
        crate::vfs::remove_file(root.join(".assets")).unwrap();
        crate::vfs::create_dir_all(root.join(".assets")).unwrap();
        let name = format!("b64-{}.png", hash_hex(bytes));
        std::os::unix::fs::symlink(outside.join("planted.png"), root.join(".assets").join(&name)).unwrap();
        assert_eq!(absorb(&mut blocks, &root), 0);
        assert!(!outside.join("planted.png").fs_exists(), "not written through the link");
        crate::vfs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn mismatched_existing_file_gets_collision_suffix_instead_of_discarding_bytes() {
        let root = crate::vfs::TestDir::new("omn-b64-collision");
        let bytes = b"\x89PNG\r\n\x1a\nreal-image-bytes";
        let stem = format!("b64-{}", hash_hex(bytes));
        assert_eq!(stem.len(), 4 + 32);
        let assets = root.join(".assets");
        crate::vfs::create_dir_all(&assets).unwrap();
        let occupied = assets.join(format!("{stem}.png"));
        crate::vfs::write(&occupied, b"\x89PNG\r\n\x1a\ndifferent-bytes").unwrap();

        let mut blocks = vec![image_block(&png(bytes))];
        assert_eq!(absorb(&mut blocks, &root), 1);
        let expected_src = format!(".assets/{stem}-2.png");
        assert_eq!(src_of(&blocks[0]), expected_src);
        assert_eq!(crate::vfs::read(&occupied).unwrap(), b"\x89PNG\r\n\x1a\ndifferent-bytes");
        assert_eq!(crate::vfs::read(root.join(&expected_src)).unwrap(), bytes);

        let mut again = vec![image_block(&png(bytes))];
        assert_eq!(absorb(&mut again, &root), 1);
        assert_eq!(src_of(&again[0]), expected_src);
        assert_eq!(crate::vfs::read_dir(&assets).unwrap().count(), 2);
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn images_inside_a_table_are_absorbed() {
        let root = crate::vfs::TestDir::new("omn-b64");
        crate::vfs::create_dir_all(root.join("assets")).unwrap();
        let mut cell = crate::model::TableCell::empty();
        cell.blocks = vec![image_block(&png(b"\x89PNG\r\n\x1a\nin a cell"))];
        let table = crate::model::Table { col_widths: vec![100.], header_rows: 0, header_col: false, caption: None, rows: vec![vec![cell]], nowrap: vec![] };
        let mut blocks = vec![Block::new(BlockKind::Table(table), Default::default())];
        assert_eq!(absorb(&mut blocks, &root), 1);
        crate::vfs::remove_dir_all(&root).unwrap();
    }
}
