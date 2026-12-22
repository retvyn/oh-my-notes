use super::*;

pub(super) fn note_shape(m: &Meta) -> bool {
    if m.folder.is_some() || m.local() || m.markdown || !(m.kind.is_doc() || m.kind == DocKind::Table) { return false; }
    let dir = parent_rel(&m.rel);
    !dir.is_empty() && stem_of(base_name(&m.rel)) == base_name(dir)
}

pub(super) fn mark_notes(notes: &HashMap<String, String>, out: &mut [Entry]) {
    if notes.is_empty() { return; }
    let by_id: HashMap<&str, usize> = out.iter().enumerate().map(|(i, e)| (e.id.as_str(), i)).collect();
    let picks: Vec<(usize, usize)> = notes.iter().filter_map(|(f, n)| Some((*by_id.get(f.as_str())?, *by_id.get(n.as_str())?))).collect();
    for (f, n) in picks {
        let (title, icon, modified, id, kind) = (out[n].title.clone(), out[n].icon.clone(), out[n].meta.modified, out[n].id.clone(), out[n].meta.kind);
        let e = &mut out[f];
        e.note = Some(id);
        e.meta.kind = kind;
        e.title = title;
        e.icon = icon;
        e.meta.modified = e.meta.modified.max(modified);
    }
}

impl Store {
    pub(super) fn folder_notes(&self) -> HashMap<String, String> {
        let mut out: HashMap<String, String> = HashMap::new();
        if self.flat { return HashMap::new(); }
        let dirs: HashMap<&str, &str> = self.index.iter().filter(|(_, m)| m.folder.is_some() && !m.local()).map(|(k, m)| (m.rel.as_str(), k.as_str())).collect();
        for (k, m) in &self.index {
            if !note_shape(m) { continue; }
            let Some(f) = dirs.get(parent_rel(&m.rel)) else { continue };
            if out.get(*f).is_none_or(|other| self.note_rank(k) < self.note_rank(other)) { out.insert(f.to_string(), k.clone()); }
        }
        out
    }

    fn note_rank<'a>(&self, id: &'a str) -> (bool, &'a str) { (self.index.get(id).is_some_and(|m| !m.kind.is_doc()), id) }

    pub fn note_of(&self, id: &str) -> Option<String> {
        let f = self.index.get(id).filter(|m| m.folder.is_some() && !m.local() && !self.flat)?;
        self.index.iter().filter(|(_, m)| m.parent.as_deref() == Some(id) && note_shape(m) && parent_rel(&m.rel) == f.rel).map(|(k, _)| k).min_by_key(|k| self.note_rank(k)).cloned()
    }

    pub fn table_folder(&mut self, id: &str) -> Result<String> {
        anyhow::ensure!(!self.flat && self.index.get(id).is_some_and(|m| m.folder.is_none() && !m.local() && m.kind == DocKind::Table), "不是文档库里的数据库");
        self.ensure_unlocked(id)?;
        self.ensure_crypto_subtree_unlocked(id)?;
        match self.folder_of_note(id) { Some(f) => Ok(f), None => self.wrap_in_folder(id) }
    }

    pub fn folder_of_note(&self, id: &str) -> Option<String> {
        let parent = self.index.get(id).filter(|m| note_shape(m))?.parent.clone()?;
        (self.note_of(&parent).as_deref() == Some(id)).then_some(parent)
    }

    pub fn can_have_children(&self, id: &str) -> bool {
        if self.flat { return false; }
        match self.index.get(id) {
            Some(m) if m.folder.is_some() => self.note_of(id).is_some(),
            Some(m) => !m.local() && m.kind.is_doc() && !m.markdown && !m.rel.is_empty(),
            None => false,
        }
    }

    pub fn create_child(&mut self, id: &str, doc: &Document) -> Result<String> {
        anyhow::ensure!(self.can_have_children(id), "不能在这里新建子文档");
        self.ensure_unlocked(id)?;
        self.ensure_crypto_subtree_unlocked(id)?;
        let parent = self.index.get(id).and_then(|m| m.parent.clone());
        let folder = match self.index.get(id) {
            Some(m) if m.folder.is_some() => id.to_string(),
            _ => match self.folder_of_note(id) {
                Some(f) => {
                    self.ensure_open_folder(Some(&f))?;
                    f
                }
                None => {
                    self.ensure_open_folder(parent.as_deref())?;
                    self.wrap_in_folder(id)?
                }
            },
        };
        self.create_from_in(doc, Some(&folder))
    }

    fn wrap_in_folder(&mut self, id: &str) -> Result<String> {
        let _lock = self.begin_write()?;
        let m = self.index.get(id).filter(|m| m.folder.is_none() && !m.local() && !m.markdown && (m.kind.is_doc() || m.kind == DocKind::Table)).cloned().ok_or_else(|| anyhow::anyhow!("文档不存在"))?;
        let previous = self.index.clone();
        let dir = parent_rel(&m.rel).to_string();
        let name = self.free_name(&dir, stem_of(base_name(&m.rel)), None, None);
        let rel = join_rel(&dir, &name);
        crate::vfs::create_dir_all(self.abs(&rel))?;
        let folder = uuid::Uuid::new_v4().to_string();
        self.index.insert(folder.clone(), Meta { folder: Some(String::new()), rel: rel.clone(), created: m.created, modified: m.modified, order: m.order, top_order: m.top_order, ..Default::default() });
        derive_tree(&mut self.index);
        let to = join_rel(&rel, &format!("{name}.{}", ext_of(&m)));
        if let Err(e) = self.relocate(&[(id.to_string(), to)]) {
            self.index.remove(&folder);
            derive_tree(&mut self.index);
            let _ = crate::vfs::remove_dir(self.abs(&rel));
            return Err(e);
        }
        if let Some(d) = self.index.get_mut(id) { d.order = 1; d.top_order = None; }
        self.save_index()?;
        self.record_tree_changes(&previous);
        Ok(folder)
    }

    pub(super) fn follow_note_title(&mut self, id: &str, folder: &str, base: &str) -> Result<()> {
        let frel = self.index[folder].rel.clone();
        let dir = parent_rel(&frel).to_string();
        let name = self.free_name(&dir, base, None, Some(folder));
        let ext = ext_of(&self.index[id]).to_string();
        let want = format!("{name}.{ext}");
        if name == base_name(&frel) && base_name(&self.index[id].rel) == want { return Ok(()); }
        let inside = join_rel(&frel, &want).to_lowercase();
        let clash = self.index.iter().find(|(k, m)| k.as_str() != id && m.rel.to_lowercase() == inside).map(|(k, m)| (k.clone(), m.folder.is_none().then(|| ext_of(m).to_string())));
        if let Some((other, other_ext)) = clash {
            self.ensure_unlocked(&other)?;
            self.ensure_crypto_subtree_unlocked(&other)?;
            let to = join_rel(&frel, &self.free_name(&frel, &name, other_ext.as_deref(), None));
            self.relocate(&[(other, to)])?;
        }
        if name != base_name(&frel) { self.relocate(&[(folder.to_string(), join_rel(&dir, &name))])?; }
        let to = join_rel(&self.index[folder].rel, &want);
        if self.index[id].rel != to { self.relocate(&[(id.to_string(), to)])?; }
        Ok(())
    }
}
