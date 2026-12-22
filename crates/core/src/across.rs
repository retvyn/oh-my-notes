use super::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Place { Before(Option<String>), At(u64, Option<u64>) }

#[cfg(test)]
thread_local! {
    static OTHER_DISK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DIE_AT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

fn die_at(_step: u8) -> Result<()> {
    #[cfg(test)]
    match DIE_AT.with(|d| d.get()) {
        n if n == _step => panic!("died at step {_step}"),
        n if n == _step + 10 => anyhow::bail!("failed at step {_step}"),
        _ => {}
    }
    Ok(())
}

fn other_disk(e: &std::io::Error) -> bool {
    #[cfg(unix)]
    if e.raw_os_error() == Some(18) { return true; }
    #[cfg(windows)]
    if e.raw_os_error() == Some(17) { return true; }
    e.kind() == std::io::ErrorKind::CrossesDevices
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    if from.fs_is_dir() {
        crate::vfs::create_dir_all(to)?;
        for e in crate::vfs::read_dir(from)? { let e = e?; copy_tree(&e.path(), &to.join(e.file_name()))?; }
    } else {
        crate::vfs::copy(from, to)?;
        crate::vfs::OpenOptions::new().write(true).open(to).and_then(|f| crate::vfs::sync_all(&f))?;
    }
    Ok(())
}

fn written_like(href: &str, mut path: String) -> String {
    let at = href.find(['#', '?']).unwrap_or(href.len());
    if href[..at].contains('%') { path = path.replace('%', "%25").replace(' ', "%20").replace('(', "%28").replace(')', "%29"); }
    path.push_str(&href[at..]);
    path
}

fn remove_tree(p: &Path) -> std::io::Result<()> { if p.fs_is_dir() { crate::vfs::remove_dir_all(p) } else { crate::vfs::remove_file(p) } }

impl Store {
    fn moving_dir(&self) -> PathBuf { self.internal().join("moving") }

    fn clear_moving(&self) {
        let Ok(list) = crate::vfs::read_dir(self.moving_dir()) else { return };
        for e in list.flatten() { let _ = remove_tree(&e.path()); }
    }

    fn copy_asset(&self, from: &Path, made: &mut HashMap<PathBuf, PathBuf>) -> Option<PathBuf> {
        if let Some(p) = made.get(from) { return Some(p.clone()); }
        let bytes = crate::vfs::read(from).ok()?;
        let dir = Self::assets_in(&self.top_dir);
        crate::vfs::create_dir_all(&dir).ok()?;
        let name = from.file_name()?.to_string_lossy().into_owned();
        let mut to = dir.join(&name);
        if to.fs_exists() && crate::vfs::read(&to).ok().as_deref() != Some(bytes.as_slice()) {
            let ext = Path::new(&name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            to = dir.join(format!("{}{ext}", uuid::Uuid::new_v4()));
        }
        if !to.fs_exists() { write_atomic(&to, &bytes).ok()?; }
        made.insert(from.to_path_buf(), to.clone());
        Some(to)
    }

    pub fn move_across(&mut self, to: &mut Store, id: &str, parent: Option<&str>, place: Place) -> Result<()> {
        anyhow::ensure!(self.top_dir != to.top_dir, "已在这个文件夹里");
        let (_a, _b) = if self.top_dir < to.top_dir { let a = self.begin_write()?; (a, to.begin_write()?) } else { let b = to.begin_write()?; (self.begin_write()?, b) };
        anyhow::ensure!(!self.flat && !to.flat, "旧格式的文档库没有真实文件夹");
        anyhow::ensure!(self.index_has(id), "文档或文件夹不存在");
        self.ensure_can_delete(id)?;
        self.ensure_crypto_subtree_unlocked(id)?;
        let m = self.index[id].clone();
        anyhow::ensure!(!m.local(), "单独打开的文件只能复制进文件夹");
        to.validate_folder(None, parent)?;
        to.ensure_open_folder(parent)?;
        if let Some((_, fid)) = to.enclosing_vault_for_parent(parent) {
            let unlocked = to.keys.with(|c| c.is_unlocked(&crate::doc_crypto::KeyScope::Folder(fid.clone())));
            if !unlocked {
                return Err(crate::doc_crypto::CryptoError::Locked(fid).into());
            }
            anyhow::bail!("不能跨空间或跨加密文件夹边界移动加密内容，请先取消加密后再移动");
        }
        if self.has_encrypted_in_subtree(id) || self.enclosing_vault(id).is_some() {
            anyhow::bail!("不能跨空间或跨加密文件夹边界移动加密内容，请先取消加密后再移动");
        }
        if let Place::Before(Some(anchor)) = &place {
            anyhow::ensure!(to.index.get(anchor).is_some_and(|m| m.parent.as_deref() == parent) && to.index_has(anchor), "目标位置已改变，请重试");
        }
        let (here, there) = (crate::top_folders::plain(self.abs(parent_rel(&m.rel)).fs_canonicalize().unwrap_or_default()), crate::top_folders::plain(to.abs(&parent.and_then(|p| to.index.get(p)).map(|p| p.rel.clone()).unwrap_or_default()).fs_canonicalize().unwrap_or_default()));
        anyhow::ensure!(here != there || here.as_os_str().is_empty(), "已在这个文件夹里");
        anyhow::ensure!(m.folder.is_none() || !there.starts_with(here.join(base_name(&m.rel))), "不能移动到自身或后代文件夹中");
        self.clear_moving();
        to.clear_moving();
        let prefix = format!("{}/", m.rel);
        let ids: Vec<String> = self.index.iter().filter(|(k, c)| *k == id || (m.folder.is_some() && !c.local() && c.rel.starts_with(&prefix))).map(|(k, _)| k.clone()).collect();
        anyhow::ensure!(ids.iter().all(|k| !to.index.contains_key(k)), "目标文件夹里已有相同编号的文档");
        let rel = to.rel_for(&m, parent);
        let new_rel: HashMap<String, String> = ids.iter().map(|k| {
            let old = &self.index[k].rel;
            (k.clone(), if k == id { rel.clone() } else { format!("{rel}/{}", &old[prefix.len()..]) })
        }).collect();
        let foreign: Vec<(String, Attached)> = self.foreign.iter().filter(|(k, _)| m.folder.is_some() && k.starts_with(&prefix)).map(|(k, a)| (format!("{rel}/{}", &k[prefix.len()..]), a.clone())).collect();
        let moved = |p: &str| if p == m.rel { Some(rel.clone()) } else if m.folder.is_some() { p.strip_prefix(&prefix).map(|r| format!("{rel}/{r}")) } else { None };
        let (src_top, dst_top) = (self.top_dir.clone(), to.top_dir.clone());

        let docs: Vec<(String, String, Document)> = ids.iter().filter(|k| { let c = &self.index[*k]; c.folder.is_none() && c.kind.is_doc() })
            .filter_map(|k| { let text = crate::vfs::read_to_string(self.path(k)).ok()?; let doc = self.parse_doc(k, &text).ok()?; Some((k.clone(), text, doc)) }).collect();
        let staying: Vec<(String, String, Document)> = self.index.iter()
            .filter(|(k, c)| !new_rel.contains_key(*k) && c.folder.is_none() && !c.local() && c.kind.is_doc())
            .filter(|(k, c)| {
                let dir = parent_rel(&c.rel);
                self.parsed.get(*k).map(|p| &p.2).is_none_or(|p| p.links.iter().any(|l| new_rel.contains_key(&l.target)) || p.files.iter().any(|h| layout::link_path(dir, h).is_some_and(|t| moved(&t).is_some())))
            })
            .filter_map(|(k, _)| { let text = crate::vfs::read_to_string(self.path(k)).ok()?; let doc = self.parse_doc(k, &text).ok()?; Some((k.clone(), text, doc)) }).collect();

        let previous = to.index.clone();
        let t = now();
        for k in &ids {
            let mut c = self.index[k].clone();
            c.rel = new_rel[k].clone();
            c.modified = c.modified.max(t);
            to.index.insert(k.clone(), c);
        }
        for (k, a) in &foreign { to.foreign.insert(k.clone(), a.clone()); }
        derive_tree(&mut to.index);
        let numbers = |s: &Store| -> HashMap<String, (u64, Option<u64>)> { s.index.iter().filter(|(k, c)| c.parent.as_deref() == parent && *k != id).map(|(k, c)| (k.clone(), (c.order, c.top_order))).collect() };
        let was_numbered = numbers(to);
        match &place {
            Place::At(order, top_order) => { let c = to.index.get_mut(id).unwrap(); (c.order, c.top_order) = (*order, *top_order); }
            Place::Before(before) => {
                let mut siblings: Vec<String> = to.index.iter().filter(|(k, c)| c.parent.as_deref() == parent && *k != id).map(|(k, _)| k.clone()).collect();
                siblings.sort_by(|a, b| (to.index[a].place(), a).cmp(&(to.index[b].place(), b)));
                let pos = before.as_ref().and_then(|b| siblings.iter().position(|x| x == b)).unwrap_or(siblings.len());
                siblings.insert(pos, id.to_string());
                for (i, k) in siblings.iter().enumerate() {
                    let c = to.index.get_mut(k).unwrap();
                    if parent.is_none() { c.top_order = Some(i as u64 + 1); } else { c.order = i as u64 + 1; c.top_order = None; }
                }
            }
        }
        let mut assets: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut written: Vec<(String, String)> = vec![];
        for (k, text, mut doc) in docs {
            let (was, now_dir) = (parent_rel(&self.index[&k].rel).to_string(), parent_rel(&new_rel[&k]).to_string());
            let mut changed = doc.map_links(&mut |h| {
                let target = layout::link_path(&was, h)?;
                if moved(&target).is_some() { return layout::rebase_link(&was, &now_dir, h, &moved); }
                crate::paths::portable(&src_top.join(&target), &dst_top.join(&now_dir)).map(|p| written_like(h, p)).filter(|n| n != h)
            });
            let markdown = self.is_markdown(&k);
            doc.map_sources(|src| {
                let at = Path::new(src);
                if !at.fs_is_absolute() { return None }
                let rel = crate::paths::portable_in(at, &src_top)?;
                let new = match moved(&rel) { Some(r) => { changed |= !markdown && r != rel; dst_top.join(r) } None => { changed = true; to.copy_asset(at, &mut assets)? } };
                Some(new.to_string_lossy().into_owned())
            });
            changed |= doc.doc_links().iter().any(|l| self.index.contains_key(&l.target));
            if !changed { continue; }
            let out = to.serialize_doc(&k, &doc, to.is_markdown(&k).then_some(text.as_str()));
            if out != text { self.keep_version(&k, &text, true); written.push((k, out)); }
        }
        let undo = |to: &mut Store| { to.index = previous.clone(); for (k, _) in &foreign { to.foreign.remove(k); } };

        let (from, dest) = (self.abs(&m.rel), to.abs(&rel));
        let token = uuid::Uuid::new_v4().to_string();
        let staged = to.moving_dir().join(&token).join(base_name(&rel));
        let mut same_disk = {
            #[cfg(test)]
            let forced = OTHER_DISK.with(|o| o.get());
            #[cfg(not(test))]
            let forced = false;
            !forced && match (crate::vfs::metadata(&from), crate::vfs::metadata(&dst_top)) {
                #[cfg(unix)]
                (Ok(a), Ok(b)) => { use std::os::unix::fs::MetadataExt; a.dev() == b.dev() }
                _ => true,
            }
        };
        let stage = |staged: &Path| -> Result<()> { crate::vfs::create_dir_all(staged.parent().unwrap())?; copy_tree(&from, staged) };
        let r = (|| -> Result<()> {
            if let Some(p) = dest.parent() { crate::vfs::create_dir_all(p)?; }
            anyhow::ensure!(dest.fs_symlink_metadata().is_err(), "已存在同名文件：{rel}");
            if !same_disk { stage(&staged)?; }
            to.save_index()
        })();
        if let Err(e) = r { undo(to); let _ = remove_tree(&to.moving_dir().join(&token)); return Err(e); }
        let arrived = die_at(1).and_then(|_| match same_disk {
            true => match crate::vfs::rename(&from, &dest) {
                Err(e) if other_disk(&e) => { same_disk = false; stage(&staged).and_then(|_| Ok(crate::vfs::rename(&staged, &dest)?)) }
                r => r.map_err(Into::into),
            },
            false => crate::vfs::rename(&staged, &dest).map_err(Into::into),
        });
        if let Err(e) = arrived {
            undo(to);
            let _ = to.save_index();
            let _ = remove_tree(&to.moving_dir().join(&token));
            return Err(e);
        }
        let _ = die_at(2);
        let _ = crate::vfs::remove_dir(to.moving_dir().join(&token));
        if let Some(dir) = dest.parent() && let Ok(f) = crate::vfs::File::open(dir) { let _ = crate::vfs::sync_all(&f); }
        for (k, out) in &written {
            if let Err(e) = write_atomic(&to.path(k), out.as_bytes()) { to.warnings.push(format!("未能更新文档中的链接（{}）：{e}", new_rel[k])); }
        }
        for (k, now) in new_rel.iter().filter(|(k, _)| crate::table::sqlite::available() && to.index.get(*k).is_some_and(|c| c.folder.is_none() && c.kind == DocKind::Table)) {
            let (was, now_dir) = (parent_rel(&self.index[k].rel).to_string(), parent_rel(now).to_string());
            let r = crate::table::sqlite::rewrite_notes(&to.abs(now), |href| {
                let target = layout::resolve(&was, href)?;
                let new = match moved(&target) { Some(r) => layout::relative(&now_dir, &r), None => crate::paths::portable(&src_top.join(&target), &dst_top.join(&now_dir))? };
                (new != href).then_some(new)
            });
            if let Err(e) = r { to.warnings.push(format!("未能更新数据库中的笔记路径（{now}）：{e}")); }
        }
        let history: Vec<&String> = ids.iter().filter(|k| copy_history(&self.history_base(), &to.history_base(), k)).collect();

        let gone: HashMap<String, Meta> = ids.iter().filter_map(|k| Some((k.clone(), self.index.remove(k)?))).collect();
        self.foreign.retain(|k, _| m.folder.is_none() || !k.starts_with(&prefix));
        self.keep_emptied(m.parent.clone());
        for k in &ids { self.parsed.remove(k); self.loaded.borrow_mut().remove(k); }
        if !same_disk {
            let out = self.moving_dir().join(&token);
            let away = crate::vfs::create_dir_all(&out).and_then(|_| crate::vfs::rename(&from, out.join(base_name(&m.rel))));
            match away {
                Ok(()) => { let _ = crate::vfs::remove_dir_all(&out); }
                Err(e) => self.warnings.push(format!("已移到另一个文件夹，未能删除原来的文件（{}）：{e}", m.rel)),
            }
        }
        for (k, text, mut doc) in staying {
            if self.is_locked(&k) { continue; }
            let dir = parent_rel(&self.index[&k].rel).to_string();
            let mut changed = doc.map_links(&mut |h| {
                let target = layout::link_path(&dir, h)?;
                let r = moved(&target)?;
                crate::paths::portable(&dst_top.join(r), &src_top.join(&dir)).map(|p| written_like(h, p)).filter(|n| n != h)
            });
            doc.map_sources(|src| {
                let at = Path::new(src);
                let r = crate::paths::portable_in(at, &src_top).and_then(|rel| moved(&rel))?;
                changed = true;
                Some(dst_top.join(r).to_string_lossy().into_owned())
            });
            changed |= doc.doc_links().iter().any(|l| gone.contains_key(&l.target));
            if !changed { continue; }
            let out = self.serialize_doc(&k, &doc, self.is_markdown(&k).then_some(text.as_str()));
            if out == text { continue; }
            self.keep_version(&k, &text, true);
            match write_atomic(&self.path(&k), out.as_bytes()) {
                Ok(()) => {
                    let mut loaded = self.loaded.borrow_mut();
                    if loaded.get(&k).is_some_and(|l| *l == text) { loaded.insert(k.clone(), out); }
                    self.parsed.remove(&k);
                }
                Err(e) => self.warnings.push(format!("未能更新文档中的链接（{}）：{e}", self.index[&k].rel)),
            }
        }
        if crate::table::sqlite::available() {
            let tables: Vec<(String, String)> = self.index.iter().filter(|(_, c)| c.folder.is_none() && !c.local() && c.kind == DocKind::Table).map(|(k, c)| (k.clone(), c.rel.clone())).collect();
            for (tid, now) in tables {
                if self.is_locked(&tid) { continue; }
                let dir = parent_rel(&now).to_string();
                let r = crate::table::sqlite::rewrite_notes(&self.abs(&now), |href| {
                    let r = moved(&layout::resolve(&dir, href)?)?;
                    crate::paths::portable(&dst_top.join(r), &src_top.join(&dir)).filter(|n| n != href)
                });
                if let Err(e) = r { self.warnings.push(format!("未能更新数据库中的笔记路径（{now}）：{e}")); }
            }
        }
        if let Err(e) = self.save_index() { self.warnings.push(format!("已移到另一个文件夹，原文件夹的索引未能更新：{e}")); }
        for k in history { remove_history(&self.history_base(), k); }
        if self.file_changes.iter().any(|w| w.strong_count() > 0) || to.file_changes.iter().any(|w| w.strong_count() > 0) {
            let before = gone.get(id).and_then(|g| to.file_state(id).map(|mut s| { (s.parent, s.order, s.top_order) = (g.parent.clone(), g.order, g.top_order); s }));
            to.record_file_change(id, before);
            for (k, _) in numbers(to).into_iter().filter(|(k, n)| was_numbered.get(k) != Some(n)) {
                let (order, top_order) = was_numbered[&k];
                let before = to.file_state(&k).map(|mut s| { (s.order, s.top_order) = (order, top_order); s });
                to.record_file_change(&k, before);
            }
        }
        Ok(())
    }

    pub fn take_loaded(&self, id: &str) -> Option<String> { self.loaded.borrow_mut().remove(id) }
    pub fn give_loaded(&self, id: &str, text: Option<String>) {
        if let Some(t) = text.or_else(|| self.read_doc_text(id).ok()) { self.loaded.borrow_mut().insert(id.to_string(), t); }
    }

    pub(super) fn rel_for(&self, m: &Meta, parent: Option<&str>) -> String {
        let dir = parent.and_then(|p| self.index.get(p)).map(|p| p.rel.clone()).unwrap_or_default();
        let name = base_name(&m.rel);
        let ext = m.folder.is_none().then(|| ext_of(m));
        let stem = if ext.is_some() { stem_of(name) } else { name };
        let base = if m.folder.is_some() || m.named_by_file() { stem } else { layout::unnumbered(stem) };
        join_rel(&dir, &self.free_name(&dir, base, ext, None))
    }
}

fn copy_history(from: &Path, to: &Path, id: &str) -> bool {
    let (a, b) = (from.join("history").join(id), to.join("history").join(id));
    let Ok(list) = crate::vfs::read_dir(&a) else { return true };
    if crate::vfs::create_dir_all(&b).is_err() { return false }
    let mut whole = true;
    for e in list {
        let Ok(e) = e else { whole = false; continue };
        let dest = b.join(e.file_name());
        if !dest.fs_exists() && crate::vfs::rename(e.path(), &dest).is_err() { whole &= crate::vfs::copy(e.path(), &dest).is_ok(); }
    }
    whole
}

fn remove_history(from: &Path, id: &str) { let _ = crate::vfs::remove_dir_all(from.join("history").join(id)); }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, BlockKind, InlineDocLink, InlineKind, Marks, RichText};

    struct Lib(crate::vfs::TestDir);
    impl Lib {
        fn new(name: &str) -> Self { Lib(crate::vfs::TestDir::new(&format!("fdl-across-{name}"))) }
        fn open(&self) -> Store { Store::open_at(self.0.to_path_buf()).unwrap() }
        fn read(&self, rel: &str) -> String { crate::vfs::read_to_string(self.0.join(rel)).unwrap() }
    }
    impl Drop for Lib {
        fn drop(&mut self) {
            let _ = crate::vfs::remove_dir_all(&self.0);
            let _ = crate::vfs::remove_file(super::parsed_cache_path(&self.0, &library_key(&self.0)));
        }
    }

    fn doc(title: &str) -> Document { Document { title: RichText::plain(title), ..Default::default() } }
    fn mention(d: &mut Document, id: &str, title: &str) {
        let mut b = Block::text("");
        b.text = RichText::plain("见 ");
        b.text.push("\u{fffc}", Marks { inline: Some(docxml::to_inline(InlineKind::DocLink(InlineDocLink { id: id.into(), title: title.into() }))), ..Default::default() });
        d.blocks.push(b);
    }
    fn picture(d: &mut Document, src: &Path) {
        d.blocks.push(Block::new(BlockKind::Image { src_kind: "src".into(), src: src.to_string_lossy().into_owned(), width: None, height: None, caption: None, crop: None, share: None }, Default::default()));
    }
    fn entry(s: &mut Store, id: &str) -> Option<Entry> { s.list().into_iter().find(|e| e.id == id) }
    fn moving_left(l: &Lib) -> usize { crate::vfs::read_dir(l.0.join(".ohmynote/moving")).map(|d| d.count()).unwrap_or(0) }

    #[test]
    fn the_folder_left_empty_stays() {
        let (la, lb) = (Lib::new("left-a"), Lib::new("left-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        crate::vfs::create_dir_all(la.0.join("夹")).unwrap();
        crate::vfs::write(la.0.join("夹/甲.md"), "# 甲\n").unwrap();
        let p = a.list().into_iter().find(|e| e.meta.rel == "夹/甲.md").unwrap().id;
        a.move_across(&mut b, &p, None, Place::Before(None)).unwrap();
        assert!(la.open().list().iter().any(|e| e.meta.rel == "夹" && e.meta.folder.is_some()));
    }

    fn a_folder_moves(other_disk: bool) {
        OTHER_DISK.with(|o| o.set(other_disk));
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let stay = a.create_from(&doc("留下")).unwrap();
        let f = a.create_folder("项目", None).unwrap();
        let g = a.create_folder("子", Some(&f)).unwrap();
        let pic = Store::assets_in(a.top_dir()).join("pic.png");
        crate::vfs::create_dir_all(pic.parent().unwrap()).unwrap();
        crate::vfs::write(&pic, b"png").unwrap();
        let mut d1 = doc("甲");
        picture(&mut d1, &pic);
        let p1 = a.create_from_in(&d1, Some(&f)).unwrap();
        let mut d2 = doc("乙");
        mention(&mut d2, &p1, "甲");
        mention(&mut d2, &stay, "留下");
        let p2 = a.create_from_in(&d2, Some(&g)).unwrap();
        let mut s = doc("留下");
        mention(&mut s, &p1, "甲");
        a.save(&stay, &s).unwrap();
        a.set_pinned(&p1, true).unwrap();
        a.set_width(&p2, PageWidth::Wide).unwrap();
        crate::versions::snapshot(&a.history_base(), &p1, "xml", "old", 1, 0, false).unwrap();
        let created = entry(&mut a, &p1).unwrap().meta.created;
        a.list();
        b.list();

        a.move_across(&mut b, &f, None, Place::Before(None)).unwrap();
        assert!(lb.0.join("项目/甲.xml").fs_is_file() && lb.0.join("项目/子/乙.xml").fs_is_file());
        assert!(!la.0.join("项目").fs_exists());
        assert_eq!(moving_left(&la) + moving_left(&lb), 0);
        let (mut a, mut b) = (la.open(), lb.open());
        assert!(entry(&mut a, &p1).is_none() && entry(&mut a, &f).is_none() && entry(&mut a, &p2).is_none());
        let e1 = entry(&mut b, &p1).unwrap();
        assert!(e1.meta.pinned && e1.meta.created == created, "the index's fields come along");
        assert!(entry(&mut b, &p2).unwrap().meta.width == Some(PageWidth::Wide));
        assert_eq!(entry(&mut b, &p2).unwrap().meta.parent.as_deref(), Some(g.as_str()));
        assert!(lb.read("项目/甲.xml").contains("src=\".assets/pic.png\""));
        assert!(lb.0.join(".assets/pic.png").fs_is_file() && pic.fs_is_file());
        let t2 = lb.read("项目/子/乙.xml");
        assert!(t2.contains("href=\"../甲.xml\"") && t2.contains(&format!("doc-id=\"{stay}\"")), "{t2}");
        assert!(la.read("留下.xml").contains(&format!("doc-id=\"{p1}\"")));
        let links: Vec<String> = entry(&mut b, &p2).unwrap().links.iter().map(|l| l.target.clone()).collect();
        assert!(links.contains(&p1) && links.contains(&stay));
        assert_eq!(b.load(&p2).unwrap().doc_links().len(), 2);
        assert_eq!(b.versions(&p1).len(), 1);
        assert!(a.versions(&p1).is_empty());
        OTHER_DISK.with(|o| o.set(false));
    }

    #[test]
    fn a_folder_moves_with_all_it_holds() { a_folder_moves(false) }

    #[test]
    fn on_another_disk_it_is_copied_then_removed() { a_folder_moves(true) }

    #[test]
    fn a_taken_name_is_numbered_and_the_place_is_kept() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a.create_folder("资料", None).unwrap();
        let p = a.create_from(&doc("笔记")).unwrap();
        let into = b.create_folder("收件", None).unwrap();
        b.create_folder("资料", Some(&into)).unwrap();
        let first = b.create_from_in(&doc("笔记"), Some(&into)).unwrap();
        let last = b.create_from_in(&doc("别的"), Some(&into)).unwrap();
        a.move_across(&mut b, &f, Some(&into), Place::Before(None)).unwrap();
        a.move_across(&mut b, &p, Some(&into), Place::Before(Some(last.clone()))).unwrap();
        assert!(lb.0.join("收件/资料 (2)").fs_is_dir() && lb.0.join("收件/笔记 (2).xml").fs_is_file());
        let mut b = lb.open();
        let list = b.list();
        let mut kids: Vec<&Entry> = list.iter().filter(|e| e.meta.parent.as_deref() == Some(into.as_str())).collect();
        kids.sort_by_key(|e| e.meta.place());
        let order: Vec<&str> = kids.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(order.iter().position(|k| *k == p).unwrap() + 1, order.iter().position(|k| *k == last).unwrap(), "before the anchor: {order:?}");
        assert!(order.contains(&first.as_str()));
        assert!(a.move_across(&mut b, &f, Some(&f), Place::Before(None)).is_err());
    }

    #[test]
    fn moving_back_restores_the_place() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a.create_folder("夹", None).unwrap();
        let p = a.create_from_in(&doc("页"), Some(&f)).unwrap();
        a.create_from_in(&doc("另一页"), Some(&f)).unwrap();
        let was = entry(&mut a, &p).unwrap().meta;
        let journal = b.track_file_changes();
        a.move_across(&mut b, &p, None, Place::Before(None)).unwrap();
        let changes = journal.take();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].before.as_ref().unwrap().parent.as_deref(), Some(f.as_str()));
        b.move_across(&mut a, &p, Some(&f), Place::At(was.order, was.top_order)).unwrap();
        let back = entry(&mut la.open(), &p).unwrap().meta;
        assert_eq!((back.parent, back.order, back.top_order, back.created), (was.parent, was.order, was.top_order, was.created));
        assert!(la.0.join("夹/页.xml").fs_is_file() && !lb.0.join("页.xml").fs_exists());
        assert!(entry(&mut lb.open(), &p).is_none());
    }

    #[test]
    fn a_failed_move_changes_nothing() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a.create_folder("夹", None).unwrap();
        let p = a.create_from_in(&doc("页"), Some(&f)).unwrap();
        a.set_pinned(&p, true).unwrap();
        for other in [false, true] {
            OTHER_DISK.with(|o| o.set(other));
            DIE_AT.with(|d| d.set(11));
            assert!(a.move_across(&mut b, &f, None, Place::Before(None)).is_err());
            DIE_AT.with(|d| d.set(0));
            OTHER_DISK.with(|o| o.set(false));
            assert!(la.0.join("夹/页.xml").fs_is_file() && !lb.0.join("夹").fs_exists());
            assert_eq!(moving_left(&lb), 0);
            assert!(entry(&mut la.open(), &p).unwrap().meta.pinned);
            assert!(entry(&mut lb.open(), &p).is_none() && entry(&mut b, &p).is_none());
            assert!(entry(&mut a, &p).is_some());
        }
        a.move_across(&mut b, &f, None, Place::Before(None)).unwrap();
        assert!(entry(&mut lb.open(), &p).unwrap().meta.pinned);
    }

    #[test]
    fn a_move_cut_short_leaves_both_libraries_whole() {
        for (step, other) in [(1, false), (1, true), (2, false), (2, true)] {
            let (la, lb) = (Lib::new("a"), Lib::new("b"));
            let (mut a, mut b) = (la.open(), lb.open());
            let f = a.create_folder("夹", None).unwrap();
            let p = a.create_from_in(&doc("页"), Some(&f)).unwrap();
            a.set_pinned(&p, true).unwrap();
            OTHER_DISK.with(|o| o.set(other));
            DIE_AT.with(|d| d.set(step));
            let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| a.move_across(&mut b, &f, None, Place::Before(None))));
            DIE_AT.with(|d| d.set(0));
            OTHER_DISK.with(|o| o.set(false));
            assert!(died.is_err());
            drop((a, b));
            let (mut a, mut b) = (la.open(), lb.open());
            let (in_a, in_b) = (entry(&mut a, &p), entry(&mut b, &p));
            match step {
                1 => { assert!(in_a.unwrap().meta.pinned && in_b.is_none()); assert!(!lb.0.join("夹").fs_exists()); }
                _ => { assert!(in_b.unwrap().meta.pinned); assert_eq!(in_a.is_some(), other); }
            }
            assert!(lb.0.join("夹/页.xml").fs_is_file() == (step == 2));
            let q = a.create_from(&doc("又一页")).unwrap();
            a.move_across(&mut b, &q, None, Place::Before(None)).unwrap();
            assert_eq!(moving_left(&la) + moving_left(&lb), 0);
        }
    }

    #[test]
    fn markdown_links_out_of_the_folder_follow() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        crate::vfs::create_dir_all(la.0.join("夹")).unwrap();
        crate::vfs::write(la.0.join("别处.md"), "# 别处\n").unwrap();
        crate::vfs::write(la.0.join("夹/页.md"), "# 页\n\n[别处](../别处.md) 和 [旁边](旁边.md) 和 [另一个](../另%20一个.md#尾)\n").unwrap();
        crate::vfs::write(la.0.join("另 一个.md"), "# 另一个\n").unwrap();
        crate::vfs::write(la.0.join("夹/旁边.md"), "# 旁边\n").unwrap();
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a.list().into_iter().find(|e| e.meta.folder.is_some()).unwrap().id;
        a.move_across(&mut b, &f, None, Place::Before(None)).unwrap();
        let text = lb.read("夹/页.md");
        let back = crate::paths::resolve(text.split("[别处](").nth(1).unwrap().split(')').next().unwrap(), &lb.0.join("夹"));
        assert_eq!(back.fs_canonicalize().unwrap(), la.0.join("别处.md").fs_canonicalize().unwrap(), "{text}");
        assert!(text.contains("[旁边](旁边.md)"));
        let other = text.split("[另一个](").nth(1).unwrap().split(')').next().unwrap();
        assert!(other.ends_with("/%E5%8F%A6%20%E4%B8%80%E4%B8%AA.md#尾") || other.ends_with("/另%20一个.md#尾"), "{text}");
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn note_cells_follow_both_ways() {
        use crate::table::{Base, Doc, FieldType, FieldOpts, Value};
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a.create_folder("夹", None).unwrap();
        a.create_from(&doc("留下")).unwrap();
        a.create_from_in(&doc("走"), Some(&f)).unwrap();
        let table = |cell: &str| {
            let mut d = Doc::new(Base::blank_seeded(1_800_000_000_000, 9));
            let t = d.base.tables[0].id;
            let note = d.add_field(t, None, "笔记", FieldType::Note, FieldOpts::default()).unwrap();
            let row = d.base.tables[0].records[0].id;
            assert!(d.set_cells(t, vec![(row, note, Value::Text(cell.into()))]));
            (d.base, note)
        };
        let (inside, note) = table("../留下.xml");
        a.create_table_in("里面", &inside, Some(&f)).unwrap();
        let (outside, _) = table("夹/走.xml");
        a.create_table_in("外面", &outside, None).unwrap();
        a.move_across(&mut b, &f, None, Place::Before(None)).unwrap();
        let cell = |p: &Path| crate::table::sqlite::load(p).unwrap().tables[0].records[0].get(note).clone();
        let at = |dir: &Path, v: Value| { let Value::Text(t) = v else { panic!("{v:?}") }; crate::paths::resolve(&t, dir).fs_canonicalize().unwrap() };
        assert_eq!(at(&lb.0.join("夹"), cell(&lb.0.join("夹/里面.sqlite"))), la.0.join("留下.xml").fs_canonicalize().unwrap());
        let outer = a.list().into_iter().find(|e| e.title == "外面").map(|e| la.0.join(&e.meta.rel)).unwrap();
        assert_eq!(at(&la.0, cell(&outer)), lb.0.join("夹/走.xml").fs_canonicalize().unwrap());
    }
}
