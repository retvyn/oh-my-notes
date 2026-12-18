use crate::app::Workspace;
use gpui::{App, AsyncApp, Entity};
use std::time::Duration;

struct Started;
impl gpui::Global for Started {}

pub fn start(cx: &mut App) {
    if cx.has_global::<Started>() { return }
    cx.set_global(Started);
    cx.spawn(async |cx: &mut AsyncApp| {
        let mut last = crate::time::now_ms() as i64;
        let mut ahead: Vec<Due> = vec![];
        loop {
            let next = cx.update(|cx| {
                let ws = workspaces(cx);
                if ws.is_empty() { return ahead.iter().map(|d| d.2).filter(|t| *t > last).min() }
                ws.iter().filter_map(|w| w.read(cx).next_reminder(last, cx)).min()
            });
            let wait = next.map_or(60_000, |t| (t - last).clamp(250, 60_000)) as u64;
            cx.background_executor().timer(Duration::from_millis(wait)).await;
            let now = crate::time::now_ms() as i64;
            cx.update(|cx| {
                let _s = crate::devtools::span("reminders");
                let ws = workspaces(cx);
                let due: Vec<Vec<Due>> = if ws.is_empty() {
                    vec![ahead.iter().filter(|d| last < d.2 && d.2 <= now).cloned().collect()]
                } else {
                    ahead = once_due(ws.iter().map(|w| w.read(cx).due_reminders(now, i64::MAX, cx)).collect());
                    ws.iter().map(|w| w.read(cx).due_reminders(last, now, cx)).collect()
                };
                for (title, text) in once(due) { crate::app::notify_system(&title, &text, cx); }
            });
            last = now;
        }
    }).detach();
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
}
