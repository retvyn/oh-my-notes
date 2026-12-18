use super::*;
use crate::design::{Notice, Popover, Spinner, StatusDot, color, icon};
use crate::ui::TipExt;
use crate::design::Pointer;
use gpui::prelude::FluentBuilder as _;

thread_local! {
    static SYNCING: std::cell::RefCell<std::collections::HashMap<String, web_time::Instant>> = Default::default();
}

pub const SLOT: f32 = 18.;

pub fn tip(f: &FolderSync) -> Option<String> { f.library.as_ref().map(|_| state_line(f)) }

pub const SETTLE: std::time::Duration = std::time::Duration::from_secs(2);

pub fn mark(f: &FolderSync, open: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static, settings: impl Fn(&mut Window, &mut App) + 'static) -> Option<AnyElement> {
    if f.library.is_none() && !matches!(f.state, SyncState::Attention(Reason::LocalOnly)) { return None }
    let id = SharedString::from(format!("sync-mark-{}", f.key));
    let settings = std::rc::Rc::new(settings);
    let slot = || { let go = settings.clone(); div().id(id.clone()).size(px(SLOT)).flex_none().flex().items_center().justify_center()
        .cursor_control().rounded(px(5.)).hover(|s| s.bg(crate::theme::Theme::sidebar_hover()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| { cx.stop_propagation(); go(window, cx) }) };
    let line = state_line(f);
    Some(match &f.state {
        SyncState::Syncing { phase: Phase::FirstDownload, .. } => slot().child(icon("cloud-download", 12., color::muted_foreground())).tip(&line, None).into_any_element(),
        SyncState::Syncing { .. } => slot().child(Spinner::new(12.).id(SharedString::from(format!("{id}-spin")))).tip(&line, None).into_any_element(),
        SyncState::Paused { .. } => slot().child(icon("sync-ring", 12., color::muted_foreground())).tip(&line, None).into_any_element(),
        SyncState::Offline => slot().child(icon("cloud-slash", 12., color::muted_foreground())).tip(&line, None).into_any_element(),
        SyncState::Attention(r) => {
            let at = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
            let set = at.clone();
            let dot_tip: String = match r {
                Reason::Locked => tr("本机文件完好，只是这台设备还不能同步这个加密文件夹", "Local files are safe; this device can’t sync this encrypted folder yet").into(),
                Reason::Missing { files } => super::missing_line(files.len()),
                _ => tr("需要处理", "Needs attention").into(),
            };
            let missing = matches!(r, Reason::Missing { .. });
            slot().relative().child(StatusDot::new().size(px(7.)).when(missing, |d| d.color(color::warning())))
            .child(canvas(move |b, _, _| set.set(b), |_, _, _, _| {}).absolute().inset_0())
            .tip(&dot_tip, None)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| { cx.stop_propagation(); let b = at.get(); open(point(b.left(), b.bottom() + px(4.)), window, cx) })
            .into_any_element()
        }
        _ => return None,
    })
}

pub fn cloud_tip(encrypted: bool) -> &'static str {
    if encrypted { tr("已同步到云端 · 端到端加密", "Synced to the cloud · End-to-end encrypted") } else { tr("已同步到云端", "Synced to the cloud") }
}

pub fn cloud(f: &FolderSync, encrypted: bool, alpha: f32) -> Stateful<Div> {
    div().id(SharedString::from(format!("sync-cloud-{}", f.key))).size(px(CLOUD_W)).flex_none().flex().items_center().justify_center()
        .opacity(alpha).child(icon("cloud", 14., color::muted_foreground())).tip(cloud_tip(encrypted), None)
}

pub const CLOUD_W: f32 = 24.;

pub fn explain(f: &FolderSync, quota: Option<u64>, on: &OnAct) -> Popover {
    let (text, fixes) = attention(f, quota).unwrap_or_default();
    let id = format!("sync-pop-{}", f.key);
    let mut n = Notice::new(text).title(f.name.clone()).plain();
    for b in fix_buttons(&id, fixes, on) { n = n.action(b); }
    Popover::new(SharedString::from(id)).padded().w(px(crate::design::menu_w::LG + 32.)).child(n)
}

impl Workspace {
    pub(crate) fn render_cloud_pop(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some((key, pos)) = self.cloud_pop.clone() {
            let s = Cloud::status(cx);
            let f = s.folders.iter().find(|f| f.key == key && matches!(f.state, SyncState::Attention(_)))?.clone();
            let quota = s.usage.map(|u| u.quota);
            let on = self.cloud_on(cx);
            let pop = explain(&f, quota, &on).occlude().on_mouse_down_out(cx.listener(|w, _, _, cx| { w.cloud_pop = None; cx.notify(); }));
            return Some(deferred(anchored().position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(pop)).with_priority(2).into_any_element());
        }
        None
    }

    pub(crate) fn cloud_mark(&self, key: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = Cloud::status(cx).folders.iter().find(|f| f.key == key && (f.library.is_some() || matches!(f.state, SyncState::Attention(Reason::LocalOnly)))).cloned()?;
        if matches!(f.state, SyncState::Syncing { .. }) {
            let (fresh, young) = SYNCING.with_borrow_mut(|m| { let fresh = !m.contains_key(key); let at = *m.entry(key.to_string()).or_insert_with(web_time::Instant::now); (fresh, at.elapsed() < SETTLE) });
            if young {
                if fresh { cx.spawn(async move |w, cx| { cx.background_executor().timer(SETTLE).await; let _ = w.update(cx, |_, cx| cx.notify()); }).detach(); }
                return None
            }
        } else { SYNCING.with_borrow_mut(|m| m.remove(key)); }
        let k = f.key.clone();
        let me = cx.entity().downgrade();
        let me2 = me.clone();
        mark(&f, move |pos, _, cx| { let _ = me.update(cx, |w, cx| { w.cloud_pop = if w.cloud_pop.as_ref().is_some_and(|p| p.0 == k) { None } else { Some((k.clone(), pos)) }; cx.notify(); }); },
            move |_, cx| { let _ = me2.update(cx, |w, cx| { w.open_settings(crate::settings::Page::Sync, cx); cx.notify(); }); })
    }

    pub(crate) fn cloud_hover(&self, key: &str, alpha: f32, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let s = Cloud::status(cx);
        let f = s.folders.iter().find(|f| f.key == key && f.library.is_some() && matches!(f.state, SyncState::Synced { .. }))?;
        Some(cloud(f, f.library.as_ref().is_some_and(|l| s.e2ee.encrypted.contains(l)), alpha))
    }
}
