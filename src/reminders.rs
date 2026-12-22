use crate::app::Workspace;
use gpui::{App, AsyncApp, Entity};
use std::{cell::{Cell, RefCell}, rc::Rc, time::Duration};

struct Looks {
    last: Rc<Cell<i64>>,
    ahead: Rc<RefCell<Vec<Due>>>,
    task: Option<gpui::Task<()>>,
}
impl gpui::Global for Looks {}

pub fn start(cx: &mut App) {
    if cx.has_global::<Looks>() { return }
    cx.set_global(Looks {
        last: Rc::new(Cell::new(crate::time::now_ms() as i64)),
        ahead: Rc::default(),
        task: None,
    });
    run(cx);
}

pub fn look_again(cx: &mut App) {
    run(cx);
}

fn run(cx: &mut App) {
    if !cx.has_global::<Looks>() { return }
    let (last, ahead) = {
        let l = cx.global::<Looks>();
        (l.last.clone(), l.ahead.clone())
    };
    let task = cx.spawn(async move |cx: &mut AsyncApp| {
        loop {
            let from = last.get();
            let next = cx.update(|cx| {
                let ws = workspaces(cx);
                if ws.is_empty() { return ahead.borrow().iter().map(|d| d.2).filter(|t| *t > from).min() }
                ws.iter().filter_map(|w| w.read(cx).next_reminder(from, cx)).min()
            });
            let now_ms = crate::time::now_ms() as i64;
            let wait = wait_ms(next, now_ms);
            cx.background_executor().timer(Duration::from_millis(wait)).await;
            let now = crate::time::now_ms() as i64;
            cx.update(|cx| {
                let _s = crate::devtools::span("reminders");
                let ws = workspaces(cx);
                let due: Vec<Vec<Due>> = if ws.is_empty() {
                    vec![ahead.borrow().iter().filter(|d| from < d.2 && d.2 <= now).cloned().collect()]
                } else {
                    *ahead.borrow_mut() = once_due(ws.iter().map(|w| w.read(cx).due_reminders(now, i64::MAX, cx)).collect());
                    ws.iter().map(|w| w.read(cx).due_reminders(from, now, cx)).collect()
                };
                for (title, text) in once(due) { crate::app::notify_system(&title, &text, cx); }
            });
            last.set(now);
        }
    });
    cx.global_mut::<Looks>().task = Some(task);
}

fn wait_ms(next: Option<i64>, now_ms: i64) -> u64 {
    next.map_or(60_000, |t| t.saturating_sub(now_ms).clamp(250, 60_000)) as u64
}

pub type Due = (String, String, i64, String);

fn once(windows: Vec<Vec<Due>>) -> Vec<(String, String)> {
    let mut seen: Vec<(String, i64, String)> = vec![];
    let mut post = vec![];
    for (id, title, at, text) in windows.into_iter().flatten() {
        let key = (id, at, text);
        if seen.contains(&key) { continue }
        post.push((title, key.2.clone()));
        seen.push(key);
    }
    post
}

fn once_due(windows: Vec<Vec<Due>>) -> Vec<Due> {
    let mut out: Vec<Due> = vec![];
    for d in windows.into_iter().flatten() { if !out.iter().any(|o| (&o.0, o.2, &o.3) == (&d.0, d.2, &d.3)) { out.push(d) } }
    out
}

fn workspaces(cx: &App) -> Vec<Entity<Workspace>> {
    cx.windows().into_iter().filter_map(|w| w.downcast::<Workspace>()?.entity(cx).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_windows_one_notification() {
        let due = |id: &str, at: i64| (id.to_string(), format!("{id} title"), at, format!("Reminder {at}"));
        let post = once(vec![vec![due("a", 10)], vec![due("a", 10), due("b", 10), due("a", 20)]]);
        assert_eq!(post, [("a title".into(), "Reminder 10".into()), ("b title".into(), "Reminder 10".into()), ("a title".into(), "Reminder 20".into())]);
        assert!(once(vec![vec![], vec![]]).is_empty());
    }

    #[test]
    fn wait_uses_current_time_not_last_wakeup() {
        let from = 100_000;
        let now_ms = from + 45_000;
        assert_eq!(wait_ms(Some(now_ms + 10_000), now_ms), 10_000);
        assert_eq!(wait_ms(Some(from + 40_000), now_ms), 250);
        assert_eq!(wait_ms(Some(now_ms + 120_000), now_ms), 60_000);
        assert_eq!(wait_ms(None, now_ms), 60_000);
        assert_eq!(wait_ms(Some(i64::MIN), now_ms), 250);
        assert_eq!(wait_ms(Some(i64::MAX), now_ms), 60_000);
    }
}
