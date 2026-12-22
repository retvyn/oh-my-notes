use super::*;
use crate::cloud::Keep;
use crate::design::{Button, ButtonSize, R, StatusDot, color, geo};
use fdl_core::merge_file::{self, Kind};
use fdl_core::model::{Block, BlockId, Document};
use fdl_core::remote::cloud::conflict::Conflict;
use gpui::prelude::FluentBuilder;

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Whole,
    Head,
    Blocks { parent: Vec<usize>, start: usize, len: usize, ours: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub record: PathBuf,
    pub device: String,
    pub place: Place,
    pub theirs: String,
    pub places: usize,
    pub reverse: bool,
    pub outside: bool,
    pub stale: bool,
}

fn blocks_text(blocks: &[Block]) -> String {
    blocks.iter().map(fdl_core::block_ref::text_of).filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

fn fragment(blocks: &[Block]) -> String { fdl_core::docxml::serialize(&Document { blocks: blocks.to_vec(), ..Default::default() }) }

pub fn outside_name(who: &str) -> String {
    match who {
        "另一个程序" | "其他程序" => crate::settings::tr("另一个程序", "another app").to_string(),
        "命令行" => crate::settings::tr("命令行", "the command line").to_string(),
        w => w.to_string(),
    }
}

pub fn bars(records: &[(PathBuf, Conflict)]) -> Vec<Bar> {
    let mut out = vec![];
    for (file, c) in records {
        let blocks: Vec<_> = c.regions.iter().filter(|r| !r.head).collect();
        let places = c.regions.len().max(1);
        let bar = |place, theirs| Bar { record: file.clone(), device: outside_name(&c.theirs_device), place, theirs, places, reverse: c.reverse, outside: c.outside, stale: false };
        if c.regions.is_empty() {
            let theirs = merge_file::parse_doc(&c.theirs, Kind::of_name(&c.path)).map(|d| blocks_text(&d.blocks)).unwrap_or_else(|| String::from_utf8_lossy(&c.theirs).into_owned());
            out.push(bar(Place::Whole, theirs));
            continue;
        }
        if c.regions.iter().any(|r| r.head) {
            let title = merge_file::parse_doc(&c.theirs, Kind::of_name(&c.path)).map(|d| d.title.text).unwrap_or_default();
            out.push(bar(Place::Head, title));
        }
        for r in blocks {
            let theirs = if r.theirs.is_empty() { String::new() } else { fdl_core::docxml::parse(&r.theirs).map(|d| blocks_text(&d.blocks)).unwrap_or_default() };
            out.push(bar(Place::Blocks { parent: r.parent.clone(), start: r.start, len: r.len, ours: r.ours.clone() }, theirs));
        }
    }
    out
}

pub fn locate(doc: &Document, place: &Place) -> Option<(BlockId, bool)> {
    let Place::Blocks { parent, start, len, ours } = place else { return None };
    let mut list = &doc.blocks;
    for &i in parent { list = &list.get(i)?.children }
    let at = if list.get(*start..start + len).is_some_and(|bs| fragment(bs) == *ours) { Some(*start) }
        else if *len == 0 { Some((*start).min(list.len())) }
        else { (0..=list.len().saturating_sub(*len)).filter(|&i| fragment(&list[i..i + len]) == *ours).min_by_key(|&i| i.abs_diff(*start)) }
        .unwrap_or((*start).min(list.len()));
    match list.get(at) {
        Some(b) => Some((b.id, false)),
        None => list.last().map(|b| (b.id, true)),
    }
}

pub fn found(doc: &Document, place: &Place) -> bool {
    let Place::Blocks { parent, start, len, ours } = place else { return true };
    if *len == 0 { return true }
    let mut list = &doc.blocks;
    for &i in parent { match list.get(i) { Some(b) => list = &b.children, None => return false } }
    list.get(*start..start + len).is_some_and(|bs| fragment(bs) == *ours) || (0..=list.len().saturating_sub(*len)).any(|i| i + len <= list.len() && fragment(&list[i..i + len]) == *ours)
}

thread_local! {
    static NARROW: std::cell::RefCell<std::collections::HashMap<SharedString, bool>> = Default::default();
}

pub fn bar_el(id: impl Into<SharedString>, bar: &Bar, open: bool, can_edit: bool, pick: impl Fn(Keep, &mut Window, &mut App) + 'static, fold: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
    let id: SharedString = id.into();
    let g = geo();
    let dev = bar.device.clone();
    let d = dev.as_str();
    let text = if bar.stale && bar.reverse { crate::localized_format!("这篇文档有一处换成了 {} 的修改", "Part of this document was changed to {}’s edit", d) }
    else if bar.stale && bar.outside { crate::localized_format!("{} 也改了这篇文档的一处", "{} changed part of this document too", d) }
    else if bar.stale { crate::localized_format!("这篇文档有一处在 {} 上也改过", "Part of this document was also changed on {}", d) }
    else if bar.reverse { match &bar.place {
        Place::Whole => crate::localized_format!("这个文件换成了 {} 的版本", "This file was changed to {}’s version", d),
        Place::Head => crate::localized_format!("标题、图标或封面换成了 {} 的修改", "The title, icon or cover was changed to {}’s edit", d),
        Place::Blocks { len: 0, .. } => crate::localized_format!("这里的内容在 {} 上删掉了", "What was here was removed on {}", d),
        Place::Blocks { .. } => crate::localized_format!("这里换成了 {} 的修改", "This part was changed to {}’s edit", d),
    } } else if bar.outside {
        let cap: String = d.chars().take(1).flat_map(char::to_uppercase).chain(d.chars().skip(1)).collect();
        let d = cap.as_str();
        match &bar.place {
        Place::Whole => crate::localized_format!("{} 也改了这个文件", "{} changed this file too", d),
        Place::Head => crate::localized_format!("{} 也改了标题、图标或封面", "{} changed the title, icon or cover too", d),
        Place::Blocks { len: 0, .. } => crate::localized_format!("这里删掉的内容 {} 改过", "{} changed what was removed here", d),
        Place::Blocks { .. } => crate::localized_format!("这一段 {} 也改了", "{} changed this part too", d),
    } } else { match &bar.place {
        Place::Whole => crate::localized_format!("这个文件在 {} 上也改过", "This file was also changed on {}", d),
        Place::Head => crate::localized_format!("标题、图标或封面在 {} 上也改过", "The title, icon or cover was also changed on {}", d),
        Place::Blocks { len: 0, .. } => crate::localized_format!("这里删掉的内容在 {} 上改过", "What was removed here was changed on {}", d),
        Place::Blocks { .. } => crate::localized_format!("这一段在 {} 上也改过", "This part was also changed on {}", d),
    } };
    let more = (bar.places > 1).then(|| crate::localized_count!(bar.places, "选择会用于这篇文档的全部 {} 处", "Your choice applies to all {} place in this document", "Your choice applies to all {} places in this document", bar.places));
    let pick = std::rc::Rc::new(pick);
    let button = |n: &str, label: String, keep: Keep, primary: bool| {
        let pick = pick.clone();
        let b = if primary { Button::primary(SharedString::from(format!("{id}-{n}"))) } else { Button::outline(SharedString::from(format!("{id}-{n}"))) };
        b.sized(ButtonSize::Sm).label(label).on_click(move |_, window, cx| pick(keep, window, cx))
    };
    let removed = matches!(bar.place, Place::Blocks { len: 0, .. });
    let has_theirs = !bar.theirs.trim().is_empty();
    let version = if bar.reverse { tr("我的版本", "My version").to_string() } else { crate::localized_format!("{} 的版本", "{}’s version", dev) };
    let narrow = NARROW.with(|n| n.borrow().get(&id).copied().unwrap_or(false));
    let fold = std::rc::Rc::new(fold);
    let fold_btn = { let (id, version, fold) = (id.clone(), version.clone(), fold.clone()); move || Button::ghost(SharedString::from(format!("{id}-fold"))).sized(ButtonSize::Xs).icon_end(if open { "chevron-down" } else { "chevron-right" })
        .label(version.clone()).on_click({ let fold = fold.clone(); move |_, window, cx| fold(window, cx) }) };
    let toggle_end = |d: Div| d.when(has_theirs && narrow, |d| d.child(div().ml_auto().child(fold_btn())));
    div().id(id.clone()).w_full().my(px(6.)).px(px(14.)).py(px(10.)).rounded(px(R - 2.)).bg(color::warning_soft()).flex().flex_col().gap(px(8.))
        .font_family(crate::theme::ui_family()).text_size(px(g.text)).line_height(px(g.text * 1.5)).text_color(color::foreground())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child({
            let (key, sentence, toggle) = (id.clone(), text.clone(), version.clone());
            canvas(move |b, window, _| {
                let mut style = window.text_style();
                style.font_family = crate::theme::ui_family().into();
                let w = |t: &str, size: f32, weight: FontWeight| { let mut st = style.clone(); st.font_weight = weight; let t: SharedString = t.to_string().into(); let runs = [st.to_run(t.len())]; f32::from(window.text_system().shape_line(t, px(size), &runs, None).width) };
                let need = w(&sentence, g.text, FontWeight::MEDIUM) + if has_theirs { w(&toggle, g.text_xs, FontWeight::NORMAL) + 40. } else { 0. } + 16. + 28.;
                let narrow = f32::from(b.size.width) < need;
                if NARROW.with(|n| n.borrow_mut().insert(key.clone(), narrow)) != Some(narrow) { window.refresh() }
            }, |_, _, _, _| {}).absolute().inset_0()
        })
        .relative()
        .child(div().flex().items_center().gap(px(8.))
            .child(StatusDot::new())
            .child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).child(crate::ui::ui_para(text)))
            .when(has_theirs && !narrow, |d| d.child(fold_btn())))
        .when_some(more, |d, m| d.child(div().text_size(px(g.text_xs)).line_height(px(crate::design::text::xs_line())).text_color(color::muted_foreground()).child(m)))
        .when(open && has_theirs, |d| d.child(div().px(px(12.)).py(px(8.)).rounded(px(R - 4.)).bg(color::card()).text_color(color::muted_foreground()).whitespace_normal()
            .child(crate::ui::ui_para(bar.theirs.chars().take(2000).collect::<String>()))))
        .when(bar.reverse, |d| d.child(toggle_end(div().flex().flex_wrap().items_center().gap(px(8.))
            .child(button("mine", tr("知道了", "Got it").to_string(), Keep::Mine, false))
            .when(can_edit, |d| d
                .child(button("theirs", tr("恢复我的", "Restore mine").to_string(), Keep::Theirs, false))
                .when(!removed, |d| d.child(button("both", tr("都保留", "Keep both").to_string(), Keep::Both, false)))))))
        .when(!bar.reverse, |d| d.child(toggle_end(div().flex().flex_wrap().items_center().gap(px(8.))
            .child(button("mine", if removed { tr("保持删除", "Keep it removed").to_string() } else if bar.outside { tr("保留我的", "Keep mine").to_string() } else { tr("保留这台设备的", "Keep this device’s").to_string() }, Keep::Mine, false))
            .when(can_edit, |d| d
                .child(button("theirs", if removed { crate::localized_format!("恢复 {} 的", "Restore {}’s", dev) } else { crate::localized_format!("用 {} 的", "Use {}’s", dev) }, Keep::Theirs, false))
                .when(!removed, |d| d.child(button("both", tr("都保留", "Keep both").to_string(), Keep::Both, false)))))))
}

impl Workspace {
    pub(crate) fn sync_conflicts(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.clone() else { self.conflicts_for = None; return };
        let Some(id) = self.current.clone() else { return };
        let count = self.conflict_count(&id, cx);
        let now = Some((id.clone(), count));
        if self.conflicts_for == now { return }
        self.conflicts_for = now;
        let records = self.conflict_records(&id, count);
        ed.update(cx, |e, cx| e.set_cloud_bars(bars(&records), cx));
    }

    fn conflict_roots(&self, id: &str) -> Vec<(String, String)> {
        let Some(file) = self.store.file_path(id) else { return vec![] };
        self.store.top_keys_dirs().into_iter().filter_map(|(k, dir)| file.strip_prefix(&dir).ok().map(|r| (k, r.to_string_lossy().replace('\\', "/")))).collect()
    }

    fn conflict_count(&self, id: &str, cx: &App) -> usize {
        self.conflict_roots(id).iter().map(|(k, _)| Cloud::folder(k, cx).map_or(0, |f| f.conflicts)).sum()
    }

    fn conflict_records(&self, id: &str, count: usize) -> Vec<(PathBuf, Conflict)> {
        let mut records = vec![];
        for (key, rel) in self.conflict_roots(id) {
            if count > 0 { for r in Cloud::conflicts(&key, &rel) { if !records.iter().any(|(f, _)| *f == r.0) { records.push(r) } } }
            for r in fdl_core::remote::cloud::conflict::load(&fdl_core::store::local_data_dir(), &key, &rel) {
                if !records.iter().any(|(f, _)| *f == r.0) { records.push(r) }
            }
        }
        records
    }

    pub(crate) fn take_outside_merge(&mut self, id: &str, cx: &mut Context<Self>) {
        let Ok(Some(m)) = self.store.with(Some(id), |s| Ok(s.take_outside_merge(id))) else { return };
        let install = |w: &mut Self, cx: &mut Context<Self>| if let Some(ed) = &w.editor { ed.update(cx, |e, cx| e.receive_external(&m.doc, cx)); };
        install(self, cx);
        let mut parked = self.parked_editors(id);
        for peer in Self::other_workspaces(cx) {
            parked.extend(peer.read(cx).parked_editors(id));
            if peer.read(cx).current.as_deref().is_some_and(|c| self.store.same_file(c, id)) { peer.update(cx, install); }
        }
        for ed in parked { ed.update(cx, |e, cx| e.receive_external(&m.doc, cx)); }
        self.refresh_conflict_bars(id, cx);
        let by = outside_name(&m.by);
        let t = if m.conflicts == 0 { crate::localized_format!("已合并{}的改动", "Merged the change from {}", by) }
            else { crate::localized_format!("已合并{}的改动，有 {} 处两边都改了", "Merged the change from {}; {} places changed on both sides", by, m.conflicts) };
        self.show_toast_kind(crate::ui::ToastKind::Info, &t, cx);
    }

    pub(crate) fn refresh_conflict_bars(&mut self, id: &str, cx: &mut Context<Self>) {
        self.conflicts_for = None;
        self.sync_conflicts(cx);
        let count = self.conflict_count(id, cx);
        let records = self.conflict_records(id, count);
        let mut parked = self.parked_editors(id);
        for peer in Self::other_workspaces(cx) {
            parked.extend(peer.read(cx).parked_editors(id));
            if peer.read(cx).current.as_deref().is_some_and(|c| self.store.same_file(c, id)) { peer.update(cx, |w, cx| { w.conflicts_for = None; w.sync_conflicts(cx) }) }
        }
        for ed in parked { ed.update(cx, |e, cx| e.set_cloud_bars(bars(&records), cx)) }
    }

    pub(crate) fn resolve_conflict(&mut self, record: PathBuf, keep: Keep, cx: &mut Context<Self>) {
        if !self.flush(cx) { self.confirm = Some(crate::app::Confirm::SaveFailed); cx.notify(); return }
        if self.resolve_local_conflict(&record, keep) { if let Some(id) = self.current.clone() { self.refresh_conflict_bars(&id, cx) } cx.notify(); return }
        Cloud::resolve(&record, keep, cx);
        self.conflicts_for = None;
        cx.notify();
    }

    fn resolve_local_conflict(&mut self, record: &std::path::Path, keep: Keep) -> bool {
        use fdl_core::remote::cloud::conflict::{self, Pick};
        if !record.starts_with(fdl_core::store::local_data_dir().join("roots")) { return false }
        let Some(key) = record.ancestors().nth(3).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()) else { return false };
        let Some(dir) = self.store.top_keys_dirs().into_iter().find(|(k, _)| *k == key).map(|(_, d)| d) else { return false };
        let Ok(c) = std::fs::read(record).map_err(anyhow::Error::from).and_then(|b| Ok(serde_json::from_slice::<Conflict>(&b)?)) else { return false };
        if !c.outside { return false }
        let pick = match keep { Keep::Mine => Pick::Mine, Keep::Theirs => Pick::Theirs, Keep::Both => Pick::Both };
        use fdl_core::remote::engine::Folder;
        let folder = fdl_core::remote::engine::Dir(dir);
        let current = folder.read(&c.path).unwrap_or_default();
        if fdl_core::doc_crypto::is_encrypted_bytes(&current)
            && !fdl_core::doc_crypto::is_encrypted_bytes(&c.theirs)
            && pick != Pick::Mine
        {
            crate::logging::write(&format!("conflict: refusing plaintext overwrite of encrypted {}", c.path));
            return true;
        }
        if let Some(bytes) = conflict::apply(&current, &c, pick) && let Err(e) = folder.write(&c.path, &bytes) {
            crate::logging::write(&format!("conflict: writing {}: {e:#}", c.path));
            return true
        }
        let _ = conflict::resolve(record);
        true
    }
}
