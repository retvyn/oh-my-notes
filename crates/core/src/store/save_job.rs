use super::*;

struct SaveGuard {
    id: String,
    saving: std::sync::Arc<std::sync::Mutex<HashMap<String, usize>>>,
}

impl Drop for SaveGuard {
    fn drop(&mut self) {
        let mut s = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = s.get_mut(&self.id) {
            *n = n.saturating_sub(1);
            if *n == 0 { s.remove(&self.id); }
        }
    }
}

pub struct SaveJob {
    id: String,
    file: PathBuf,
    make: Option<Box<dyn FnOnce() -> Option<Document> + Send>>,
    doc: Option<Document>,
    row: Option<SavedRow>,
    found: Found,
    tops: Vec<PathBuf>,
    dir: String,
    links: HashMap<String, String>,
    base: Option<String>,
    locks: Vec<PathBuf>,
    format: (PathBuf, bool, bool),
    noting: Option<PathBuf>,
    history: Option<Keep>,
    md: Option<MdJob>,
    guard: Option<SaveGuard>,
}

impl Drop for SaveJob {
    fn drop(&mut self) {
        self.guard.take();
    }
}

struct MdJob {
    top: PathBuf,
    path: PathBuf,
    copied: Option<HashMap<PathBuf, String>>,
    mentions: HashMap<String, String>,
    reads_as: Option<std::sync::Arc<String>>,
}

struct Keep {
    history_dir: PathBuf,
    top: PathBuf,
    recording: bool,
    objects: Option<(crate::objects::Objects, String)>,
    retention_days: u32,
    ours: bool,
}

pub struct Written {
    id: String,
    title: String,
    outcome: Outcome,
    row: Option<SavedRow>,
    doc: Option<Document>,
    md: Option<MarkdownMeta>,
    guard: Option<SaveGuard>,
}

#[derive(Default)]
struct Found {
    tables: Vec<crate::table::TableRef>,
    links: HashSet<String>,
    comments: bool,
}

impl Found {
    fn of(doc: &Document) -> Self {
        let mut f = Found::default();
        doc.for_each_block(|b| if let crate::model::BlockKind::DataTable(t) = &b.kind { f.tables.push(t.clone()) });
        layout::each_inline_ref(doc, &mut |i| if let Some(l) = i.doc_link() { f.links.insert(l.id.clone()); });
        f.comments = !doc.comments.is_empty();
        f
    }
}

pub struct SavedRow {
    pub title: String,
    pub icon: Option<String>,
    pub body: String,
    pub reminders: Vec<crate::model::InlineReminder>,
    pub links: Vec<crate::model::DocLink>,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
}

impl SavedRow {
    pub fn of(doc: &Document) -> Self {
        SavedRow {
            title: doc.title.text.clone(),
            icon: doc.icon.clone(),
            body: doc.plain_text(),
            reminders: doc.reminders(),
            links: doc.doc_links(),
            tags: doc.tags(),
            aliases: doc.aliases(),
        }
    }
}

enum Outcome {
    Wrote { xml: String, warnings: Vec<String> },
    Same,
    Again,
    Failed(anyhow::Error),
}

impl SaveJob {
    pub fn id(&self) -> &str { &self.id }

    pub fn prepare(&mut self) {
        let Some(make) = self.make.take() else { return };
        self.doc = make();
        if let Some(d) = &self.doc {
            self.row = Some(SavedRow::of(d));
            self.found = Found::of(d);
        }
    }

    pub fn run(mut self) -> Written {
        self.prepare();
        let title = self.row.as_ref().map(|r| r.title.trim().to_string()).unwrap_or_default();
        let outcome = match &self.doc { Some(doc) => self.write(doc), None => Outcome::Again };
        let md = (self.md.is_some() && matches!(outcome, Outcome::Wrote { .. } | Outcome::Same))
            .then(|| self.doc.as_ref().map(|d| MarkdownMeta::of(&d.blocks)))
            .flatten();
        Written {
            id: std::mem::take(&mut self.id),
            title,
            outcome,
            row: self.row.take(),
            doc: self.doc.take(),
            md,
            guard: self.guard.take(),
        }
    }

    fn write(&self, doc: &Document) -> Outcome {
        let mut held = vec![];
        for p in &self.locks {
            match lock_file(p) {
                Ok(f) => held.push(f),
                Err(e) => return Outcome::Failed(e),
            }
        }
        let _lock = WriteLock(held, self.noting.clone());
        let (format, v5, v6) = &self.format;
        let Some(marker) = crate::vfs::read(format).ok().and_then(|b| serde_json::from_slice::<FormatMarker>(&b).ok()) else { return Outcome::Again };
        if marker.format > FORMAT || (!v5 && marker.format >= 5) || (!v6 && marker.format >= 6) { return Outcome::Again }
        let Ok(disk) = crate::vfs::read_to_string(&self.file) else { return Outcome::Again };
        if self.base.as_ref().is_some_and(|b| *b != disk) { return Outcome::Again }
        if self.md.is_none() && disk.trim().is_empty() { return Outcome::Again }
        let plain = self.md.is_some() || self.links.is_empty() && doc.comments.is_empty() && portable_sources_in(&self.tops, doc).is_none();
        let xml = if let Some(m) = &self.md {
            let mention = |to: &str| m.mentions.get(to).cloned();
            let (text, files) = markdown_text(doc, Some(&disk), &MdWrite { top: &m.top, file: &m.path, base: None, name: None, copied: m.copied.as_ref(), mentions: Some(&mention) });
            if !files.is_empty() { return Outcome::Again }
            if disk != text && m.reads_as.as_ref().is_some_and(|r| **r == text) { return Outcome::Same }
            text
        } else if plain {
            docxml::serialize(doc)
        } else {
            let mut doc = doc.clone();
            if !doc.comments.is_empty() { crate::comments::refresh_quotes(&mut doc); }
            let mut doc = portable_sources_in(&self.tops, &doc).unwrap_or(doc);
            if !self.links.is_empty() { links_to_paths_by(&self.dir, &mut doc, &|id| self.links.get(id).cloned()); }
            docxml::serialize(&doc)
        };
        let mut warnings = vec![];
        if disk != xml {
            if crate::lock::lock_flag(&self.file) { return Outcome::Again }
            if let Err(e) = write_atomic(&self.file, xml.as_bytes()) { return Outcome::Failed(e) }
            if let Some(k) = &self.history {
                let ours = k.ours;
                if k.recording {
                    if ours { crate::objects::keep(&k.top, disk.as_bytes()) }
                    else if let Some((o, rel)) = &k.objects { record_previous_in(o, &k.top, rel, disk.as_bytes(), true) }
                } else if let Err(e) = crate::versions::snapshot(&k.history_dir, &self.id, if self.md.is_some() { "md" } else { "xml" }, &disk, crate::time::now_ms(), k.retention_days, !ours) {
                    warnings.push(format!("保存版本历史失败：{e}"));
                }
            }
        }
        Outcome::Wrote { xml, warnings }
    }
}

impl Written {
    pub fn id(&self) -> &str { &self.id }
    pub fn take_doc(&mut self) -> Option<Document> { self.doc.take() }
    pub fn take_row(&mut self) -> Option<SavedRow> { self.row.take() }
}

impl Store {
    pub fn save_job(&mut self, id: &str, make: impl FnOnce() -> Option<Document> + Send + 'static) -> Option<SaveJob> {
        if self.flat || self.batch.lock.is_some() || self.kind(id) != DocKind::Doc { return None }
        if self.is_locked(id) || self.is_encrypted(id) || self.enclosing_vault(id).is_some() { return None }
        let markdown = self.is_markdown(id);
        let ours = self.written.borrow().get(id) == Some(&true);
        let reads_as = (markdown && !ours).then(|| self.loaded.borrow().get(id).and_then(|l| self.reads_as(id, l))).flatten();
        if markdown && ((!ours && reads_as.is_none()) || self.comment_seen.borrow().get(id).is_some_and(|c| !c.is_empty())) { return None }
        let m = self.index.get(id)?;
        if m.local() || m.read_only_file() { return None }
        let file = self.path(id);
        let base = self.loaded.borrow().get(id).cloned();
        let (keeps, retention_days) = self.history_setting();
        let history = keeps.then(|| Keep {
            history_dir: self.history_base(),
            top: self.top_dir.clone(),
            recording: self.recording(),
            objects: self.objects().zip(self.rel_of(id)),
            retention_days,
            ours: base.is_some() && ours,
        });
        let mut locks = vec![self.lock_path()];
        if !self.v5 { locks.push(self.internal().join(".lock")); }
        {
            let mut s = self.saving.lock().unwrap_or_else(|e| e.into_inner());
            *s.entry(id.to_string()).or_default() += 1;
        }
        Some(SaveJob {
            id: id.to_string(),
            file,
            make: Some(Box::new(make)),
            doc: None,
            row: None,
            found: Found::default(),
            tops: self.library_tops(id),
            dir: self.doc_dir(id),
            links: HashMap::new(),
            base,
            locks,
            format: (self.internal().join("format.json"), self.v5, self.v6),
            noting: self.noting(),
            history,
            md: markdown.then(|| MdJob {
                top: self.top_dir.clone(),
                path: self.path(id),
                copied: self.copied.borrow().get(id).cloned(),
                mentions: HashMap::new(),
                reads_as,
            }),
            guard: Some(SaveGuard { id: id.to_string(), saving: std::sync::Arc::clone(&self.saving) }),
        })
    }

    pub fn save_job_ready(&mut self, job: &mut SaveJob) -> bool {
        let ready = job.doc.is_some()
            && !job.found.tables.iter().any(|t| self.updated_table_ref(t).is_some())
            && !(job.md.is_some() && job.found.comments);
        if ready && let Some(md) = &mut job.md {
            md.mentions = self.mention_paths(&job.id, &job.found.links);
        } else if ready {
            job.links = job.found.links.iter().filter_map(|l| Some((l.clone(), self.link_path(l)?))).collect();
        } else {
            job.guard.take();
        }
        ready
    }

    #[cfg(test)]
    fn job_gone(&self, id: &str) {
        let mut s = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = s.get_mut(id) {
            *n = n.saturating_sub(1);
            if *n == 0 { s.remove(id); }
        }
    }

    pub fn save_done(&mut self, mut w: Written) -> Result<Option<(Meta, bool)>> {
        w.guard.take();
        let id = w.id.as_str();
        let (xml, warnings) = match w.outcome {
            Outcome::Again => return Ok(None),
            Outcome::Failed(e) => return Err(e),
            Outcome::Wrote { xml, warnings } => (Some(xml), warnings),
            Outcome::Same => (None, vec![]),
        };
        let _lock = self.begin_write()?;
        self.warnings.extend(warnings);
        let named = self.named_by_file(id);
        let renamed = named || self.parsed.get(id).is_some_and(|p| p.2.title != w.title);
        let changed = !named || (w.title != self.markdown_title(id) && !w.title.is_empty());
        let due = changed && self.title_moves(id, &w.title, renamed);
        if changed && !due && let Err(e) = self.follow_title(id, &w.title, renamed) {
            self.warnings.push(format!("未能按标题重命名文件：{e}"));
        }
        let m = self.index.get_mut(id).ok_or_else(|| anyhow::anyhow!("文档不存在"))?;
        m.modified = now();
        if let Some(md) = w.md { md.put(m) }
        let m = m.clone();
        self.save_index()?;
        let Some(xml) = xml else {
            self.written.borrow_mut().remove(id);
            return Ok(Some((m, due)));
        };
        self.parsed.remove(id);
        self.note_file(id);
        self.reads_as_gone(id);
        self.loaded.borrow_mut().insert(id.to_string(), xml);
        self.written.borrow_mut().insert(id.to_string(), true);
        Ok(Some((m, due)))
    }

    pub fn saving(&self, id: &str) -> bool { self.saving.lock().unwrap_or_else(|e| e.into_inner()).contains_key(id) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(name: &str) -> (crate::vfs::TestDir, Store) {
        let d = crate::vfs::TestDir::new(&format!("fdl-test-savejob-{name}"));
        let s = Store::open_at(d.to_path_buf()).unwrap();
        (d, s)
    }

    fn page(title: &str, text: &str) -> Document {
        let mut d = Document { title: crate::model::RichText::plain(title), ..Default::default() };
        d.blocks[0].text = crate::model::RichText::plain(text);
        d
    }

    fn through(s: &mut Store, id: &str, d: Document) -> Written {
        let mut job = s.save_job(id, move || Some(d)).expect("save job should start");
        assert!(s.saving(id));
        let mut job = std::thread::spawn(move || { job.prepare(); job }).join().unwrap();
        assert!(s.save_job_ready(&mut job));
        std::thread::spawn(move || job.run()).join().unwrap()
    }

    #[test]
    fn a_job_writes_what_the_window_would() {
        let fixture = crate::vfs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/all-blocks.xml")).unwrap();
        let mut all = docxml::parse(&fixture).unwrap();
        assert!(docxml::serialize(&all) == fixture);
        let (_a, mut a) = lib("same-a");
        let (_b, mut b) = lib("same-b");
        let (ia, ib) = (a.create_from(&page("Same", "one")).unwrap(), b.create_from(&page("Same", "one")).unwrap());
        let ta = a.create_from(&page("Other", "x")).unwrap();
        let tb = b.create_from_in(&page("Other", "x"), None).unwrap();
        let mention = |to: &str| {
            let mut b = crate::model::Block::text("见 ");
            b.text.push("\u{fffc}", crate::model::Marks { inline: Some(docxml::to_inline(crate::model::InlineKind::DocLink(crate::model::InlineDocLink { id: to.into(), title: "Other".into() }))), ..Default::default() });
            b
        };
        a.load_for_edit(&ia, false).unwrap();
        b.load_for_edit(&ib, false).unwrap();
        all.blocks.push(mention(&ta));
        let (_, due_a) = a.save_editor_naming_later(&ia, &all).unwrap();
        all.blocks.pop();
        all.blocks.push(mention(&tb));
        let w = through(&mut b, &ib, all.clone());
        let (_, due) = b.save_done(w).unwrap().expect("written");
        assert!(due == due_a && !b.saving(&ib));
        let (fa, fb) = (crate::vfs::read_to_string(a.path(&ia)).unwrap(), crate::vfs::read_to_string(b.path(&ib)).unwrap());
        assert_eq!(fa, fb);
        assert!(fb.contains("Other.xml"));
        assert!(b.refresh_external(&ib).unwrap().is_none());
        let w = through(&mut b, &ib, page("Renamed", "two"));
        let (_, due) = b.save_done(w).unwrap().unwrap();
        assert!(due);
        assert_eq!(a.versions(&ia).len(), b.versions(&ib).len());
    }

    #[test]
    fn its_own_write_is_never_a_change_from_outside() {
        let (_d, mut s) = lib("ours");
        let id = s.create_from(&page("Ours", "one")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let w = through(&mut s, &id, page("Ours", "two"));
        assert!(s.refresh_external(&id).unwrap().is_none());
        s.save_done(w).unwrap().unwrap();
        assert!(s.refresh_external(&id).unwrap().is_none());
        crate::vfs::write(s.path(&id), docxml::serialize(&page("Ours", "three"))).unwrap();
        assert_eq!(s.refresh_external(&id).unwrap().unwrap().blocks[0].text.text, "three");
    }

    #[test]
    fn a_change_from_outside_meanwhile_goes_back_to_the_window() {
        let (_d, mut s) = lib("outside");
        let id = s.create_from(&page("Out", "one")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let job = s.save_job(&id, || Some(page("Out", "mine"))).unwrap();
        let theirs = docxml::serialize(&page("Out", "theirs"));
        crate::vfs::write(s.path(&id), &theirs).unwrap();
        assert!(s.save_done(job.run()).unwrap().is_none());
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), theirs);
        assert!(!s.saving(&id));
        let job = s.save_job(&id, || Some(page("Out", "mine"))).unwrap();
        crate::vfs::remove_file(s.path(&id)).unwrap();
        assert!(s.save_done(job.run()).unwrap().is_none());
        crate::vfs::write(s.path(&id), &theirs).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let mut job = s.save_job(&id, || None).unwrap();
        job.prepare();
        assert!(!s.save_job_ready(&mut job) && !s.saving(&id));
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), theirs);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let (d, mut s) = lib("fails");
        let id = s.create_from(&page("Fails", "one")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        let job = s.save_job(&id, || Some(page("Fails", "two"))).unwrap();
        let dir = s.path(&id).parent().unwrap().to_path_buf();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = s.save_done(job.run());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.is_err());
        assert!(!s.saving(&id));
        drop(d);
    }

    #[test]
    fn a_markdown_page_goes_once_written_here() {
        let (d, mut s) = lib("which");
        crate::vfs::write(d.join("note.md"), "# Note\n\ntext\n").unwrap();
        let md = s.list().into_iter().find(|e| s.is_markdown(&e.id)).unwrap().id;
        let mut doc = s.load_for_edit(&md, false).unwrap();
        assert!(s.save_job(&md, || Some(page("Note", "x"))).is_none());
        doc.blocks[0].text.push(" more", Default::default());
        s.save_editor_naming_later(&md, &doc).unwrap();
        let job = s.save_job(&md, || Some(page("Note", "x"))).expect("written here");
        drop(job);
        s.job_gone(&md);
        let mut with = doc.clone();
        with.comments.push(crate::comments::Thread { id: "c000000000001".into(), quote: String::new(), whole: true, solved: None, replies: vec![] });
        let mut job = s.save_job(&md, move || Some(with)).unwrap();
        job.prepare();
        assert!(!s.save_job_ready(&mut job) && !s.saving(&md));
    }

    #[test]
    fn a_markdown_job_writes_what_the_window_would() {
        let text = "---\ntags: [a]\n---\n\n# Head\n\nkept  *as*   typed\n\n* one\n* two\n\n## Fold\n\nunder it\n";
        let (da, mut a) = lib("md-a");
        let (db, mut b) = lib("md-b");
        for d in [&da, &db] {
            crate::vfs::write(d.join("Note.md"), text).unwrap();
            crate::vfs::write(d.join("Other.md"), "x\n").unwrap();
        }
        let ids = |s: &mut Store| {
            let l = s.list();
            let f = |t: &str| l.iter().find(|e| e.title == t).unwrap().id.clone();
            (f("Note"), f("Other"))
        };
        let ((na, oa), (nb, ob)) = (ids(&mut a), ids(&mut b));
        let (mut pa, mut pb) = (a.load_for_edit(&na, false).unwrap(), b.load_for_edit(&nb, false).unwrap());
        pa.blocks.last_mut().unwrap().text.push(" one", Default::default());
        pb.blocks.last_mut().unwrap().text.push(" one", Default::default());
        a.save_editor_naming_later(&na, &pa).unwrap();
        b.save_editor_naming_later(&nb, &pb).unwrap();
        let mention = |to: &str| {
            let mut k = crate::model::Block::text("见 ");
            k.text.push("\u{fffc}", crate::model::Marks { inline: Some(docxml::to_inline(crate::model::InlineKind::DocLink(crate::model::InlineDocLink { id: to.into(), title: "Other".into() }))), ..Default::default() });
            k
        };
        let edit = |p: &mut Document, to: &str| {
            p.blocks.push(mention(to));
            if let Some(h) = p.blocks.iter_mut().find(|k| k.text.text == "Fold") { h.folded = true; }
            p.blocks[1].text.push(" two", Default::default());
        };
        edit(&mut pa, &oa);
        edit(&mut pb, &ob);
        let (_, due_a) = a.save_editor_naming_later(&na, &pa).unwrap();
        let w = through(&mut b, &nb, pb.clone());
        let (mb, due) = b.save_done(w).unwrap().expect("written off thread");
        assert!(due == due_a && !b.saving(&nb));
        let (fa, fb) = (crate::vfs::read_to_string(a.path(&na)).unwrap(), crate::vfs::read_to_string(b.path(&nb)).unwrap());
        assert_eq!(fa, fb);
        assert!(fb.contains("kept  *as*   typed") && fb.starts_with("---\ntags: [a]"));
        assert!(fb.contains("Other.md"));
        assert_eq!(mb.folds, a.index[&na].folds);
        assert!(!mb.folds.is_empty());
        assert!(b.refresh_external(&nb).unwrap().is_none());
        assert_eq!(a.versions(&na).len(), b.versions(&nb).len());
        assert!(b.save_job(&nb, || None).is_some());
    }

    #[test]
    fn a_big_markdown_pages_first_save_goes_off_the_thread() {
        let text = "# Head\n\n![](data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==)\n\nkept  *as*   typed\n";
        let (da, mut a) = lib("reads-a");
        let (db, mut b) = lib("reads-b");
        for d in [&da, &db] { crate::vfs::write(d.join("Note.md"), text).unwrap(); }
        let id = |s: &mut Store| s.list().into_iter().find(|e| e.title == "Note").unwrap().id;
        let (na, nb) = (id(&mut a), id(&mut b));
        let (mut pa, mut pb) = (a.load_for_edit(&na, false).unwrap(), b.load_for_edit(&nb, false).unwrap());
        assert!(b.save_job(&nb, || None).is_none());
        b.reads_as_job(&nb, text, &pb).expect("library page")();
        a.save_editor_naming_later(&na, &pa).unwrap();
        let w = through(&mut b, &nb, pb.clone());
        b.save_done(w).unwrap().expect("taken off thread");
        assert_eq!(crate::vfs::read_to_string(b.path(&nb)).unwrap(), text);
        assert_eq!(crate::vfs::read_to_string(a.path(&na)).unwrap(), text);
        assert!(b.written.borrow().get(&nb).is_none() && b.versions(&nb).is_empty());
        pa.blocks.last_mut().unwrap().text.push(" more", Default::default());
        pb.blocks.last_mut().unwrap().text.push(" more", Default::default());
        a.save_editor_naming_later(&na, &pa).unwrap();
        let w = through(&mut b, &nb, pb.clone());
        b.save_done(w).unwrap().expect("written off thread");
        let (fa, fb) = (crate::vfs::read_to_string(a.path(&na)).unwrap(), crate::vfs::read_to_string(b.path(&nb)).unwrap());
        assert!(fa == fb && fb.contains(".assets/") && fb.contains("kept  *as*   typed more"));
        assert_eq!(a.versions(&na).len(), b.versions(&nb).len());
        assert!(!b.versions(&nb).is_empty());
        assert!(b.reads_as.lock().unwrap().is_empty() && b.save_job(&nb, || None).is_some());
    }

    #[test]
    fn dropping_save_job_or_written_releases_saving_counter() {
        let (_d, mut s) = lib("drop-guard");
        let id = s.create_from(&page("Drop", "one")).unwrap();
        s.load_for_edit(&id, false).unwrap();

        let job1 = s.save_job(&id, || Some(page("Drop", "two"))).unwrap();
        let job2 = s.save_job(&id, || Some(page("Drop", "three"))).unwrap();
        assert!(s.saving(&id));
        drop(job1);
        assert!(s.saving(&id));
        drop(job2);
        assert!(!s.saving(&id));
        s.job_gone(&id);
        assert!(!s.saving(&id));

        let job3 = s.save_job(&id, || Some(page("Drop", "four"))).unwrap();
        let written = job3.run();
        assert!(s.saving(&id));
        drop(written);
        assert!(!s.saving(&id));
    }
}
