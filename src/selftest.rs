use crate::app::{View, Workspace};
use gpui::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use web_time::Instant;

const PHASE_ENV: &str = "OH_MY_NOTES_SELF_TEST";
const LEGACY_PHASE_ENV: &str = "OH_MY_NOTE_SELF_TEST";
const DIR_ENV: &str = "OH_MY_NOTES_SELF_TEST_DIR";
const LEGACY_DIR_ENV: &str = "OH_MY_NOTE_SELF_TEST_DIR";
const TIMEOUT_ENV: &str = "OH_MY_NOTES_SELF_TEST_TIMEOUT";
const LEGACY_TIMEOUT_ENV: &str = "OH_MY_NOTE_SELF_TEST_TIMEOUT";

const TITLE: &str = "Self-test 自检";
const BODY: &str = "Quick brown fox 敏捷的狐狸 selftestneedle";
const MARKDOWN: &str = "# Self-test 自检\n\nQuick brown fox 敏捷的狐狸 selftestneedle\n";
const COMMENT_TEXT: &str = "Self-test 评论 commentneedle";
const REPLY_TEXT: &str = "Self-test 回复 replyneedle";
const TABLE_NEEDLE: &str = "selftesttableneedle 数据行";
const RECOVERY_TITLE: &str = "Self-test recovery 恢复";
const RECOVERY_BODY: &str = "selftestrecoveryneedle 未保存正文";

fn phase() -> Option<u8> {
    static PHASE: OnceLock<Option<u8>> = OnceLock::new();
    *PHASE.get_or_init(|| fdl_core::app_dirs::env_var(PHASE_ENV, LEGACY_PHASE_ENV).and_then(|p| p.parse().ok()).filter(|p| (1..=2).contains(p)))
}

pub fn active() -> bool { phase().is_some() }

#[derive(Serialize, Deserialize, Clone)]
struct Outcome {
    name: String,
    ok: bool,
    ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    screenshot: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct PhaseReport { scenarios: Vec<Outcome>, running: Option<String>, done: bool }

#[derive(Serialize, Deserialize, Default)]
struct Carry { doc: String, folder: String, table: String, comment: String, entries: usize }

pub fn command() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != "--self-test" { return None }
    let Some(dir) = args.next().map(PathBuf::from) else {
        eprintln!("usage: oh_my_notes --self-test <empty directory> [report.json]");
        return Some(2);
    };
    let report = args.next().map(PathBuf::from).unwrap_or_else(|| dir.join("report.json"));
    Some(match drive(&dir, &report) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => { eprintln!("self-test: {e:#}"); 2 }
    })
}

fn drive(dir: &Path, report: &Path) -> anyhow::Result<bool> {
    if dir.exists() && std::fs::read_dir(dir)?.next().is_some() { anyhow::bail!("{} is not empty", dir.display()) }
    std::fs::create_dir_all(dir)?;
    let dir = std::path::absolute(dir)?;
    let library = dir.join("文档库 Library");
    let exe = std::env::current_exe()?;
    let timeout = fdl_core::app_dirs::env_var(TIMEOUT_ENV, LEGACY_TIMEOUT_ENV).and_then(|s| s.parse().ok()).unwrap_or(180);
    let start = Instant::now();
    let mut all = vec![];
    let mut ok = true;
    for phase in 1..=2u8 {
        let file = dir.join(format!("phase-{phase}.json"));
        let out = std::fs::File::create(dir.join(format!("phase-{phase}.log")))?;
        let mut child = std::process::Command::new(&exe)
            .env(PHASE_ENV, phase.to_string()).env(DIR_ENV, &dir).env("OH_MY_NOTES_HOME", &library)
            .env("OH_MY_NOTES_LOG_DIR", dir.join("logs"))
            .env("OH_MY_NOTES_FONT_DIR", dir.join("fonts"))
            .env("OH_MY_NOTES_CRASH_DIR", dir.join("crashes"))
            .env("OH_MY_NOTES_UPDATE_DIR", dir.join("updates"))
            .env_remove("OH_MY_NOTE_HOME")
            .env_remove("OH_MY_NOTE_LOG_DIR")
            .env_remove("OH_MY_NOTE_FONT_DIR")
            .env_remove("OH_MY_NOTE_CRASH_DIR")
            .env_remove("OH_MY_NOTE_UPDATE_DIR")
            .env_remove("OH_MY_NOTES_FOLDERS").env_remove("OH_MY_NOTE_FOLDERS")
            .env_remove("FDL_SCRIPT").env_remove("OH_MY_NOTES_UPDATE_URL").env_remove("OH_MY_NOTE_UPDATE_URL")
            .stdin(std::process::Stdio::null()).stdout(out.try_clone()?).stderr(out)
            .spawn()?;
        let t0 = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait()? { break Some(s) }
            if t0.elapsed() > Duration::from_secs(timeout) { let _ = child.kill(); let _ = child.wait(); break None }
            std::thread::sleep(Duration::from_millis(100));
        };
        let mut got: PhaseReport = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let clean = status.is_some_and(|s| s.success()) && got.done;
        if !clean {
            let why = match status { None => format!("launch {phase} hung for {timeout}s"), Some(s) => format!("launch {phase} ended ({s}) before finishing") };
            let tail = log_tail(&dir.join("logs"));
            let name = got.running.take().unwrap_or_else(|| format!("launch-{phase}"));
            got.scenarios.push(Outcome { name, ok: false, ms: t0.elapsed().as_millis() as u64, error: Some(format!("{why}\n{tail}")), screenshot: None });
        }
        ok &= clean && got.scenarios.iter().all(|s| s.ok);
        all.extend(got.scenarios);
        if !clean { break }
    }
    let key = fdl_core::store::library_key(&library);
    if let Some(local) = fdl_core::app_dirs::data_local() {
        let _ = std::fs::remove_dir_all(local.join(fdl_core::app_dirs::APP_DIR).join("recovery").join(&key));
        let _ = std::fs::remove_dir_all(local.join(fdl_core::app_dirs::LEGACY_APP_DIR).join("recovery").join(&key));
    }
    let json = serde_json::json!({
        "app": "oh-my-notes", "version": env!("CARGO_PKG_VERSION"), "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "exe": exe, "library": library, "ok": ok, "ms": start.elapsed().as_millis() as u64, "scenarios": all,
    });
    if let Some(p) = report.parent() { std::fs::create_dir_all(p)?; }
    std::fs::write(report, serde_json::to_vec_pretty(&json)?)?;
    for s in &all {
        println!("{} {:>6} ms  {}{}", if s.ok { "ok  " } else { "FAIL" }, s.ms, s.name, s.error.as_deref().map(|e| format!(": {e}")).unwrap_or_default());
    }
    println!("self-test {} in {} ms; report {}", if ok { "passed" } else { "FAILED" }, start.elapsed().as_millis(), report.display());
    Ok(ok)
}

fn log_tail(logs: &Path) -> String {
    let text = std::fs::read_to_string(logs.join("oh-my-notes.log")).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.iter().rposition(|l| l.contains("PANIC ")).unwrap_or(lines.len().saturating_sub(20));
    lines[from..lines.len().min(from + 8)].join("\n")
}

pub fn start(window: &mut Window, cx: &mut App) {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some(phase) = phase() else { return };
    let Some(dir) = fdl_core::app_dirs::env_os(DIR_ENV, LEGACY_DIR_ENV).map(PathBuf::from) else { return };
    if STARTED.swap(true, std::sync::atomic::Ordering::Relaxed) { return }
    let any = window.window_handle();
    let Some(ws) = any.downcast::<Workspace>() else { return };
    cx.spawn(async move |cx| {
        let mut run = Run { cx: cx.clone(), any, ws, file: dir.join(format!("phase-{phase}.json")), dir, report: PhaseReport::default(), carry: Carry::default() };
        if phase == 1 { run.phase1().await } else { run.phase2().await }
        run.report.done = true;
        run.save();
        cx.update(crate::app::quit);
    }).detach();
}

type Step = Result<(), String>;

struct Run {
    cx: AsyncApp,
    any: AnyWindowHandle,
    ws: WindowHandle<Workspace>,
    dir: PathBuf,
    file: PathBuf,
    report: PhaseReport,
    carry: Carry,
}

macro_rules! scenario {
    ($run:ident, $name:literal, $body:expr) => {{
        $run.report.running = Some($name.into());
        $run.save();
        let t0 = Instant::now();
        let r: Step = $body.await;
        let screenshot = r.is_err().then(|| $run.shot($name)).flatten();
        $run.report.running = None;
        $run.report.scenarios.push(Outcome { name: $name.into(), ok: r.is_ok(), ms: t0.elapsed().as_millis() as u64, error: r.err(), screenshot });
        $run.save();
    }};
}

impl Run {
    async fn phase1(&mut self) {
        scenario!(self, "first-launch-guides", self.first_launch());
        scenario!(self, "empty-pane-and-escape", self.empty_pane_and_escape());
        scenario!(self, "new-document-save", self.new_document());
        scenario!(self, "copy-as-markdown", self.copy_markdown());
        scenario!(self, "comment-add-and-persist", self.comment());
        scenario!(self, "search", self.search());
        scenario!(self, "import-markdown-and-folder", self.import());
        scenario!(self, "trash-and-restore", self.trash_restore());
        scenario!(self, "delete-open-folder", self.delete_open_folder());
        scenario!(self, "board-opens", self.board());
        scenario!(self, "table-opens-and-persists", self.table());
        scenario!(self, "update-check-and-signature", self.update());
        scenario!(self, "recovery-stages-unsaved", self.recovery_seed());
        self.carry.entries = self.ws(|w, _, _| w.entries.len()).unwrap_or(0);
        let _ = std::fs::write(self.dir.join("carry.json"), serde_json::to_vec(&self.carry).unwrap_or_default());
    }

    async fn phase2(&mut self) {
        self.carry = std::fs::read(self.dir.join("carry.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        scenario!(self, "reopen-keeps-content", self.reopen());
        scenario!(self, "recovery-restores-unsaved", self.recovery_verify());
    }

    fn save(&self) {
        if let Ok(b) = serde_json::to_vec_pretty(&self.report) { let _ = std::fs::write(&self.file, b); }
    }

    fn ws<R>(&mut self, f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R) -> Result<R, String> {
        self.ws.update(&mut self.cx, f).map_err(|e| format!("window gone: {e}"))
    }

    async fn until(&mut self, what: &str, secs: u64, mut f: impl FnMut(&mut Workspace, &mut Window, &mut Context<Workspace>) -> bool) -> Step {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            if self.ws(&mut f)? { return Ok(()) }
            self.draw();
            if Instant::now() > end {
                let said = self.ws(|w, _, _| match &w.status { crate::app::SaveStatus::Failed(m) => format!(" ({m})"), _ => String::new() }).unwrap_or_default();
                return Err(format!("timed out after {secs}s waiting for {what}{said}"))
            }
            self.cx.background_executor().timer(Duration::from_millis(20)).await;
        }
    }

    fn draw(&mut self) {
        let _ = self.any.update(&mut self.cx, |_, window, cx| if window.needs_draw() { window.draw(cx).clear(cx); });
    }

    fn render(&mut self) -> Result<image::RgbaImage, String> {
        let img = self.any.update(&mut self.cx, |_, window, cx| window.render_offscreen(cx)).map_err(|e| e.to_string())?.map_err(|e| format!("render: {e}"))?;
        let mut colors = std::collections::HashSet::new();
        for p in img.pixels().step_by(7) { colors.insert(p.0); if colors.len() > 16 { return Ok(img) } }
        Err(format!("the window rendered blank ({} colours)", colors.len()))
    }

    fn shot(&mut self, name: &str) -> Option<String> {
        let img = self.any.update(&mut self.cx, |_, window, cx| window.render_offscreen(cx)).ok()?.ok()?;
        let path = self.dir.join(format!("failed-{name}.png"));
        img.save(&path).ok()?;
        Some(path.to_string_lossy().into_owned())
    }

    fn type_text(&mut self, text: &str) -> Step {
        self.any.update(&mut self.cx, |_, window, cx| {
            for ch in text.chars() {
                let s = ch.to_string();
                window.dispatch_keystroke(Keystroke { modifiers: Modifiers::default(), key: if ch == ' ' { "space".into() } else { s.clone() }, key_char: Some(s) }, cx);
            }
        }).map_err(|e| e.to_string())
    }

    fn key(&mut self, stroke: &str) -> Step {
        let ks = crate::shortcuts::parse_key(stroke).map_err(|e| format!("{stroke}: {e:?}"))?;
        self.any.update(&mut self.cx, |_, window, cx| { window.dispatch_keystroke(ks, cx); }).map_err(|e| e.to_string())
    }

    fn entry_text(&mut self, id: &str) -> Result<String, String> {
        let id = id.to_string();
        self.ws(move |w, _, _| w.store.load(&id).map(|d| format!("{}\n{}", d.title.plain_text(), d.plain_text())).map_err(|e| format!("{e:#}")))?
    }

    fn file_of(&mut self, id: &str) -> Result<PathBuf, String> {
        let i = id.to_string();
        self.ws(move |w, _, _| { w.store.list(); w.store.file_path(&i) })?.ok_or_else(|| format!("no file for {id}"))
    }

    async fn first_launch(&mut self) -> Step {
        self.until("the guides in the list", 30, |w, _, _| !w.entries.is_empty()).await?;
        let root = crate::store::Store::active_dir();
        if !crate::guides::seeded(&root).map_err(|e| e.to_string())? { return Err("library not marked as seeded".into()) }
        let ids: Vec<String> = self.ws(|w, _, _| w.entries.iter().filter(|e| e.meta.folder.is_none()).map(|e| e.id.clone()).collect())?;
        if ids.len() < 3 { return Err(format!("only {} guide documents", ids.len())) }
        for id in &ids {
            let f = self.file_of(id)?;
            if !f.is_file() { return Err(format!("{} is missing", f.display())) }
        }
        self.render()?;
        Ok(())
    }

    async fn empty_pane_and_escape(&mut self) -> Step {
        self.until("empty default pane on launch", 5, |w, _, _| {
            w.view == View::Default && w.current.is_none() && w.folder_current.is_none() && w.editor.is_none()
        }).await?;
        let guide = self.ws(|w, _, _| w.entries.iter().find(|e| e.meta.folder.is_none()).map(|e| e.id.clone()))?.ok_or("no guide doc")?;
        let g = guide.clone();
        self.ws(move |w, window, cx| w.open(&g, window, cx))?;
        let g = guide.clone();
        self.until("guide document to open", 10, move |w, _, _| w.view == View::Doc && w.current.as_deref() == Some(&g) && w.editor.is_some()).await?;
        self.settle().await?;

        self.ws(|w, window, cx| w.open_search(window, cx))?;
        self.settle().await?;
        self.key("escape")?;
        let g = guide.clone();
        self.until("escape closes search without dismissing doc", 5, move |w, _, _| {
            !w.search_open && w.view == View::Doc && w.current.as_deref() == Some(&g)
        }).await?;

        self.ws(|w, window, cx| w.find_in_doc(false, window, cx))?;
        self.settle().await?;
        self.key("escape")?;
        let g = guide.clone();
        self.until("escape closes find without dismissing doc", 5, move |w, _, cx| {
            w.view == View::Doc
                && w.current.as_deref() == Some(&g)
                && w.editor.as_ref().is_some_and(|e| e.read(cx).find.is_none())
        }).await?;

        self.ws(|w, window, cx| {
            if let Some(ed) = w.editor.clone() {
                let focus = ed.read(cx).focus.clone();
                window.focus(&focus, cx);
                ed.update(cx, |e, cx| {
                    e.core.select_all();
                    cx.notify();
                });
            }
        })?;
        self.settle().await?;
        let had_selection = self.ws(|w, _, cx| w.editor.as_ref().is_some_and(|e| !e.read(cx).core.sel.is_collapsed()))?;
        if had_selection {
            self.key("escape")?;
            let g = guide.clone();
            self.until("escape collapses selection without dismissing doc", 5, move |w, _, cx| {
                w.view == View::Doc
                    && w.current.as_deref() == Some(&g)
                    && w.editor.as_ref().is_some_and(|e| e.read(cx).core.sel.is_collapsed())
            }).await?;
        }

        self.ws(|w, window, cx| w.toggle_focus(window, cx))?;
        self.settle().await?;
        self.key("escape")?;
        let g = guide.clone();
        self.until("escape leaves focus mode without dismissing doc", 5, move |w, _, _| {
            !w.focus_mode.on() && w.view == View::Doc && w.current.as_deref() == Some(&g)
        }).await?;

        self.key("escape")?;
        self.until("escape dismisses active document to empty pane", 5, |w, _, _| {
            w.view == View::Default && w.current.is_none() && w.editor.is_none() && w.folder_current.is_none()
        }).await?;
        self.settle().await?;
        self.render()?;
        if self.ws(|w, _, _| w.sidebar_here.is_some())? {
            return Err("sidebar_here remained set after dismissing doc".into());
        }

        let g = guide.clone();
        self.ws(move |w, window, cx| w.open(&g, window, cx))?;
        let g = guide.clone();
        self.until("reopening dismissed document", 10, move |w, _, _| w.view == View::Doc && w.current.as_deref() == Some(&g) && w.editor.is_some()).await?;

        let folder = self.ws(|w, _, _| w.default_folder())?.ok_or("no default folder")?;
        let f = folder.clone();
        self.ws(move |w, window, cx| w.open_folder(&f, window, cx))?;
        let f = folder.clone();
        self.until("folder page to open", 10, move |w, _, _| w.view == View::Folder && w.folder_current.as_deref() == Some(&f)).await?;
        self.settle().await?;
        self.key("escape")?;
        self.until("escape dismisses active folder to empty pane", 5, |w, _, _| {
            w.view == View::Default && w.folder_current.is_none() && w.current.is_none()
        }).await?;
        self.settle().await?;
        if self.ws(|w, _, _| w.sidebar_here.is_some())? {
            return Err("sidebar_here remained set after dismissing folder".into());
        }

        let f = folder.clone();
        self.ws(move |w, window, cx| w.open_folder(&f, window, cx))?;
        let f = folder.clone();
        self.until("reopening dismissed folder", 10, move |w, _, _| w.view == View::Folder && w.folder_current.as_deref() == Some(&f)).await?;
        self.settle().await?;
        self.key("escape")?;
        self.until("final escape returns to empty pane", 5, |w, _, _| {
            w.view == View::Default && w.folder_current.is_none() && w.current.is_none()
        }).await?;

        self.ws(|w, window, cx| {
            w.show_view(View::Settings, cx);
            w.start_recording("search", window, cx);
            w.theme_menu = Some("paper".into());
            w.lang_menu = Some(crate::settings::Lang::En);
            w.trash_days_menu = true;
            w.clear_active_pane(window, cx);
        })?;
        self.settle().await?;
        let leaked = self.ws(|w, _, _| {
            w.view != View::Default
                || w.shortcut_recording.is_some()
                || w.theme_menu.is_some()
                || w.lang_menu.is_some()
                || w.trash_days_menu
                || w.tabs.menu.is_some()
                || w.font_menu.is_some()
        })?;
        if leaked {
            return Err("clear_active_pane leaked shortcut recording or settings/trash menus".into());
        }
        Ok(())
    }

    async fn new_document(&mut self) -> Step {
        let before = self.ws(|w, _, _| w.entries.len())?;
        self.ws(|w, window, cx| w.create_doc(false, None, window, cx))?;
        self.until("the new document to open", 10, move |w, _, _| w.entries.len() > before && w.editor.is_some()).await?;
        let id = self.ws(|w, _, _| w.current.clone())?.ok_or("nothing open")?;
        self.type_text(TITLE)?;
        self.key("enter")?;
        self.type_text(BODY)?;
        self.until("the editor to have the text", 5, |w, _, cx| w.editor.as_ref().is_some_and(|e| e.read(cx).core.doc.plain_text().contains("selftestneedle"))).await?;
        self.until("the save", 10, |w, _, _| !w.unsaved).await?;
        let file = self.file_of(&id)?;
        let disk = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        if !disk.contains(TITLE) || !disk.contains(BODY) { return Err(format!("{} lacks the typed text:\n{disk}", file.display())) }
        self.carry.doc = id;
        Ok(())
    }

    async fn copy_markdown(&mut self) -> Step {
        let got = self.ws(|w, _, cx| {
            let e = w.editor.as_ref().ok_or("no open editor")?;
            let e = e.read(cx);
            let title = (!e.markdown).then(|| e.core.doc.title.plain_text());
            Ok::<_, String>(crate::markdown::clipboard(title.as_deref(), &e.core.doc.blocks, &crate::store::Store::active_dir()))
        })??;
        let got = got.replace("\r\n", "\n");
        if got != MARKDOWN { return Err(format!("expected {MARKDOWN:?}, got {got:?}")) }
        Ok(())
    }

    async fn comment(&mut self) -> Step {
        let doc = self.carry.doc.clone();
        if doc.is_empty() { return Err("no document to comment on".into()) }
        let tid = self.ws(|w, window, cx| {
            let e = w.editor.as_ref().ok_or("no open editor")?.clone();
            e.update(cx, |e, cx| {
                let tid = e.core.add_page_comment("SelfTest", fdl_core::model::RichText::plain(COMMENT_TEXT));
                if e.core.reply_comment(&tid, "SelfTest", fdl_core::model::RichText::plain(REPLY_TEXT)).is_none() {
                    return Err("reply_comment failed".to_string());
                }
                e.changed(window, cx);
                Ok(tid)
            })
        })??;
        self.until("the comment save", 10, |w, _, _| !w.unsaved).await?;
        let d = doc.clone();
        let t = tid.clone();
        let ok = self.ws(move |w, _, _| {
            let loaded = w.store.load(&d).map_err(|e| format!("{e:#}"))?;
            let thread = loaded.comments.iter().find(|c| c.id == t).ok_or("comment missing after save")?;
            let texts: Vec<String> = thread.replies.iter().map(|r| r.text.plain_text()).collect();
            if texts.len() < 2 || texts[0] != COMMENT_TEXT || texts[1] != REPLY_TEXT {
                return Err(format!("unexpected comment replies: {texts:?}"));
            }
            Ok::<_, String>(())
        })?;
        ok?;
        self.carry.comment = tid;
        Ok(())
    }

    async fn search(&mut self) -> Step {
        let doc = self.carry.doc.clone();
        for q in ["selftestneedle", "敏捷的狐狸"] {
            self.ws(move |w, window, cx| { w.open_search(window, cx); w.search.update(cx, |s, cx| s.set_text(q, cx)); })?;
            let d = doc.clone();
            self.until(&format!("a hit for {q}"), 5, move |w, _, cx| w.search_results(cx).iter().any(|e| e.id == d)).await?;
            self.ws(|w, window, cx| w.close_search(window, cx))?;
        }
        Ok(())
    }

    async fn import(&mut self) -> Step {
        let src = self.dir.join("导入 素材 Import");
        let file = src.join("单个 笔记.md");
        let folder = src.join("文件夹 Folder");
        let write = |p: &Path, s: &str| { std::fs::create_dir_all(p.parent().unwrap()).and_then(|_| std::fs::write(p, s)).map_err(|e| e.to_string()) };
        write(&file, "# 单个 笔记\n\nimportedfilemarker with **bold** and `code`.\n\n- one\n- two\n")?;
        write(&folder.join("甲 a.md"), "importedfoldermarkerA\n")?;
        write(&folder.join("子目录 Sub").join("乙 b.md"), "importedfoldermarkerB\n")?;
        let find = |marker: &'static str| move |w: &mut Workspace| w.entries.iter().find(|e| e.body.contains(marker)).map(|e| e.id.clone());
        self.ws(|w, window, cx| w.import_paths(std::slice::from_ref(&file), None, false, window, cx))?;
        self.until("the imported file", 15, move |w, _, _| !w.store.file_task_busy() && find("importedfilemarker")(w).is_some()).await?;
        self.ws(|w, window, cx| w.import_folder(&folder, None, false, window, cx))?;
        self.until("the imported folder", 15, move |w, _, _| !w.store.file_task_busy() && find("importedfoldermarkerA")(w).is_some() && find("importedfoldermarkerB")(w).is_some()).await?;
        let (one, a, b, dir) = self.ws(move |w, _, _| (
            find("importedfilemarker")(w), find("importedfoldermarkerA")(w), find("importedfoldermarkerB")(w),
            w.entries.iter().find(|e| e.meta.folder.as_deref() == Some("文件夹 Folder")).map(|e| e.id.clone()),
        ))?;
        let dir = dir.ok_or("no folder 文件夹 Folder in the library")?;
        for (id, marker) in [(one.clone(), "importedfilemarker"), (a, "importedfoldermarkerA"), (b.clone(), "importedfoldermarkerB")] {
            let id = id.ok_or(marker)?;
            let f = self.file_of(&id)?;
            let disk = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
            if !disk.contains(marker) { return Err(format!("{} lacks {marker}", f.display())) }
        }
        let bf = self.file_of(&b.unwrap())?;
        if !bf.parent().is_some_and(|p| p.ends_with(Path::new("文件夹 Folder").join("子目录 Sub"))) { return Err(format!("{} is not under 文件夹 Folder/子目录 Sub", bf.display())) }
        if !self.entry_text(one.as_deref().unwrap())?.contains("bold") { return Err("the imported file lost its text".into()) }
        self.carry.folder = dir;
        Ok(())
    }

    async fn trash_restore(&mut self) -> Step {
        self.until("idle file tasks", 10, |w, _, _| !w.store.file_task_busy() && !w.file_history.busy).await?;
        let id = self.ws(|w, _, _| w.entries.iter().find(|e| e.body.contains("importedfilemarker")).map(|e| e.id.clone()))?.ok_or("no imported file")?;
        let file = self.file_of(&id)?;
        let i = id.clone();
        self.ws(move |w, window, cx| w.delete_docs(std::slice::from_ref(&i), window, cx))?;
        let i = id.clone();
        self.until("the document in 回收站", 10, move |w, _, _| !w.store.file_task_busy() && w.trash.iter().any(|t| t.id == i) && !w.entries.iter().any(|e| e.id == i)).await?;
        if file.exists() { return Err(format!("{} is still in place after deleting", file.display())) }
        let i = id.clone();
        self.ws(move |w, _, cx| w.restore_doc(&i, cx))?;
        let i = id.clone();
        self.until("the restored document", 10, move |w, _, _| !w.store.file_task_busy() && w.entries.iter().any(|e| e.id == i) && !w.trash.iter().any(|t| t.id == i)).await?;
        let back = self.file_of(&id)?;
        if !std::fs::read_to_string(&back).is_ok_and(|s| s.contains("importedfilemarker")) { return Err(format!("{} not restored", back.display())) }
        Ok(())
    }

    async fn delete_open_folder(&mut self) -> Step {
        self.until("idle file tasks", 10, |w, _, _| !w.store.file_task_busy() && !w.file_history.busy).await?;
        let parent = self.carry.folder.clone();
        let p = parent.clone();
        let sub = self.ws(move |w, _, _| w.entries.iter().find(|e| e.meta.folder.as_deref() == Some("子目录 Sub") && e.meta.parent.as_deref() == Some(&p)).map(|e| e.id.clone()))?.ok_or("no 子目录 Sub")?;
        let s = sub.clone();
        self.ws(move |w, window, cx| w.open_folder(&s, window, cx))?;
        let s = sub.clone();
        self.until("the sub-folder's page", 10, move |w, _, _| w.view == View::Folder && w.folder_current.as_deref() == Some(&s)).await?;
        let s = sub.clone();
        self.ws(move |w, window, cx| w.delete_docs(std::slice::from_ref(&s), window, cx))?;
        let (s, p) = (sub.clone(), parent.clone());
        self.until("the folder it was in", 10, move |w, _, _| !w.store.file_task_busy() && !w.entries.iter().any(|e| e.id == s) && w.view == View::Folder && w.folder_current.as_deref() == Some(&p)).await?;
        Ok(())
    }

    async fn board(&mut self) -> Step {
        self.ws(|w, window, cx| w.create_board(None, window, cx))?;
        self.until("the board to open", 10, |w, _, cx| w.editor.as_ref().is_some_and(|e| { let e = e.read(cx); e.board_file && e.board_open() })).await?;
        self.settle().await?;
        let id = self.ws(|w, _, _| w.current.clone())?.ok_or("nothing open")?;
        if !self.file_of(&id)?.is_file() { return Err("no board file".into()) }
        self.render()?;
        Ok(())
    }

    async fn table(&mut self) -> Step {
        self.ws(|w, window, cx| w.create_table(None, window, cx))?;
        self.until("the table to open", 10, |w, _, cx| w.editor.as_ref().is_some_and(|e| { let e = e.read(cx); e.table_file && e.table_open() })).await?;
        self.settle().await?;
        let blank_id = self.ws(|w, _, _| w.current.clone())?.ok_or("nothing open")?;
        let blank_file = self.file_of(&blank_id)?;
        if !blank_file.is_file() { return Err("no sqlite table file".into()) }
        let loaded = fdl_core::table::sqlite::load(&blank_file).map_err(|e| format!("sqlite load: {e:#}"))?;
        if loaded.tables.is_empty() { return Err("blank sqlite database has no tables".into()) }
        self.render()?;

        let id = self.ws(|w, window, cx| {
            let mut doc = fdl_core::table::Doc::new(crate::table::blank_base());
            let tid = doc.base.tables[0].id;
            let fid = doc.base.tables[0].fields[0].id;
            doc.add_records(tid, None, 1, &[(fid, fdl_core::table::Value::Text(TABLE_NEEDLE.into()))]);
            let id = w.store.create_table_in("Self-test 数据表", &doc.base, None).map_err(|e| format!("{e:#}"))?;
            w.entries.set(w.store.list());
            w.sort();
            w.open(&id, window, cx);
            Ok::<_, String>(id)
        })??;
        let expected = id.clone();
        self.until("the populated table to open", 10, move |w, _, cx| w.current.as_deref() == Some(&expected) && w.editor.as_ref().is_some_and(|e| { let e = e.read(cx); e.table_file && e.table_open() })).await?;
        self.settle().await?;
        let file = self.file_of(&id)?;
        let base = fdl_core::table::sqlite::load(&file).map_err(|e| format!("sqlite reload: {e:#}"))?;
        let has_row = base.tables.iter().any(|t| t.records.iter().any(|r| r.cells.values().any(|v| matches!(v, fdl_core::table::Value::Text(s) if s == TABLE_NEEDLE))));
        if !has_row { return Err("inserted sqlite record missing".into()) }
        self.render()?;
        self.carry.table = id;
        Ok(())
    }

    async fn recovery_seed(&mut self) -> Step {
        self.ws(|w, _, _| {
            let mut doc = fdl_core::model::Document::default();
            doc.title = fdl_core::model::RichText::plain(RECOVERY_TITLE);
            doc.blocks.push(fdl_core::model::Block::text(RECOVERY_BODY));
            w.store.recover_later(None, &doc).map_err(|e| format!("{e:#}"))
        })??;
        Ok(())
    }

    async fn settle(&mut self) -> Step {
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            let dirty = self.any.update(&mut self.cx, |_, window, cx| { let d = window.needs_draw(); if d { window.draw(cx).clear(cx); } d }).map_err(|e| e.to_string())?;
            if !dirty || Instant::now() > end { return Ok(()) }
            self.cx.background_executor().timer(Duration::from_millis(16)).await;
        }
    }

    async fn update(&mut self) -> Step {
        let platform = crate::update::platform().ok_or("no update platform")?;
        if crate::update::GITHUB_LATEST_API != "https://api.github.com/repos/retvyn/oh-my-notes/releases/latest" {
            return Err(format!("unexpected GitHub Releases API endpoint: {}", crate::update::GITHUB_LATEST_API));
        }
        let (gh_url, gh_handle) = serve_github_release(1).map_err(|e| format!("local github release server: {e}"))?;
        let probed = self.cx.background_executor().spawn(async move {
            crate::update::probe_github_release(&gh_url, Some(platform), env!("CARGO_PKG_VERSION"))
        }).await.map_err(|e| format!("local github release probe failed: {e}"))?;
        let _ = gh_handle.join();
        let Some(rel) = probed else { return Err("local github release probe did not return newer release".into()) };
        if rel.version != UPDATE_VERSION || !rel.has_direct_asset() || !rel.can_self_update_for(Some(platform)) || !rel.asset_name.contains(platform) {
            return Err(format!("unexpected local github release probe result: {rel:?}"));
        }

        let name = crate::update::package_name(UPDATE_VERSION, platform);
        let signature = update_signature(&name).ok_or("no test signature for this platform")?;
        let url = serve_update(&name, &signature).map_err(|e| format!("local server: {e}"))?;
        let dir = self.dir.join("updates");
        crate::update::redirect(url, dir.clone());
        self.cx.update(|cx| crate::update::check(true, cx));
        let mut state = crate::update::State::Idle;
        self.until("the download", 50, |_, _, cx| { state = crate::update::state(cx); !matches!(state, crate::update::State::Checking | crate::update::State::Idle | crate::update::State::Downloading(_)) }).await?;
        match &state {
            crate::update::State::Failed(e) if e.ends_with("(signature)") => {}
            s => return Err(format!("a package signed by another key ended in {s:?}")),
        }
        let staged = dir.join(UPDATE_VERSION);
        if std::fs::read_dir(&staged).is_ok_and(|mut d| d.next().is_some()) { return Err(format!("the rejected package was kept in {}", staged.display())) }
        let key = minisign_verify::PublicKey::from_base64(UPDATE_KEY).map_err(|e| e.to_string())?;
        if !crate::update::signed(UPDATE_PACKAGE, &signature, &name, &key) { return Err("the test key does not verify the package".into()) }
        Ok(())
    }

    async fn reopen(&mut self) -> Step {
        if self.carry.doc.is_empty() { return Err("launch 1 made no document".into()) }
        let n = self.carry.entries;
        self.until("the library", 30, |w, _, _| !w.entries.is_empty()).await?;
        let have = self.ws(|w, _, _| w.entries.len())?;
        if have != n + 1 { return Err(format!("{have} entries after relaunch, expected {} ({n} plus 1 recovered)", n + 1)) }
        let (doc, folder, table, comment) = (self.carry.doc.clone(), self.carry.folder.clone(), self.carry.table.clone(), self.carry.comment.clone());
        if !self.ws(move |w, _, _| w.entries.iter().any(|e| e.id == folder))? { return Err("the imported folder is gone".into()) }
        let d = doc.clone();
        self.ws(move |w, window, cx| w.open(&d, window, cx))?;
        let d = doc.clone();
        self.until("the document to open", 10, move |w, _, _| w.current.as_deref() == Some(&d) && w.editor.is_some()).await?;
        let (text, comments_ok) = self.ws(move |w, _, cx| {
            let e = w.editor.as_ref()?;
            let c = &e.read(cx).core.doc;
            let text = format!("{}\n{}", c.title.plain_text(), c.plain_text());
            let ok = c.comments.iter().find(|t| t.id == comment).is_some_and(|t| {
                t.replies.len() >= 2 && t.replies[0].text.plain_text() == COMMENT_TEXT && t.replies[1].text.plain_text() == REPLY_TEXT
            });
            Some((text, ok))
        })?.unwrap_or_default();
        if !text.contains(TITLE) || !text.contains(BODY) { return Err(format!("reopened text: {text:?}")) }
        if !comments_ok { return Err("reopened document lost its comment thread or reply".into()) }
        self.render()?;

        if table.is_empty() { return Err("launch 1 made no sqlite table".into()) }
        let t = table.clone();
        self.ws(move |w, window, cx| w.open(&t, window, cx))?;
        let t = table.clone();
        self.until("the sqlite table to reopen", 10, move |w, _, cx| w.current.as_deref() == Some(&t) && w.editor.as_ref().is_some_and(|e| { let e = e.read(cx); e.table_file && e.table_open() })).await?;
        self.settle().await?;
        let table_file = self.file_of(&table)?;
        let base = fdl_core::table::sqlite::load(&table_file).map_err(|e| format!("sqlite reopen load: {e:#}"))?;
        let has_row = base.tables.iter().any(|tbl| tbl.records.iter().any(|r| r.cells.values().any(|v| matches!(v, fdl_core::table::Value::Text(s) if s == TABLE_NEEDLE))));
        if !has_row { return Err("reopened sqlite table lost its inserted row".into()) }
        self.render()?;
        Ok(())
    }

    async fn recovery_verify(&mut self) -> Step {
        let id = self.ws(|w, _, _| {
            w.entries.iter().find(|e| e.title.contains(RECOVERY_TITLE) && e.title.contains("(recovered copy)")).map(|e| e.id.clone())
        })?.ok_or("recovered copy missing after relaunch")?;
        let text = self.entry_text(&id)?;
        if !text.contains(RECOVERY_BODY) { return Err(format!("recovered document lost body: {text:?}")) }
        Ok(())
    }
}

const UPDATE_VERSION: &str = "99.0.0";
const UPDATE_PACKAGE: &[u8] = b"oh-my-notes self-test package\n";
const UPDATE_KEY: &str = "RWQ8xzBW01voSu02pr4wpQsL8K23hzMN6U3gruZKHVM5rxhXgZerq9l5";
const UPDATE_SIG: &str = "RUQ8xzBW01voSnLKnq4me8j83rIqBAKsdxe2xmAZwOkBzCOr8BQpYovsfwYCusKhBL+AZHr9Ry0oJ4ZuoWtJZ78b6QF5vxuo9w0=";
const UPDATE_GLOBAL: &[(&str, &str)] = &[
    ("oh-my-notes-99.0.0-macos-arm64.zip", "6rYRbFGUOHf+V+Z+7SjW7zp4vRGBXJ+85pYDBZXslW83xO3AF0YO86n64M4Shm+AvyzoxEucK6etmhgiWkYiDQ=="),
    ("oh-my-notes-99.0.0-macos-x86_64.zip", "HrdvrIlRR1p2Tq1CxCgmuncNY/UcbuCPpbNcp8gCOj4zAnrLfqBkRWbQAuD/dzWY0XZjMWURWWeRUSPLYp2zCg=="),
    ("oh-my-notes-99.0.0-windows-x64-setup.exe", "nGJLvs96PiaBFz9QF7PzCcfZ1xyG3Ez9U4J2nYLXvLuT/Fz88s83CmQUD3M+E6AbGCAi/Gz/Y/TnrKtx150lAA=="),
    ("oh-my-notes-99.0.0-windows-arm64-setup.exe", "9mdv2O57cNNZwlJXqcuzVRFxLemFHNbS19dLCMfpqlLI46kbk3wq1klGEARN9gJiA6x7RzRgH3KA57dHRrmgBw=="),
];

fn update_signature(name: &str) -> Option<String> {
    let (_, global) = UPDATE_GLOBAL.iter().find(|(n, _)| *n == name)?;
    Some(format!("untrusted comment: signature from minisign secret key\n{UPDATE_SIG}\ntrusted comment: {name}\n{global}\n"))
}

fn serve_update(name: &str, signature: &str) -> std::io::Result<String> {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", listener.local_addr()?);
    let platform = crate::update::platform().unwrap_or_default();
    let manifest = serde_json::json!({ "version": UPDATE_VERSION, "url": format!("{base}/v{UPDATE_VERSION}/{name}"), "size": UPDATE_PACKAGE.len(), "signature": signature }).to_string();
    let files = [(format!("/update-{platform}.json"), manifest.into_bytes()), (format!("/v{UPDATE_VERSION}/{name}"), UPDATE_PACKAGE.to_vec())];
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = vec![0u8; 4096];
            let mut got = 0;
            while got < buf.len() && !buf[..got].windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf[got..]) { Ok(0) | Err(_) => break, Ok(n) => got += n }
            }
            let req = String::from_utf8_lossy(&buf[..got]);
            let path = req.split_whitespace().nth(1).unwrap_or("").split('?').next().unwrap_or("");
            let reply = match files.iter().find(|(p, _)| p == path) {
                Some((_, body)) => [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes(), body.clone()].concat(),
                None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            };
            let _ = stream.write_all(&reply);
        }
    });
    Ok(base)
}

fn serve_github_release(requests: usize) -> std::io::Result<(String, std::thread::JoinHandle<()>)> {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/repos/retvyn/oh-my-notes/releases/latest", listener.local_addr()?);
    let digest = format!("sha256:{}", "a".repeat(64));
    let body = serde_json::json!({
        "tag_name": format!("v{UPDATE_VERSION}"),
        "html_url": format!("{}/tag/v{UPDATE_VERSION}", crate::update::RELEASES_URL),
        "body": "## Highlights\n- Local self-test release notes",
        "draft": false,
        "prerelease": false,
        "assets": [
            { "name": format!("oh-my-notes-{UPDATE_VERSION}-macos-arm64.dmg"), "size": 12345, "digest": digest, "browser_download_url": format!("{}/download/v{UPDATE_VERSION}/oh-my-notes-{UPDATE_VERSION}-macos-arm64.dmg", crate::update::RELEASES_URL) },
            { "name": format!("oh-my-notes-{UPDATE_VERSION}-macos-arm64.zip"), "size": 12345, "digest": digest, "browser_download_url": format!("{}/download/v{UPDATE_VERSION}/oh-my-notes-{UPDATE_VERSION}-macos-arm64.zip", crate::update::RELEASES_URL) },
            { "name": format!("oh-my-notes-{UPDATE_VERSION}-macos-x86_64.dmg"), "size": 12345, "digest": digest, "browser_download_url": format!("{}/download/v{UPDATE_VERSION}/oh-my-notes-{UPDATE_VERSION}-macos-x86_64.dmg", crate::update::RELEASES_URL) },
            { "name": format!("oh-my-notes-{UPDATE_VERSION}-macos-x86_64.zip"), "size": 12345, "digest": digest, "browser_download_url": format!("{}/download/v{UPDATE_VERSION}/oh-my-notes-{UPDATE_VERSION}-macos-x86_64.zip", crate::update::RELEASES_URL) },
            { "name": format!("oh-my-notes-{UPDATE_VERSION}-windows-x64-setup.exe"), "size": 12345, "digest": digest, "browser_download_url": format!("{}/download/v{UPDATE_VERSION}/oh-my-notes-{UPDATE_VERSION}-windows-x64-setup.exe", crate::update::RELEASES_URL) },
            { "name": format!("oh-my-notes-{UPDATE_VERSION}-windows-x64-portable.zip"), "size": 12345, "digest": digest, "browser_download_url": format!("{}/download/v{UPDATE_VERSION}/oh-my-notes-{UPDATE_VERSION}-windows-x64-portable.zip", crate::update::RELEASES_URL) },
            { "name": format!("oh-my-notes-{UPDATE_VERSION}-windows-arm64-setup.exe"), "size": 12345, "digest": digest, "browser_download_url": format!("{}/download/v{UPDATE_VERSION}/oh-my-notes-{UPDATE_VERSION}-windows-arm64-setup.exe", crate::update::RELEASES_URL) },
            { "name": format!("oh-my-notes-{UPDATE_VERSION}-windows-arm64-portable.zip"), "size": 12345, "digest": digest, "browser_download_url": format!("{}/download/v{UPDATE_VERSION}/oh-my-notes-{UPDATE_VERSION}-windows-arm64-portable.zip", crate::update::RELEASES_URL) }
        ]
    }).to_string().into_bytes();
    let handle = std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten().take(requests) {
            let mut buf = vec![0u8; 4096];
            let mut got = 0;
            while got < buf.len() && !buf[..got].windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf[got..]) { Ok(0) | Err(_) => break, Ok(n) => got += n }
            }
            let reply = [format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes(), body.clone()].concat();
            let _ = stream.write_all(&reply);
        }
    });
    Ok((url, handle))
}

#[cfg(test)]
mod tests {
    use super::{UPDATE_GLOBAL, UPDATE_KEY, UPDATE_PACKAGE, UPDATE_VERSION, serve_github_release, update_signature};

    #[test]
    fn selftest_update_signatures_verify_for_all_four_platforms() {
        let key = minisign_verify::PublicKey::from_base64(UPDATE_KEY).unwrap();
        let expected = [
            crate::update::package_name(UPDATE_VERSION, "macos-arm64"),
            crate::update::package_name(UPDATE_VERSION, "macos-x86_64"),
            crate::update::package_name(UPDATE_VERSION, "windows-x64"),
            crate::update::package_name(UPDATE_VERSION, "windows-arm64"),
        ];
        assert_eq!(UPDATE_GLOBAL.len(), expected.len());
        for name in expected {
            let sig = update_signature(&name).unwrap_or_else(|| panic!("missing signature for {name}"));
            assert!(crate::update::signed(UPDATE_PACKAGE, &sig, &name, &key), "invalid signature for {name}");
        }
    }

    #[test]
    fn selftest_github_releases_mock_verifies_all_four_platforms() {
        assert_eq!(crate::update::GITHUB_LATEST_API, "https://api.github.com/repos/retvyn/oh-my-notes/releases/latest");
        assert_eq!(crate::update::RELEASES_LATEST_URL, "https://github.com/retvyn/oh-my-notes/releases/latest");
        let (url, handle) = serve_github_release(5).unwrap();
        for (plat, expected_asset) in [
            ("macos-arm64", format!("oh-my-notes-{UPDATE_VERSION}-macos-arm64.zip")),
            ("macos-x86_64", format!("oh-my-notes-{UPDATE_VERSION}-macos-x86_64.zip")),
            ("windows-x64", format!("oh-my-notes-{UPDATE_VERSION}-windows-x64-setup.exe")),
            ("windows-arm64", format!("oh-my-notes-{UPDATE_VERSION}-windows-arm64-setup.exe")),
        ] {
            let m = crate::update::probe_github_release(&url, Some(plat), "0.0.1").unwrap().expect("newer release");
            assert_eq!(m.version, UPDATE_VERSION);
            assert_eq!(m.asset_name, expected_asset);
            assert!(m.has_direct_asset());
            assert!(m.can_self_update_for(Some(plat)));
            assert_eq!(m.notes, "Highlights\n- Local self-test release notes");
        }
        assert_eq!(crate::update::probe_github_release(&url, Some("macos-arm64"), UPDATE_VERSION).unwrap(), None);
        handle.join().unwrap();
    }
}
