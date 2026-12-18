use crate::app::Workspace;
use crate::disk_watch::{Target, Watch};
use crate::shared_store::SharedStore;
use crate::store::FolderShape;
use gpui::{App, AsyncApp, EntityId, WindowHandle};
use std::{cell::Cell, collections::HashMap, path::PathBuf, time::Duration};

#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "devtools"), allow(dead_code))]
pub struct ChangedFolder {
    pub key: String,
    pub wrote_here: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Changes {
    pub folders: Vec<ChangedFolder>,
    pub paths: Option<Vec<PathBuf>>,
    pub open_files: Vec<PathBuf>,
}

pub fn on_external_change(_cx: &mut App, changes: &Changes) {
    #[cfg(feature = "devtools")]
    eprintln!("disk-poll: folders {:?}, open files {:?}, paths {:?}", changes.folders.iter().map(|f| (&f.key, f.wrote_here)).collect::<Vec<_>>(), changes.open_files, changes.paths.as_ref().map(Vec::len));
    #[cfg(not(feature = "devtools"))]
    let _ = changes;
}

thread_local! { static RUNNING: Cell<bool> = const { Cell::new(false) }; }

pub fn poke() { crate::disk_watch::look_again(); }

pub fn start(cx: &mut App) {
    if RUNNING.replace(true) { return }
    cx.spawn(async |cx: &mut AsyncApp| { run(cx).await; RUNNING.set(false); }).detach();
}

fn windows(cx: &App) -> Vec<WindowHandle<Workspace>> { cx.windows().into_iter().filter_map(|w| w.downcast::<Workspace>()).collect() }

fn targets(cx: &mut App, windows: &[WindowHandle<Workspace>]) -> Vec<Target> {
    let mut t: Vec<Target> = cx.global::<SharedStore>().top_keys_dirs().into_iter().map(|(_, path)| Target { path, deep: true }).collect();
    for w in windows {
        let Ok(dir) = w.read_with(cx, |w, _| w.current.as_ref().and_then(|id| w.store.file_path(id)).and_then(|p| p.parent().map(|d| d.to_path_buf()))) else { continue };
        if let Some(dir) = dir && !t.iter().any(|x| dir.starts_with(&x.path)) { t.push(Target { path: dir, deep: false }); }
    }
    t
}

async fn run(cx: &mut AsyncApp) {
    let bg = cx.background_executor().clone();
    let shape = |mut previous: HashMap<PathBuf, FolderShape>, dirs: Vec<(String, PathBuf)>| bg.spawn(async move {
        let mut next = HashMap::new();
        let mut shapes = Vec::with_capacity(dirs.len());
        for (key, dir) in dirs {
            let mut folder = previous.remove(&dir).unwrap_or_default();
            shapes.push((key, folder.poll(&dir)));
            next.insert(dir, folder);
        }
        (next, shapes)
    });
    let dirs = |cx: &mut AsyncApp| cx.update(|cx| cx.try_global::<SharedStore>().map(|s| s.top_keys_dirs()).unwrap_or_default());
    let writes = |cx: &mut AsyncApp| cx.update(|cx| cx.try_global::<SharedStore>().map(|s| s.top_keys_dirs().into_iter().map(|(k, _)| { let n = s.writes(&k); (k, n) }).collect()).unwrap_or_default());
    let (mut folders, mut last) = shape(HashMap::new(), dirs(cx)).await;
    let mut last_writes: HashMap<String, Option<u64>> = writes(cx);
    let mut last_files: HashMap<EntityId, Option<(PathBuf, _, u64)>> = HashMap::new();
    let mut paths: Option<Vec<PathBuf>> = Some(vec![]);
    let mut watch = Watch::default();
    let mut soon = false;
    loop {
        let open = cx.update(|cx| windows(cx));
        if open.is_empty() { break }
        let t = cx.update(|cx| targets(cx, &open));
        watch.follow(t);
        let shown = cx.update(|cx| open.iter().any(|w| w.update(cx, |_, window, _| window.is_visible()).unwrap_or(false)));
        let fallback = Duration::from_secs(if soon || (shown && !watch.covers()) { 2 } else { 30 });
        watch.wait(Some(fallback), &bg).await;
        let open = cx.update(|cx| windows(cx));
        if open.is_empty() { break }
        let entities: Vec<_> = cx.update(|cx| open.iter().filter_map(|w| w.entity(cx).ok()).collect());
        let busy = cx.update(|cx| { let s = cx.global::<SharedStore>(); s.file_task_busy() || s.loading() || entities.iter().any(|w| w.read(cx).tree_writes_pending()) });
        soon = busy;
        if let Some(w) = entities.first() { cx.update(|cx| w.update(cx, |w, cx| { let _s = crate::devtools::span("check-folders"); w.check_folders(cx) })); }
        let (next, now) = shape(folders, dirs(cx)).await;
        folders = next;
        match (paths.as_mut(), watch.take_paths()) { (Some(p), Some(more)) => p.extend(more), (_, None) => paths = None, _ => {} }
        let mut open_files = vec![];
        last_files.retain(|id, _| entities.iter().any(|w| w.entity_id() == *id));
        for w in &entities {
            let path = cx.update(|cx| { let w = w.read(cx); w.current.as_ref()
                .filter(|id| !w.store.file_task_busy() && !w.tree_writes_pending() && w.store.kind(id) != crate::store::DocKind::Table)
                .and_then(|id| w.store.file_path(id)) });
            let file = bg.spawn(async move {
                let path = path?;
                let meta = fdl_core::vfs::metadata(&path).ok()?;
                Some((path, meta.modified().ok()?, meta.len()))
            }).await;
            let seen = last_files.entry(w.entity_id()).or_default();
            if file == *seen { continue }
            let settled = cx.update(|cx| w.update(cx, |w, cx| { let _s = crate::devtools::span("refresh-external"); w.refresh_external(None, cx) }));
            #[cfg(feature = "devtools")]
            eprintln!("disk-poll: window {:?} looked at {:?}, settled {settled}", w.entity_id(), file.as_ref().map(|f| &f.0));
            if let (Some((p, ..)), Some((q, ..))) = (&file, &*seen) && p == q && !open_files.contains(p) { open_files.push(p.clone()); }
            *seen = if settled { file } else { None };
            soon |= !settled;
        }
        let mut changes = Changes { open_files, ..Default::default() };
        let mut settled_writes = true;
        if now != last {
            let changed: Vec<String> = now.iter().filter(|(k, s)| last.iter().any(|(l, t)| l == k && t != s)).map(|(k, _)| k.clone()).collect();
            let relisted = cx.update(|cx| {
                if entities.iter().any(|w| { let w = w.read(cx); w.rename.is_some() || w.move_dlg.is_some() || w.tree_writes_pending() }) { return false }
                let s = cx.global::<SharedStore>();
                if s.file_task_busy() || s.loading() { return false }
                entities.first().is_some_and(|w| w.update(cx, |w, cx| w.relist(changed.clone(), cx)))
            });
            settled_writes = relisted;
            if relisted {
                let wrote = writes(cx);
                changes.folders = changed.into_iter().map(|key| ChangedFolder {
                    wrote_here: wrote.get(&key) != last_writes.get(&key), key,
                }).collect();
                last = now;
            } else { soon = true }
        }
        if settled_writes { last_writes = writes(cx); }
        cx.update(|cx| crate::table::follow_folders(cx, &mut paths));
        if changes.folders.is_empty() && changes.open_files.is_empty() { continue }
        changes.paths = paths.replace(vec![]);
        cx.update(|cx| on_external_change(cx, &changes));
    }
}
