use crate::editor::view::Editor;
use crate::model::Document;
use crate::shared_store::SharedStore;
use crate::store::{Meta, SaveJob, SavedRow, Written};
use fdl_core::editor::perf_trail::{Copying, DocCopy, EditTrail, SlowCopy};
use gpui::{App, AppContext, Entity, Task};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub(crate) const SLOW_COPY_AFTER: Duration = Duration::from_millis(1500);
pub(crate) const SLICE: Duration = Duration::from_millis(2);
const SMALL_COPY_BLOCKS: usize = 256;

enum Hop {
    Preparing,
    Prepared(SaveJob),
    Writing,
    Written(Written),
}

type Slot = Arc<(Mutex<Hop>, Condvar)>;

fn set(slot: &Slot, hop: Hop) {
    *slot.0.lock().unwrap_or_else(|e| e.into_inner()) = hop;
    slot.1.notify_all();
}

#[derive(Clone)]
pub(crate) struct Ticket(Slot);

struct Running {
    id: String,
    ed: Entity<Editor>,
    generation: u64,
    slot: Slot,
}

#[derive(Default)]
pub(crate) struct Autosave {
    job: Option<Running>,
    copy: Option<(Entity<Editor>, u64, Document)>,
    slow: Option<(Entity<Editor>, SlowCopy)>,
}

pub(crate) enum Copied {
    Copy(DocCopy, u64),
    Later(Duration),
}

pub(crate) struct Landed {
    pub id: String,
    pub ed: Entity<Editor>,
    pub here: bool,
    pub clean: bool,
    pub retry: bool,
    pub done: Option<(SavedRow, anyhow::Result<(Meta, bool)>)>,
}

fn off_thread(doc: Option<Document>, cx: &App) {
    if let Some(d) = doc {
        cx.background_spawn(async move { drop(d) }).detach();
    }
}

pub(crate) fn blur_saves_off_thread() -> bool {
    !cfg!(any(target_os = "ios", target_os = "android", target_family = "wasm"))
}

pub(crate) fn can_autosave_off_thread(store: &SharedStore) -> bool {
    !cfg!(target_family = "wasm") && !store.nests()
}

impl Autosave {
    pub(crate) fn busy(&self) -> bool { self.job.is_some() }

    pub(crate) fn is(&self, t: &Ticket) -> bool {
        self.job.as_ref().is_some_and(|j| Arc::ptr_eq(&j.slot, &t.0))
    }

    pub(crate) fn copy(&mut self, ed: &Entity<Editor>, slowly: bool, cx: &App) -> Copied {
        let (usable, stale) = match self.copy.take() {
            Some((e, g, d)) if e == *ed => (Some((g, d)), None),
            o => (None, o.map(|o| o.2)),
        };
        let core = &ed.read(cx).core;
        let generation = core.generation;
        if let Some((g, d)) = usable {
            if g == generation {
                off_thread(stale, cx);
                off_thread(self.slow.take().map(|(_, s)| s.into_doc()), cx);
                return Copied::Copy(DocCopy::from_owned(d, vec![]), generation);
            }
            off_thread(Some(d), cx);
        }
        off_thread(stale, cx);
        let committed = core.committed_doc();
        if committed.blocks.len() <= SMALL_COPY_BLOCKS {
            off_thread(self.slow.take().map(|(_, s)| s.into_doc()), cx);
            return Copied::Copy(DocCopy::from_owned(committed.into_owned(), vec![]), generation);
        }
        if !slowly { return Copied::Later(SLOW_COPY_AFTER); }
        let slow = match self.slow.take() {
            Some((e, s)) if e == *ed && s.generation() == generation => s,
            other => {
                off_thread(other.map(|(_, s)| s.into_doc()), cx);
                SlowCopy::start(committed.as_ref(), generation)
            }
        };
        let trail = EditTrail::default();
        match slow.copy_some(committed.as_ref(), generation, &trail, |id| core.path(id), SLICE) {
            Copying::Done(copy) => Copied::Copy(copy, generation),
            Copying::More(s) => {
                self.slow = Some((ed.clone(), s));
                Copied::Later(Duration::ZERO)
            }
            Copying::Changed(d) => {
                off_thread(Some(d), cx);
                Copied::Later(Duration::ZERO)
            }
        }
    }

    pub(crate) fn start(&mut self, id: String, ed: Entity<Editor>, generation: u64, mut job: SaveJob, cx: &App) -> (Ticket, Task<()>) {
        let slot: Slot = Arc::new((Mutex::new(Hop::Preparing), Condvar::new()));
        let filled = slot.clone();
        let task = cx.background_spawn(async move {
            job.prepare();
            set(&filled, Hop::Prepared(job));
        });
        self.job = Some(Running { id, ed, generation, slot: slot.clone() });
        (Ticket(slot), task)
    }

    pub(crate) fn ready(&mut self, store: &SharedStore, cx: &App) -> Option<Task<()>> {
        let j = self.job.as_ref()?;
        let mut job = {
            let mut guard = j.slot.0.lock().unwrap_or_else(|e| e.into_inner());
            if !matches!(*guard, Hop::Prepared(_)) {
                return None;
            }
            match std::mem::replace(&mut *guard, Hop::Writing) {
                Hop::Prepared(job) => job,
                _ => unreachable!(),
            }
        };
        if !store.with(Some(&j.id), |s| Ok(s.save_job_ready(&mut job))).unwrap_or(false) {
            set(&j.slot, Hop::Prepared(job));
            self.job = None;
            return None;
        }
        let filled = j.slot.clone();
        Some(cx.background_spawn(async move {
            let w = job.run();
            set(&filled, Hop::Written(w));
        }))
    }

    pub(crate) fn land(&mut self, store: &SharedStore, current: Option<&str>, editor: Option<&Entity<Editor>>, cx: &App) -> Option<Landed> {
        let j = self.job.take()?;
        let hop = {
            let (lock, filled) = &*j.slot;
            let mut hop = lock.lock().unwrap_or_else(|e| e.into_inner());
            while matches!(*hop, Hop::Preparing | Hop::Writing) {
                hop = filled.wait(hop).unwrap_or_else(|e| e.into_inner());
            }
            std::mem::replace(&mut *hop, Hop::Writing)
        };
        let Running { id, ed, generation, .. } = j;
        let here = current == Some(id.as_str()) && editor == Some(&ed);
        let clean = here && ed.read(cx).core.generation == generation;
        let written = match hop {
            Hop::Written(w) => Some(w),
            Hop::Prepared(mut job) => store.with(Some(&id), |s| Ok(s.save_job_ready(&mut job))).unwrap_or(false).then(|| job.run()),
            Hop::Preparing | Hop::Writing => None,
        };
        let mut retry = written.is_none();
        let done = written.and_then(|mut w| {
            let (row, copy) = (w.take_row(), w.take_doc());
            if here {
                self.copy = copy.map(|d| (ed.clone(), generation, d));
            } else {
                off_thread(copy, cx);
            }
            let r = store.with(Some(&id), |s| s.save_done(w));
            if matches!(r, Ok(None)) {
                retry = true;
            }
            row.zip(r.transpose())
        });
        Some(Landed { id, ed, here, clean, retry, done })
    }

    pub(crate) fn finish_save_job(&mut self, store: &SharedStore, current: Option<&str>, editor: Option<&Entity<Editor>>, cx: &App) -> Option<Landed> {
        self.land(store, current, editor, cx)
    }

    #[cfg(test)]
    pub(crate) fn run_sync_hops(store: &SharedStore, id: &str, copy: DocCopy) -> Option<(SavedRow, anyhow::Result<(Meta, bool)>)> {
        let mut job = store.with(Some(id), |s| Ok(s.save_job(id, move || copy.make()))).ok().flatten()?;
        job.prepare();
        if !store.with(Some(id), |s| Ok(s.save_job_ready(&mut job))).unwrap_or(false) {
            return None;
        }
        let mut w = job.run();
        let row = w.take_row()?;
        let r = store.with(Some(id), |s| s.save_done(w));
        r.transpose().map(|res| (row, res))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, RichText};
    use fdl_core::top_folders::TopFolders;

    #[test]
    fn autosave_three_hops_writes_docxml_and_markdown_through_shared_store() {
        let dir = fdl_core::vfs::TestDir::new("omn-autosave-hops").canonical();
        fdl_core::vfs::create_dir_all(&dir).unwrap();
        let mut tops = TopFolders::transient();
        tops.add(&dir).unwrap();
        let mut store = SharedStore::with_top_folders(tops);

        assert!(blur_saves_off_thread());
        assert!(can_autosave_off_thread(&store));

        let (id, mut doc) = store.create().unwrap();
        doc.title = RichText::plain("Async Note");
        doc.blocks[0].text = RichText::plain("initial");
        store.save(&id, &doc).unwrap();
        let mut loaded = store.load_for_edit(&id, false).unwrap();
        loaded.blocks.push(Block::text("typed off thread"));

        let copy = DocCopy::from_owned(loaded.clone(), vec![]);
        let (row, res) = Autosave::run_sync_hops(&store, &id, copy).expect("job should complete");
        let (_meta, _due) = res.unwrap();
        assert_eq!(row.title, "Async Note");
        assert!(row.body.contains("typed off thread"));
        let on_disk = store.load(&id).unwrap();
        assert!(on_disk.plain_text().contains("typed off thread"));

        let md_id = store.create_markdown(&loaded, "").unwrap();
        let mut md_doc = store.load_for_edit(&md_id, false).unwrap();
        md_doc.blocks.push(Block::text("first sync write"));
        store.with(Some(&md_id), |s| s.save_editor_naming_later(&md_id, &md_doc)).unwrap();
        md_doc.blocks.push(Block::text("second off thread write"));
        let md_copy = DocCopy::from_owned(md_doc.clone(), vec![]);
        let (md_row, md_res) = Autosave::run_sync_hops(&store, &md_id, md_copy).expect("markdown job should complete");
        md_res.unwrap();
        assert!(md_row.body.contains("second off thread write"));
        assert!(store.load(&md_id).unwrap().plain_text().contains("second off thread write"));

        let path = store.file_path(&id).unwrap();
        fdl_core::vfs::write(&path, fdl_core::docxml::serialize(&doc)).unwrap();
        let conflict_copy = DocCopy::from_owned(loaded, vec![]);
        assert!(Autosave::run_sync_hops(&store, &id, conflict_copy).is_none());
    }
}
