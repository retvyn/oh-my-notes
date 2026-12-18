use gpui::{prelude::FluentBuilder, *};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const BASE: &str = "";
const PACKAGES: &str = "";
const KEY: &str = match option_env!("OH_MY_NOTES_UPDATE_PUBKEY") { Some(k) => k, None => match option_env!("OH_MY_NOTE_UPDATE_PUBKEY") { Some(k) => k, None => "" } };

pub const REPO_URL: &str = "https://github.com/retvyn/oh-my-notes";
pub const RELEASES_URL: &str = "https://github.com/retvyn/oh-my-notes/releases";
pub const RELEASES_LATEST_URL: &str = "https://github.com/retvyn/oh-my-notes/releases/latest";
pub const GITHUB_LATEST_API: &str = "https://api.github.com/repos/retvyn/oh-my-notes/releases/latest";

#[derive(Clone, Debug, PartialEq, Deserialize, serde::Serialize)]
pub struct Manifest {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub signature: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub release_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asset_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl Manifest {
    pub fn release_link(version: String, url: String, release_url: String, asset_name: String, notes: String) -> Self {
        Self { version, url, size: 0, signature: String::new(), release_url, asset_name, notes }
    }
    pub fn is_release_link(&self) -> bool { self.signature.is_empty() && self.size == 0 }
    pub fn has_direct_asset(&self) -> bool { self.is_release_link() && !self.asset_name.is_empty() && !self.url.is_empty() }
    pub fn release_page_url(&self) -> &str {
        if !self.release_url.is_empty() { &self.release_url }
        else if !self.url.is_empty() { &self.url }
        else { RELEASES_LATEST_URL }
    }
    pub fn release_notes_preview(&self) -> Option<&str> {
        let s = self.notes.trim();
        (!s.is_empty()).then_some(s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Unsupported,
    Checking,
    Current,
    Available(Manifest),
    Downloading(Manifest),
    Ready(Manifest, PathBuf),
    Installing(Manifest),
    Failed(String),
}

pub struct Updater { pub state: State, last: Option<web_time::Instant>, next: Option<web_time::Instant>, failures: u32, checking: bool, busy: bool, forced: Option<Forced>, policy_last: Option<web_time::Instant>, policy_busy: bool }
impl Global for Updater {}

pub fn state(cx: &App) -> State { cx.try_global::<Updater>().map_or(State::Idle, |u| u.state.clone()) }

fn set(state: State, cx: &mut App) {
    crate::tray::update_ready(matches!(state, State::Ready(..)));
    cx.global_mut::<Updater>().state = state;
    cx.refresh_windows();
}

const EVERY: Duration = Duration::from_secs(3600);
const EVERY_BEHIND: Duration = Duration::from_secs(6 * 3600);
fn every(front: bool) -> Duration { scaled(if front { EVERY } else { EVERY_BEHIND }) }
const STALE: Duration = EVERY;
const LOOK_EVERY: Duration = Duration::from_secs(300);
fn scaled(d: Duration) -> Duration {
    static SECS: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let secs = *SECS.get_or_init(|| override_url().and(fdl_core::app_dirs::env_var("OH_MY_NOTES_UPDATE_EVERY", "OH_MY_NOTE_UPDATE_EVERY")?.parse().ok()).filter(|n| *n > 0));
    secs.map_or(d, |n| d.mul_f64(n as f64 / 3600.))
}

fn backoff(failures: u32) -> Duration {
    const STEPS: [u64; 3] = [10, 30, 60];
    Duration::from_secs(60 * STEPS[(failures.max(1) as usize - 1).min(STEPS.len() - 1)])
}

pub fn background_enabled_runtime() -> bool {
    !GITHUB_LATEST_API.is_empty() || !BASE.is_empty() || override_url().is_some()
}

fn background_enabled(github_api: &str, base: &str, has_override: bool, selftest: bool, scripted: bool) -> bool {
    if selftest { return false }
    if scripted && !has_override { return false }
    !github_api.is_empty() || !base.is_empty() || has_override
}

fn signed_updates_enabled() -> bool {
    matches!(current_check_target(), CheckTarget::SignedManifest { .. })
}

fn can_start_check(state: &State, checking: bool, busy: bool, manual: bool) -> bool {
    if checking || busy { return false }
    match state {
        State::Checking | State::Downloading(_) | State::Installing(_) => false,
        State::Ready(..) if manual => false,
        State::Unsupported if !manual => false,
        _ => true,
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(Updater { state: State::Idle, last: None, next: None, failures: 0, checking: false, busy: false, forced: None, policy_last: None, policy_busy: false });
    if !background_enabled(GITHUB_LATEST_API, BASE, override_url().is_some(), crate::selftest::active(), crate::devtools::scripted()) { return }
    if signed_updates_enabled() {
        let staged = cx.background_executor().spawn(async { if !supported() { return None } tidy(); staged() });
        cx.spawn(async move |cx| {
            let Some((m, path)) = staged.await else { return };
            cx.update(|cx| if matches!(state(cx), State::Idle | State::Current) && !cx.global::<Updater>().busy { set(State::Ready(m.clone(), path), cx); offer(&m, cx) });
        }).detach();
        #[cfg(target_os = "windows")]
        std::thread::spawn(tidy_moved_aside);
        cx.spawn(async |cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            loop {
                cx.update(|cx| if policy_due(cx) { check_policy(false, cx) });
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        }).detach();
    }
    cx.spawn(async |cx| {
        cx.background_executor().timer(Duration::from_secs(10)).await;
        let mut wall = web_time::SystemTime::now();
        loop {
            let woke = woke(wall.elapsed().ok());
            wall = web_time::SystemTime::now();
            cx.update(|cx| if crate::settings::prefs().auto_update && (due(cx) || woke && !cx.global::<Updater>().busy && !cx.global::<Updater>().checking) { check(false, cx) });
            cx.background_executor().timer(scaled(LOOK_EVERY)).await;
        }
    }).detach();
}

fn woke(wall: Option<Duration>) -> bool { wall.is_some_and(|d| d > LOOK_EVERY + Duration::from_secs(120)) }

fn stale(since_last: Option<Duration>) -> bool { since_last.is_some_and(|d| d >= scaled(STALE)) }

fn toast_due(offered: &str, version: &str, forced: bool) -> bool { offered != version && !forced }

fn in_front(cx: &mut App) -> bool {
    #[cfg(target_os = "windows")]
    let front = {
        let _ = &cx;
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        pid == std::process::id()
    };
    #[cfg(not(target_os = "windows"))]
    let front = cx.active_window().is_some();
    if scaled(EVERY) != EVERY { crate::logging::write(&format!("update: in front {front}")) }
    front
}

fn due(cx: &mut App) -> bool {
    let front = in_front(cx);
    let u = cx.global::<Updater>();
    if u.busy || u.checking { return false }
    match u.next {
        Some(t) => web_time::Instant::now() >= t,
        None => u.last.is_none_or(|t| t.elapsed() >= every(front)),
    }
}

pub fn check_if_stale(cx: &mut App) {
    if !background_enabled(GITHUB_LATEST_API, BASE, override_url().is_some(), crate::selftest::active(), crate::devtools::scripted()) { return }
    let Some(u) = cx.try_global::<Updater>() else { return };
    if !crate::settings::prefs().auto_update || u.busy || u.checking || u.failures > 0 || !stale(u.last.map(|t| t.elapsed())) { return }
    check(false, cx);
}

pub fn check(manual: bool, cx: &mut App) {
    let u = cx.global::<Updater>();
    if !can_start_check(&u.state, u.checking, u.busy, manual) { return }
    let now = web_time::Instant::now();
    { let u = cx.global_mut::<Updater>(); u.checking = true; if !manual { u.last = Some(now); u.next = None; } }
    if manual { set(State::Checking, cx); }
    let task = cx.background_executor().spawn(async move {
        let net = if manual { network::Net::Free } else { network::state() };
        if net != network::Net::Free { return Ok(Err(net)) }
        check_remote().map(Ok)
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            cx.global_mut::<Updater>().checking = false;
            match result {
                Ok(Ok(CheckOutcome::Manifest(m))) => fetch(m, manual, cx),
                Ok(Ok(CheckOutcome::Release(m))) => {
                    { let u = cx.global_mut::<Updater>(); u.failures = 0; u.next = None; }
                    if !matches!(state(cx), State::Ready(..)) { set(State::Available(m), cx) }
                }
                Ok(Ok(CheckOutcome::Current)) => {
                    { let u = cx.global_mut::<Updater>(); u.failures = 0; u.next = None; }
                    if !matches!(state(cx), State::Ready(..)) { set(State::Current, cx) }
                }
                Ok(Err(net)) => {
                    crate::logging::write(&format!("update check skipped: {net:?} connection"));
                    cx.global_mut::<Updater>().next = Some(web_time::Instant::now() + if net == network::Net::Metered { Duration::from_secs(3600) } else { Duration::from_secs(600) });
                }
                Err(Error::Unsupported) => set(State::Unsupported, cx),
                Err(Error::Failed(e)) => {
                    crate::logging::write(&format!("update check failed: {e}"));
                    failed(cx);
                    if manual { set(State::Failed(e), cx) }
                }
            }
        });
    }).detach();
}

fn failed(cx: &mut App) {
    let u = cx.global_mut::<Updater>();
    u.failures += 1;
    u.next = Some(web_time::Instant::now() + backoff(u.failures));
}

pub fn progress(m: &Manifest) -> f32 {
    let Some(platform) = platform() else { return 0. };
    let part = updates_dir().join(&m.version).join(part_name(&package_name(&m.version, platform)));
    let got = std::fs::metadata(part).map_or(0, |d| d.len());
    if m.size == 0 { 0. } else { (got as f32 / m.size as f32).clamp(0., 1.) }
}

pub fn download(cx: &mut App) {
    let State::Available(m) = state(cx) else { return };
    if m.is_release_link() { crate::editor::open_link(cx, &m.url); return }
    fetch(m, true, cx);
}

fn fetch(m: Manifest, manual: bool, cx: &mut App) {
    if let State::Ready(r, _) = state(cx) && !newer(&m.version, &r.version) { return }
    if cx.global::<Updater>().busy { return }
    cx.global_mut::<Updater>().busy = true;
    if !matches!(state(cx), State::Ready(..)) { set(State::Downloading(m.clone()), cx) }
    let tick = Duration::from_millis(if manual { 300 } else { 1000 });
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(tick).await;
        if !cx.update(|cx| if matches!(state(cx), State::Downloading(_)) { cx.refresh_windows(); true } else { false }) { break }
    }).detach();
    let task = cx.background_executor().spawn({ let m = m.clone(); async move { fetch_package(&m) } });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            cx.global_mut::<Updater>().busy = false;
            let downloading = matches!(state(cx), State::Downloading(_));
            match result {
                Ok(path) => {
                    { let u = cx.global_mut::<Updater>(); u.failures = 0; u.next = None; }
                    if !matches!(state(cx), State::Installing(_)) { set(State::Ready(m.clone(), path), cx); offer(&m, cx) }
                }
                Err(e) => {
                    crate::logging::write(&format!("update {}: {e}", m.version));
                    failed(cx);
                    if downloading { set(if manual { State::Failed(e) } else { State::Idle }, cx) }
                }
            }
        });
    }).detach();
}

static RESTARTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn restarting() -> bool { RESTARTING.load(std::sync::atomic::Ordering::Relaxed) }

pub fn install(cx: &mut App) {
    let State::Ready(m, path) = state(cx) else { return };
    let started = start_installer(&path);
    crate::devtools::mark("helper-started");
    match started {
        Ok(()) => { RESTARTING.store(true, std::sync::atomic::Ordering::Relaxed); set(State::Installing(m), cx); cx.defer(crate::app::quit); }
        Err(e) if cx.global::<Updater>().forced.is_some() => {
            if let Some(f) = cx.global_mut::<Updater>().forced.as_mut() { f.error = Some(e) }
            cx.refresh_windows();
        }
        Err(e) => {
            crate::logging::write(&format!("update {} could not start: {e}", m.version));
            set(State::Failed(e.clone()), cx);
            install_failed(&e, cx);
        }
    }
}

fn offer(m: &Manifest, cx: &mut App) {
    use crate::settings::tr;
    let mut p = crate::settings::prefs();
    if !toast_due(&p.update_offered, &m.version, cx.global::<Updater>().forced.is_some()) { return }
    let w = cx.active_window().or_else(|| cx.windows().first().copied()).and_then(|w| w.downcast::<crate::app::Workspace>());
    if w.is_none() && !crate::tray::keeps_running() { return }
    p.update_offered = m.version.clone();
    if let Err(e) = crate::settings::save(&p) { crate::logging::write(&format!("update offer: {e}")); }
    let Some(w) = w else {
        return crate::tray::notify(&crate::localized_format!("Oh My Notes {} 已准备好", "Oh My Notes {} is ready", m.version), tr("重启即可更新：在托盘菜单中选「重启以更新」。", "Choose Restart to Update in the tray menu."), cx);
    };
    let t = crate::design::Toast::new(crate::ui::ToastKind::Info, crate::localized_format!("Oh My Notes {} 已准备好，重启即可更新", "Oh My Notes {} is ready. Restart to update", m.version))
        .action(tr("立即重启", "Restart now"), |_, cx| install(cx)).cancel(tr("稍后", "Later"), |_, _| {}).lasting();
    let _ = w.update(cx, |ws, _, cx| ws.show_toast_with(t, cx));
}

fn install_failed(e: &str, cx: &mut App) {
    use crate::settings::tr;
    let t = crate::design::Toast::new(crate::ui::ToastKind::Error, tr("无法完成更新", "Couldn't finish the update")).description(e.to_string())
        .action(tr("下载新版本", "Download"), |_, cx| { crate::editor::open_link(cx, RELEASES_LATEST_URL); }).close_button();
    let window = cx.active_window().or_else(|| cx.windows().first().copied()).and_then(|w| w.downcast::<crate::app::Workspace>());
    if let Some(w) = window { let _ = w.update(cx, |ws, _, cx| ws.show_toast_with(t, cx)); }
}

#[derive(Deserialize)]
struct SignedPolicy { policy: String, signature: String }

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub min_version: String,
    pub platforms: HashMap<String, String>,
    pub message_zh: String,
    pub message_en: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forced {
    pub min: String,
    message_zh: String,
    message_en: String,
    pub error: Option<String>,
}

impl Forced {
    pub fn message(&self) -> Option<&str> {
        use crate::settings::Lang;
        let zh = matches!(crate::settings::lang(), Lang::Zh | Lang::ZhTw);
        let (a, b) = if zh { (&self.message_zh, &self.message_en) } else { (&self.message_en, &self.message_zh) };
        [a, b].into_iter().map(|s| s.trim()).find(|s| !s.is_empty())
    }
}

pub fn forced(cx: &App) -> Option<Forced> { cx.try_global::<Updater>().and_then(|u| u.forced.clone()) }

pub fn blocking(cx: &App) -> bool {
    let Some(u) = cx.try_global::<Updater>() else { return false };
    u.forced.as_ref().is_some_and(|f| f.error.is_none() && matches!(&u.state, State::Ready(m, _) if !newer(&f.min, &m.version)))
}

const POLICY_EVERY: Duration = Duration::from_secs(3600);
const POLICY_RETRY: Duration = Duration::from_secs(600);

pub fn on_auto_update_disabled(cx: &mut App) {
    if cx.has_global::<Updater>() && cx.global_mut::<Updater>().forced.take().is_some() {
        cx.refresh_windows();
    }
}

fn should_check_policy(auto_update: bool, policy_busy: bool, policy_last: Option<web_time::Instant>, waiting: bool) -> bool {
    auto_update && !policy_busy && policy_last.is_none_or(|t| t.elapsed() >= if waiting { POLICY_RETRY } else { POLICY_EVERY })
}

fn policy_due(cx: &App) -> bool {
    let Some(u) = cx.try_global::<Updater>() else { return false };
    let waiting = u.forced.is_some() && !matches!(u.state, State::Downloading(_) | State::Ready(..) | State::Installing(_));
    should_check_policy(crate::settings::prefs().auto_update, u.policy_busy, u.policy_last, waiting)
}

pub fn retry_forced(cx: &mut App) {
    if let State::Ready(..) = state(cx) { return install(cx) }
    if cx.try_global::<Updater>().is_some_and(|u| !u.policy_busy) { check_policy(true, cx) }
}

enum Required {
    None,
    Update { min: String, policy: Policy, manifest: Option<Manifest> },
}

fn check_policy(manual: bool, cx: &mut App) {
    if !manual && !crate::settings::prefs().auto_update { return }
    { let u = cx.global_mut::<Updater>(); u.policy_busy = true; u.policy_last = Some(web_time::Instant::now()); }
    let task = cx.background_executor().spawn(async move {
        if !manual && network::state() != network::Net::Free {
            return Err(Error::Failed("offline or metered".into()));
        }
        fetch_required()
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            cx.global_mut::<Updater>().policy_busy = false;
            match result {
                Ok(Required::None) => { if cx.global_mut::<Updater>().forced.take().is_some() { cx.refresh_windows(); } }
                Ok(Required::Update { min, policy, manifest }) => {
                    let error = cx.global::<Updater>().forced.as_ref().filter(|f| f.min == min).and_then(|f| f.error.clone());
                    cx.global_mut::<Updater>().forced = Some(Forced { min: min.clone(), message_zh: policy.message_zh, message_en: policy.message_en, error });
                    let start = match state(cx) {
                        State::Downloading(_) | State::Installing(_) => false,
                        State::Ready(m, _) => newer(&min, &m.version),
                        _ => true,
                    };
                    if let (true, Some(m)) = (start, manifest) {
                        set(State::Available(m), cx);
                        download(cx);
                    }
                    cx.refresh_windows();
                }
                Err(_) => {}
            }
        });
    }).detach();
}

fn policy_comment(policy: &str) -> String {
    use sha2::Digest;
    let hash = sha2::Sha256::digest(policy.as_bytes());
    format!("oh-my-notes-policy sha256:{}", hash.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn verify_policy(bytes: &[u8], key: &minisign_verify::PublicKey) -> Option<Policy> {
    let signed: SignedPolicy = serde_json::from_slice(bytes).ok()?;
    let sig = minisign_verify::Signature::decode(&signed.signature).ok()?;
    if sig.trusted_comment() != policy_comment(&signed.policy) || key.verify(signed.policy.as_bytes(), &sig, false).is_err() { return None }
    serde_json::from_str(&signed.policy).ok()
}

fn required_version(policy: &Policy, platform: &str, current: &str) -> Option<String> {
    let min = policy.platforms.get(platform).unwrap_or(&policy.min_version).trim();
    let valid = !min.is_empty() && min.split('.').all(|p| p.parse::<u64>().is_ok());
    (valid && newer(min, current)).then(|| min.to_string())
}

fn offers(manifest: &Manifest, min: &str) -> bool { !newer(min, &manifest.version) }

fn policy_cache() -> PathBuf { updates_dir().with_file_name("policy.json") }

fn fetch_required() -> Result<Required, Error> {
    if !supported() { return Err(Error::Unsupported) }
    let platform = platform().unwrap();
    let key = public_key().ok_or(Error::Unsupported)?;
    let base = override_url().unwrap_or_else(|| BASE.into());
    let policy = match curl(&["--max-time", "20", &format!("{}/policy.json", base.trim_end_matches('/'))]) {
        Ok(bytes) => {
            let policy = verify_policy(&bytes, &key);
            if policy.is_some() && let Some(dir) = policy_cache().parent() { let _ = std::fs::create_dir_all(dir); let _ = std::fs::write(policy_cache(), &bytes); }
            else { crate::logging::write("update policy: not signed by the release key; ignored"); }
            policy
        }
        Err(e) => Some(std::fs::read(policy_cache()).ok().and_then(|b| verify_policy(&b, &key)).ok_or(Error::Failed(e))?),
    };
    let Some(policy) = policy else { return Ok(Required::None) };
    let Some(min) = required_version(&policy, platform, env!("CARGO_PKG_VERSION")) else { return Ok(Required::None) };
    let manifest = match read_manifest(platform) {
        Ok(m) if !offers(&m, &min) => {
            crate::logging::write(&format!("update policy: requires {min} but the newest package is {}; nothing forced", m.version));
            return Ok(Required::None);
        }
        Ok(m) => Some(m),
        Err(_) => None,
    };
    Ok(Required::Update { min, policy, manifest })
}

pub fn prompt(window: &mut Window, cx: &mut Context<crate::app::Workspace>) -> Option<AnyElement> {
    use crate::{settings::tr, ui};
    use crate::design::{Button, ButtonSize, Dialog, Popover, color, scrim};
    let f = forced(cx)?;
    let state = state(cx);
    if blocking(cx) {
        let State::Ready(m, _) = &state else { return None };
        let body = crate::localized_format!("这个版本需要更新后才能继续使用。{} 已下载好，重启即可完成更新，打开的文档会先保存。", "This version must be updated before you continue. Version {} is downloaded; Oh My Notes restarts to finish, and open documents are saved first.", m.version);
        let dialog = Dialog::alert("forced-update-dialog").title(tr("需要更新 Oh My Notes", "Oh My Notes needs to update"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex().flex_col().gap(px(8.))
                .children(f.message().map(|t| div().child(ui::ui_para(t.to_string()))))
                .child(div().text_color(color::muted_foreground()).child(ui::ui_para(body))))
            .footer(div().flex().justify_end()
                .child(Button::primary("forced-update-restart").label(tr("立即重启更新", "Restart and Update")).on_click(|_, _, cx| install(cx))));
        return Some(deferred(scrim().id("forced-update-mask").occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(dialog)).with_priority(4).into_any_element());
    }
    let (text, retry): (String, bool) = match (&state, &f.error) {
        (State::Installing(_), _) => return None,
        (State::Ready(..), Some(e)) => (crate::localized_format!("无法完成必需的更新：{}", "Couldn't finish a required update: {}", e), true),
        (State::Downloading(m), _) => (crate::localized_format!("正在下载必需的更新 {}… {:.0}%", "Downloading a required update ({})… {:.0}%", m.version, progress(m) * 100.), false),
        _ => (crate::localized_format!("这个版本需要更新到 {} 或更高。暂时无法下载，联网后会自动重试。", "This version must be updated to {} or later. The download retries automatically once you're online.", f.min), true),
    };
    let width = (f32::from(window.viewport_size().width) - 32.).clamp(200., 560.);
    let card = Popover::new("forced-update-banner").w(px(width)).flex().items_start().gap(px(10.)).px(px(14.)).py(px(10.))
        .child(div().relative().mt(px(2.)).size(px(16.)).flex_none().flex().items_center().justify_center()
            .child(ui::icon("circle-filled", 16., color::warning()).absolute().top_0().left_0())
            .child(ui::icon("info-mark", 12., gpui::white())))
        .child(div().flex_1().min_w_0().flex().flex_col()
            .child(ui::ui_para(text))
            .children(f.message().map(|t| div().text_size(px(12.)).line_height(px(18.)).text_color(color::muted_foreground()).truncate().child(t.to_string()))))
        .when(retry, |d| d.child(Button::outline("forced-update-retry").sized(ButtonSize::Tool).label(tr("重试", "Retry")).on_click(|_, _, cx| retry_forced(cx))));
    Some(deferred(div().absolute().left_0().right_0().bottom(px(16.)).flex().justify_center().child(card)).with_priority(2).into_any_element())
}

#[derive(Debug, PartialEq)]
enum Error { Unsupported, Failed(String) }

#[derive(Debug, PartialEq)]
enum CheckOutcome { Current, Manifest(Manifest), Release(Manifest) }

#[derive(Debug, PartialEq, Eq)]
enum CheckTarget {
    SignedManifest { base: String },
    GitHubReleases { endpoint: String },
}

#[derive(Deserialize)]
struct GitHubAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

pub(crate) fn platform() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) { Some("macos-arm64") }
    else if cfg!(all(target_os = "macos", target_arch = "x86_64")) { Some("macos-x86_64") }
    else if cfg!(all(target_os = "windows", target_arch = "x86_64")) { Some("windows-x64") }
    else if cfg!(all(target_os = "windows", target_arch = "aarch64")) { Some("windows-arm64") }
    else { None }
}

pub(crate) fn package_name(version: &str, platform: &str) -> String {
    if platform.starts_with("windows") { format!("oh-my-notes-{version}-{platform}-setup.exe") }
    else { format!("oh-my-notes-{version}-{platform}.zip") }
}

static REDIRECT: std::sync::OnceLock<(String, PathBuf)> = std::sync::OnceLock::new();
pub(crate) fn redirect(url: String, dir: PathBuf) { let _ = REDIRECT.set((url, dir)); }

fn env_override_url() -> Option<String> {
    fdl_core::app_dirs::env_var("OH_MY_NOTES_UPDATE_URL", "OH_MY_NOTE_UPDATE_URL")
}

fn override_url() -> Option<String> { REDIRECT.get().map(|r| r.0.clone()).or_else(env_override_url) }

const SELFTEST_KEY: &str = "RWRNcaZz4FI9WRJkrXqzzBuEhhJtsHnwRhtBrLkrgfhtzeL7YnXKS6MS";

fn public_key() -> Option<minisign_verify::PublicKey> {
    let raw = if KEY.trim().is_empty() && REDIRECT.get().is_some() { SELFTEST_KEY } else { KEY.trim() };
    minisign_verify::PublicKey::decode(raw).ok().or_else(|| minisign_verify::PublicKey::from_base64(raw).ok())
}

pub(crate) fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Option<(Vec<u64>, bool)> {
        let v = v.split_once('+').map_or(v, |(head, _)| head);
        let (numbers, suffix) = v.split_once('-').unwrap_or((v, ""));
        let numbers = numbers.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u64>>>()?;
        Some((numbers, suffix.is_empty()))
    };
    let (Some((mut a, a_released)), Some((mut b, b_released))) = (parts(a), parts(b)) else { return false };
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    (a, a_released) > (b, b_released)
}

fn is_github_release_endpoint(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    path.ends_with("/releases/latest") || path.ends_with("/releases/latest.json")
}

fn resolve_check_target(redirect: Option<&str>, env_url: Option<&str>, base: &str, packages: &str, has_pubkey: bool, signed_runtime_ok: bool, platform: Option<&str>) -> CheckTarget {
    if let Some(url) = redirect {
        return if is_github_release_endpoint(url) {
            CheckTarget::GitHubReleases { endpoint: url.to_string() }
        } else {
            CheckTarget::SignedManifest { base: url.to_string() }
        };
    }
    if let Some(url) = env_url {
        return if has_pubkey && !is_github_release_endpoint(url) {
            CheckTarget::SignedManifest { base: url.to_string() }
        } else {
            CheckTarget::GitHubReleases { endpoint: url.to_string() }
        };
    }
    if platform.is_some() && !base.is_empty() && !packages.is_empty() && has_pubkey && signed_runtime_ok {
        CheckTarget::SignedManifest { base: base.to_string() }
    } else {
        CheckTarget::GitHubReleases { endpoint: GITHUB_LATEST_API.to_string() }
    }
}

fn signed_runtime_ok() -> bool {
    if crate::devtools::scripted() { return false }
    #[cfg(target_os = "macos")]
    {
        static RELEASE_SIGNED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *RELEASE_SIGNED.get_or_init(|| app_bundle().is_some_and(|app| team(&app).is_some() && developer_id(&app)))
    }
    #[cfg(target_os = "windows")]
    { std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("unins000.exe").is_file())).unwrap_or(false) }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    { false }
}

fn current_check_target() -> CheckTarget {
    let redirect = REDIRECT.get().map(|r| r.0.as_str());
    let env_url = env_override_url();
    resolve_check_target(redirect, env_url.as_deref(), BASE, PACKAGES, public_key().is_some(), signed_runtime_ok(), platform())
}

fn supported() -> bool {
    matches!(current_check_target(), CheckTarget::SignedManifest { .. }) && platform().is_some()
}

fn check_remote() -> Result<CheckOutcome, Error> {
    match current_check_target() {
        CheckTarget::SignedManifest { base } => {
            let platform = platform().ok_or(Error::Unsupported)?;
            let m = read_manifest_from(platform, &base).map_err(Error::Failed)?;
            Ok(if newer(&m.version, env!("CARGO_PKG_VERSION")) { CheckOutcome::Manifest(m) } else { CheckOutcome::Current })
        }
        CheckTarget::GitHubReleases { endpoint } => fetch_github_release_from(&endpoint, platform(), env!("CARGO_PKG_VERSION"), override_url().is_some() || cfg!(test)),
    }
}

pub(crate) fn probe_github_release(endpoint: &str, platform: Option<&str>, current: &str) -> Result<Option<Manifest>, String> {
    let allow_http = cfg!(test) || crate::selftest::active() || override_url().is_some();
    match fetch_github_release_from(endpoint, platform, current, allow_http) {
        Ok(CheckOutcome::Release(m)) => Ok(Some(m)),
        Ok(CheckOutcome::Current) => Ok(None),
        Ok(CheckOutcome::Manifest(m)) => Ok(Some(m)),
        Err(Error::Unsupported) => Err("unsupported".into()),
        Err(Error::Failed(e)) => Err(e),
    }
}

fn fetch_github_release_from(endpoint: &str, platform: Option<&str>, current: &str, testing: bool) -> Result<CheckOutcome, Error> {
    let ua = format!("User-Agent: Oh-My-Notes/{}", env!("CARGO_PKG_VERSION"));
    let (status, body) = curl_status_for(&[
        "-H", "Accept: application/vnd.github+json",
        "-H", &ua,
        "--max-time", "20",
        endpoint,
    ], testing).map_err(Error::Failed)?;
    if status == 404 {
        crate::logging::write("update check: no published GitHub releases yet (404)");
    }
    parse_github_release(status, &body, current, platform)
}

fn is_repo_release_url(url: &str) -> bool {
    !url.chars().any(char::is_whitespace)
        && url.get(..RELEASES_URL.len()).is_some_and(|p| p.eq_ignore_ascii_case(RELEASES_URL))
        && url.as_bytes().get(RELEASES_URL.len()) == Some(&b'/')
}

fn is_repo_asset_url(url: &str) -> bool {
    let prefix = format!("{RELEASES_URL}/download/");
    !url.chars().any(char::is_whitespace)
        && url.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
}

fn select_github_asset<'a>(assets: &'a [GitHubAsset], version: &str, platform: Option<&str>) -> Option<(&'a str, &'a str)> {
    let platform = platform?;
    let valid = |a: &&GitHubAsset| is_repo_asset_url(&a.browser_download_url) && !a.name.is_empty();
    let exact: [String; 2] = if platform.starts_with("windows") {
        [format!("oh-my-notes-{version}-{platform}-setup.exe"), format!("oh-my-notes-{version}-{platform}-portable.zip")]
    } else {
        [format!("oh-my-notes-{version}-{platform}.dmg"), format!("oh-my-notes-{version}-{platform}.zip")]
    };
    for want in &exact {
        if let Some(a) = assets.iter().find(|a| valid(a) && a.name.eq_ignore_ascii_case(want)) {
            return Some((a.name.as_str(), a.browser_download_url.as_str()));
        }
    }
    let suffixes: &[&str] = if platform.starts_with("windows") { &["-setup.exe", ".exe", ".zip"] } else { &[".dmg", ".zip"] };
    let plat_lower = platform.to_ascii_lowercase();
    for suffix in suffixes {
        if let Some(a) = assets.iter().find(|a| {
            if !valid(a) { return false }
            let lower = a.name.to_ascii_lowercase();
            !lower.starts_with("dsym-") && !lower.contains(".pdb") && lower.contains(&plat_lower) && lower.ends_with(suffix)
        }) {
            return Some((a.name.as_str(), a.browser_download_url.as_str()));
        }
    }
    None
}

fn extract_release_notes(body: Option<&str>) -> String {
    let Some(raw) = body else { return String::new() };
    let mut lines = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('|') || t.chars().all(|c| matches!(c, '-' | '=' | '_' | '*' | ' ')) {
            continue;
        }
        let clean = t.trim_start_matches('#').trim_start_matches('>').trim();
        if clean.is_empty() { continue }
        lines.push(clean);
        if lines.len() >= 4 { break }
    }
    let joined = lines.join("\n");
    let mut out = String::new();
    for (i, ch) in joined.chars().enumerate() {
        if i >= 240 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn parse_github_release(status: u16, body: &[u8], current: &str, platform: Option<&str>) -> Result<CheckOutcome, Error> {
    if status == 404 { return Ok(CheckOutcome::Current) }
    if matches!(status, 403 | 429) {
        return Err(Error::Failed(crate::settings::tr(
            "请求 GitHub 更新信息受限，请稍后再试或前往 Releases 页面查看。",
            "GitHub rate limit reached. Try again later or open the Releases page.",
        ).into()));
    }
    if status != 200 {
        return Err(Error::Failed(format!("{}: HTTP {status}", crate::settings::tr("无法连接更新服务器", "Could not reach the update server"))));
    }
    let rel: GitHubRelease = serde_json::from_slice(body)
        .map_err(|_| Error::Failed(crate::settings::tr("更新信息无法识别", "Unrecognised update information").into()))?;
    if rel.draft || rel.prerelease { return Ok(CheckOutcome::Current) }
    let tag = rel.tag_name.trim();
    let version = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    if version.is_empty() || !newer(version, current) { return Ok(CheckOutcome::Current) }
    let release_url = if is_repo_release_url(&rel.html_url) { rel.html_url } else { RELEASES_LATEST_URL.to_string() };
    let (asset_name, download_url) = match select_github_asset(&rel.assets, version, platform) {
        Some((name, url)) => (name.to_string(), url.to_string()),
        None => (String::new(), release_url.clone()),
    };
    let notes = extract_release_notes(rel.body.as_deref());
    Ok(CheckOutcome::Release(Manifest::release_link(version.to_string(), download_url, release_url, asset_name, notes)))
}

fn read_manifest(platform: &str) -> Result<Manifest, String> {
    let base = override_url().unwrap_or_else(|| BASE.to_string());
    read_manifest_from(platform, &base)
}

fn read_manifest_from(platform: &str, base: &str) -> Result<Manifest, String> {
    let url = format!("{}/update-{platform}.json", base.trim_end_matches('/'));
    let body = curl(&[NO_CACHE, &["--max-time", "20", &url]].concat())?;
    let m: Manifest = serde_json::from_slice(&body).map_err(|e| format!("{}: {e}", crate::settings::tr("更新信息无法识别", "Unrecognised update information")))?;
    validate(&m, platform, override_url().is_some())?;
    Ok(m)
}

fn validate(m: &Manifest, platform: &str, testing: bool) -> Result<(), String> {
    validate_against(m, platform, PACKAGES, testing)
}

fn validate_against(m: &Manifest, platform: &str, packages: &str, testing: bool) -> Result<(), String> {
    let name = package_name(&m.version, platform);
    let bad = |what: &str| Err(format!("{}: {what}", crate::settings::tr("更新信息无效", "Invalid update information")));
    if m.version.split('.').any(|p| p.parse::<u64>().is_err()) { return bad("version") }
    if !((!packages.is_empty() && m.url.starts_with(packages)) || testing) || !m.url.ends_with(&format!("/{name}")) { return bad("url") }
    if m.size == 0 || m.size > 1 << 30 { return bad("size") }
    match minisign_verify::Signature::decode(&m.signature) { Ok(sig) if sig.trusted_comment() == name => Ok(()), _ => bad("signature") }
}

pub(crate) fn signed(bytes: &[u8], signature: &str, name: &str, key: &minisign_verify::PublicKey) -> bool {
    minisign_verify::Signature::decode(signature).is_ok_and(|sig| sig.trusted_comment() == name && key.verify(bytes, &sig, false).is_ok())
}

fn updates_dir_from(redirect: Option<&Path>, env_dir: Option<&std::ffi::OsStr>, env_home: Option<&std::ffi::OsStr>) -> PathBuf {
    if let Some(dir) = redirect { return dir.to_path_buf() }
    if let Some(dir) = env_dir.filter(|s| !s.is_empty()) { return PathBuf::from(dir) }
    if let Some(home) = env_home.filter(|s| !s.is_empty()) { return PathBuf::from(home).join(".ohmynote").join("updates") }
    let base = fdl_core::app_dirs::cache().unwrap_or_else(fdl_core::vfs::temp_dir);
    if cfg!(target_os = "macos") { base.join("com.ohmynotes.app").join("updates") }
    else { base.join(fdl_core::app_dirs::APP_DIR).join("updates") }
}

fn updates_dir() -> PathBuf {
    let env_dir = fdl_core::app_dirs::env_os("OH_MY_NOTES_UPDATE_DIR", "OH_MY_NOTE_UPDATE_DIR");
    let env_home = fdl_core::app_dirs::env_os("OH_MY_NOTES_HOME", "OH_MY_NOTE_HOME");
    updates_dir_from(REDIRECT.get().map(|(_, d)| d.as_path()), env_dir.as_deref(), env_home.as_deref())
}

fn part_name(name: &str) -> String { format!("{name}.part-{}", fdl_core::vfs::process_id()) }

#[cfg(target_os = "macos")]
fn unpacked_name() -> String { format!("app-{}", fdl_core::vfs::process_id()) }

fn private_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)); }
    Ok(())
}

fn verified(file: &Path, m: &Manifest, name: &str, key: &minisign_verify::PublicKey) -> bool {
    std::fs::metadata(file).is_ok_and(|d| d.len() == m.size) && std::fs::read(file).is_ok_and(|b| signed(&b, &m.signature, name, key))
}

fn fetch_package(m: &Manifest) -> Result<PathBuf, String> { stage(m, true) }

fn stage(m: &Manifest, download: bool) -> Result<PathBuf, String> {
    let platform = platform().ok_or("platform")?;
    let name = package_name(&m.version, platform);
    let dir = updates_dir().join(&m.version);
    private_dir(&updates_dir())?;
    let failed = |what: &str| format!("{}: {what}", crate::settings::tr("更新包校验失败", "The update package failed verification"));
    let key = public_key().ok_or_else(|| failed("key"))?;
    let file = stage_package(m, &dir, &name, &key, download)?;
    let discard = || { let _ = std::fs::remove_file(&file); let _ = std::fs::remove_file(dir.join("manifest.json")); };
    #[cfg(target_os = "macos")]
    {
        let unpacked = dir.join(unpacked_name());
        let _ = std::fs::remove_dir_all(&unpacked);
        let app = (|| {
            run(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(&file).arg(&unpacked)).map_err(|e| failed(&e))?;
            let app = [unpacked.join("Oh My Notes.app"), unpacked.join("Oh My Note.app")].into_iter().find(|p| p.is_dir()).ok_or_else(|| failed("bundle"))?;
            run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&app)).map_err(|_| failed("codesign"))?;
            let mine = app_bundle().and_then(|a| team(&a));
            if team(&app) != mine || mine.is_none() && override_url().is_none() { return Err(failed("team")) }
            warm(&app.join("Contents/MacOS/oh_my_notes"));
            Ok(app)
        })();
        if app.is_err() { let _ = std::fs::remove_dir_all(&unpacked); discard(); }
        app
    }
    #[cfg(target_os = "windows")]
    { let _ = discard; unpack_setup(&file, &dir, &m.version); Ok(file) }
}

#[cfg(target_os = "windows")]
const STAGES_FROM: &str = "0.2.11";

#[cfg(target_os = "windows")]
fn unpack_setup(setup: &Path, dir: &Path, version: &str) {
    use std::os::windows::process::CommandExt;
    if newer(STAGES_FROM, version) || dir.join("files.ok").is_file() && dir.join("files").is_dir() { return }
    let (files, part) = (dir.join("files"), dir.join(part_name("files")));
    let _ = std::fs::remove_file(dir.join("files.ok"));
    let _ = std::fs::remove_dir_all(&files);
    let _ = std::fs::remove_dir_all(&part);
    let t = std::time::Instant::now();
    let ran = command(setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCANCEL", "/STAGE=1"])
        .raw_arg(format!("/DIR=\"{}\"", part.display())).raw_arg(format!("/LOG=\"{}\"", dir.join("files.log").display()))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let done = ran.as_ref().is_ok_and(|s| s.success()) && part.join("oh_my_notes.exe").is_file() && part.join("registration").is_file()
        && std::fs::rename(&part, &files).is_ok() && std::fs::write(dir.join("files.ok"), version).is_ok();
    if !done {
        let _ = std::fs::remove_dir_all(&part);
        crate::logging::write(&format!("update: unpacking {version} ended in {ran:?}; the restart runs the installer"));
        return
    }
    if t.elapsed() > Duration::from_secs(10) { crate::logging::write(&format!("update: unpacking {version} took {:.1} s", t.elapsed().as_secs_f32())) }
    warm(&files.join("oh_my_notes.exe"));
}

fn warm(program: &Path) {
    let t = std::time::Instant::now();
    let ran = command(program).args(["--cli", "--version"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !ran.as_ref().is_ok_and(|s| s.success()) { crate::logging::write(&format!("update: the new version's first run ended in {ran:?}")) }
    else if t.elapsed() > Duration::from_secs(2) { crate::logging::write(&format!("update: the new version's first run took {:.1} s", t.elapsed().as_secs_f32())) }
}

fn stage_package(m: &Manifest, dir: &Path, name: &str, key: &minisign_verify::PublicKey, download: bool) -> Result<PathBuf, String> {
    private_dir(dir)?;
    let file = dir.join(name);
    if !verified(&file, m, name, key) {
        let _ = std::fs::remove_file(&file);
        if !download {
            let _ = std::fs::remove_file(dir.join("manifest.json"));
            return Err(format!("{}: staged", crate::settings::tr("更新包校验失败", "The update package failed verification")));
        }
        let part = dir.join(part_name(name));
        let got = download_verified(m, name, key, &part);
        if got.is_err() { let _ = std::fs::remove_file(&part); }
        got?;
        if let Err(e) = std::fs::rename(&part, &file) {
            let _ = std::fs::remove_file(&part);
            if !verified(&file, m, name, key) { return Err(e.to_string()) }
        }
    }
    std::fs::write(dir.join("manifest.json"), serde_json::to_vec(m).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(file)
}

fn staged() -> Option<(Manifest, PathBuf)> {
    let platform = platform()?;
    let m = newest_staged(&updates_dir(), env!("CARGO_PKG_VERSION"))?;
    validate(&m, platform, override_url().is_some()).ok()?;
    stage(&m, false).ok().map(|path| (m, path))
}

fn newest_staged(root: &Path, current: &str) -> Option<Manifest> {
    std::fs::read_dir(root).ok()?.flatten()
        .filter_map(|e| serde_json::from_slice::<Manifest>(&std::fs::read(e.path().join("manifest.json")).ok()?).ok().filter(|m| e.file_name() == *m.version))
        .filter(|m| newer(&m.version, current))
        .max_by(|a, b| if newer(&a.version, &b.version) { std::cmp::Ordering::Greater } else if newer(&b.version, &a.version) { std::cmp::Ordering::Less } else { std::cmp::Ordering::Equal })
}

fn tidy() { tidy_in(&updates_dir(), env!("CARGO_PKG_VERSION"), alive) }

fn tidy_in(root: &Path, current: &str, alive: impl Fn(u32) -> bool) {
    let keep = newest_staged(root, current).map(|m| m.version);
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for e in entries.flatten() {
        let path = e.path();
        if !path.is_dir() || e.file_name() == "app" { let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) }; continue }
        let stays = keep.as_deref().is_some_and(|k| e.file_name() == k);
        let Ok(files) = std::fs::read_dir(&path) else { continue };
        for f in files.flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            let owner = n.rsplit_once("-").and_then(|(head, pid)| (head == "app" || head.ends_with(".part")).then(|| pid.parse::<u32>().ok()).flatten());
            let gone = match owner { Some(pid) => !alive(pid), None => !stays };
            if gone { let _ = if f.path().is_dir() { std::fs::remove_dir_all(f.path()) } else { std::fs::remove_file(f.path()) }; }
        }
        let _ = std::fs::remove_dir(&path);
    }
}

fn alive(pid: u32) -> bool {
    if pid == fdl_core::vfs::process_id() { return true }
    #[cfg(unix)]
    { Command::new("/bin/kill").args(["-0", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) }
    #[cfg(not(unix))]
    { command("tasklist").args(["/NH", "/FI", &format!("PID eq {pid}")]).stdin(Stdio::null()).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().any(|w| w == pid.to_string())) }
}

const NO_CACHE: &[&str] = &["-H", "Cache-Control: no-cache", "-H", "Pragma: no-cache"];

fn download_verified(m: &Manifest, name: &str, key: &minisign_verify::PublicKey, part: &Path) -> Result<(), String> {
    let wrong = |bytes: &[u8]| if bytes.len() as u64 != m.size { Some("size") } else if !signed(bytes, &m.signature, name, key) { Some("signature") } else { None };
    let mut what = "";
    for fresh in [false, true] {
        let url = if fresh { uncached(&m.url) } else { m.url.clone() };
        let args = [if fresh { NO_CACHE } else { &[] }, &["--max-time", "900", &url]].concat();
        curl_to(&args, &|| std::fs::File::create(part).map(Stdio::from).map_err(|e| e.to_string()))?;
        let bytes = std::fs::read(part).map_err(|e| e.to_string())?;
        match wrong(&bytes) { None => return Ok(()), Some(w) => what = w }
    }
    Err(format!("{} ({what})", crate::settings::tr("下载到的安装包和预期不一致，可能是网络缓存造成的。可以到官网下载最新版直接安装。", "The downloaded update doesn't match what was expected, possibly because of a network cache. You can download the latest version from the website and install it directly.")))
}

fn uncached(url: &str) -> String { format!("{url}{}nocache={}", if url.contains('?') { '&' } else { '?' }, uuid::Uuid::new_v4().simple()) }

fn curl(args: &[&str]) -> Result<Vec<u8>, String> { curl_to(args, &|| Ok(Stdio::piped())) }

fn curl_to(args: &[&str], stdout: &dyn Fn() -> Result<Stdio, String>) -> Result<Vec<u8>, String> {
    let testing = override_url().is_some() || cfg!(test);
    let proxy = curl_proxy();
    let run = |p: Option<&CurlProxy>| -> Result<std::process::Output, String> {
        curl_via(testing, p).args(args).stdin(Stdio::null()).stdout(stdout()?).stderr(Stdio::piped()).output().map_err(|e| format!("curl: {e}"))
    };
    let mut out = run(proxy.as_ref())?;
    if matches!(out.status.code(), Some(3 | 5 | 7 | 97)) && proxy.as_ref().is_some_and(|p| p.direct) { out = run(None)? }
    if out.status.success() { return Ok(out.stdout) }
    let msg = String::from_utf8_lossy(&out.stderr).trim().trim_start_matches("curl: ").to_string();
    Err(format!("{}: {msg}", crate::settings::tr("无法连接更新服务器", "Could not reach the update server")))
}

fn split_curl_status(out: &[u8]) -> Option<(u16, &[u8])> {
    let trimmed = out.strip_suffix(b"\r\n").or_else(|| out.strip_suffix(b"\n")).unwrap_or(out);
    let nl = trimmed.iter().rposition(|&b| b == b'\n')?;
    let status = std::str::from_utf8(&trimmed[nl + 1..]).ok()?.trim().parse::<u16>().ok()?;
    Some((status, &trimmed[..nl]))
}

fn curl_status_for(args: &[&str], testing: bool) -> Result<(u16, Vec<u8>), String> {
    let proxy = curl_proxy();
    let run = |p: Option<&CurlProxy>| -> Result<std::process::Output, String> {
        curl_via_flags(testing, p, "-sSL").args(["-w", "\n%{http_code}"]).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| format!("curl: {e}"))
    };
    let mut out = run(proxy.as_ref())?;
    if matches!(out.status.code(), Some(3 | 5 | 7 | 97)) && proxy.as_ref().is_some_and(|p| p.direct) { out = run(None)? }
    if out.status.success() {
        let (status, body) = split_curl_status(&out.stdout).ok_or_else(|| crate::settings::tr("更新信息无法识别", "Unrecognised update information").to_string())?;
        return Ok((status, body.to_vec()));
    }
    let msg = String::from_utf8_lossy(&out.stderr).trim().trim_start_matches("curl: ").to_string();
    Err(format!("{}: {msg}", crate::settings::tr("无法连接更新服务器", "Could not reach the update server")))
}

pub(crate) fn curl_command(testing: bool) -> Command { curl_via(testing, curl_proxy().as_ref()) }

fn curl_via(testing: bool, proxy: Option<&CurlProxy>) -> Command { curl_via_flags(testing, proxy, "-fsSL") }

fn curl_via_flags(testing: bool, proxy: Option<&CurlProxy>, flags: &str) -> Command {
    let proto = if testing { "=https,http" } else { "=https" };
    let mut c = command("curl");
    c.args([flags, "--proto", proto, "--proto-redir", proto, "--connect-timeout", "15"]);
    #[cfg(windows)]
    c.arg("--ssl-no-revoke");
    match proxy {
        Some(p) => { c.arg("-x").arg(&p.url).arg("--noproxy").arg(&p.bypass); }
        None => {
            for k in ["http_proxy", "https_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
                c.env_remove(k);
            }
            c.arg("--noproxy").arg("*");
        }
    }
    c
}

#[derive(Debug, PartialEq, Eq)]
struct CurlProxy { url: String, bypass: String, direct: bool }

fn curl_proxy_from(r: &fdl_core::remote::proxy::Route) -> Option<CurlProxy> {
    let url = r.proxies.first()?.trim();
    if url.is_empty() || url.chars().any(char::is_whitespace) { return None }
    Some(CurlProxy { url: url.to_string(), bypass: r.bypass.clone(), direct: r.direct })
}

fn curl_proxy() -> Option<CurlProxy> {
    curl_proxy_from(&fdl_core::remote::proxy::route())
}

mod network {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Net { Free, Metered, Offline }

    #[cfg(target_os = "macos")]
    pub fn state() -> Net {
        use std::ffi::c_void;
        use std::sync::atomic::{AtomicU8, Ordering};
        static NOW: AtomicU8 = AtomicU8::new(0);
        static START: std::sync::Once = std::sync::Once::new();
        #[link(name = "Network", kind = "framework")]
        unsafe extern "C" {
            fn nw_path_monitor_create() -> *mut c_void;
            fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
            fn nw_path_monitor_set_update_handler(monitor: *mut c_void, handler: *const c_void);
            fn nw_path_monitor_start(monitor: *mut c_void);
            fn nw_path_get_status(path: *mut c_void) -> i32;
            fn nw_path_is_expensive(path: *mut c_void) -> bool;
            fn nw_path_is_constrained(path: *mut c_void) -> bool;
        }
        unsafe extern "C" {
            fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
            static _NSConcreteGlobalBlock: c_void;
        }
        #[repr(C)] struct Descriptor { reserved: usize, size: usize }
        #[repr(C)] struct Block { isa: *const c_void, flags: i32, reserved: i32, invoke: unsafe extern "C" fn(*const Block, *mut c_void), descriptor: *const Descriptor }
        unsafe extern "C" fn changed(_: *const Block, path: *mut c_void) {
            let net = unsafe {
                if nw_path_get_status(path) != 1 { Net::Offline } else if nw_path_is_expensive(path) || nw_path_is_constrained(path) { Net::Metered } else { Net::Free }
            };
            NOW.store(net as u8 + 1, Ordering::Relaxed);
        }
        START.call_once(|| unsafe {
            static DESCRIPTOR: Descriptor = Descriptor { reserved: 0, size: std::mem::size_of::<Block>() };
            let block = Box::leak(Box::new(Block { isa: &raw const _NSConcreteGlobalBlock, flags: 1 << 28, reserved: 0, invoke: changed, descriptor: &DESCRIPTOR }));
            let monitor = nw_path_monitor_create();
            if monitor.is_null() { return }
            nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(0, 0));
            nw_path_monitor_set_update_handler(monitor, block as *const Block as *const c_void);
            nw_path_monitor_start(monitor);
        });
        for _ in 0..20 { if NOW.load(Ordering::Relaxed) != 0 { break } std::thread::sleep(std::time::Duration::from_millis(25)); }
        match NOW.load(Ordering::Relaxed) { 2 => Net::Metered, 3 => Net::Offline, _ => Net::Free }
    }

    #[cfg(target_os = "windows")]
    pub fn state() -> Net {
        use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else { return Net::Offline };
        let Ok(cost) = profile.GetConnectionCost() else { return Net::Free };
        let kind = cost.NetworkCostType().unwrap_or(NetworkCostType::Unknown);
        if kind == NetworkCostType::Fixed || kind == NetworkCostType::Variable || cost.Roaming().unwrap_or(false) || cost.OverDataLimit().unwrap_or(false) { Net::Metered } else { Net::Free }
    }
}

fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(target_os = "windows")]
    { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
    c
}

#[cfg(target_os = "macos")]
fn run(c: &mut Command) -> Result<(), String> {
    let out = c.stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

#[cfg(target_os = "macos")]
fn app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension()? == "app").then(|| app.to_path_buf())
}

#[cfg(target_os = "macos")]
fn team(app: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/codesign").args(["-d", "-v"]).arg(app).stdin(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let id = text.lines().find_map(|l| l.strip_prefix("TeamIdentifier="))?.trim();
    (id != "not set" && !id.is_empty()).then(|| id.to_string())
}

#[cfg(target_os = "macos")]
fn developer_id(app: &Path) -> bool {
    let Ok(out) = Command::new("/usr/bin/codesign").args(["-d", "-vv"]).arg(app).stdin(Stdio::null()).output() else { return false };
    String::from_utf8_lossy(&out.stderr).lines().any(|l| l.starts_with("Authority=Developer ID Application"))
}

#[cfg(target_os = "macos")]
const SWAP: &str = r#"pid=$1 app=$2 new=$3 old=$4 dest=$5
shift 5
read -r _
while kill -0 "$pid" 2>/dev/null; do sleep 0.01; done
if mv "$app" "$old"; then
  if mv "$new" "$dest"; then rm -rf "$old"; else mv "$old" "$app"; dest=$app; fi
else dest=$app; fi
/usr/bin/open -n "$@" "$dest""#;

#[cfg(target_os = "macos")]
fn exit_pipe() -> Result<Stdio, String> {
    static HELD: std::sync::Mutex<Vec<std::io::PipeWriter>> = std::sync::Mutex::new(Vec::new());
    let (read, write) = std::io::pipe().map_err(|e| e.to_string())?;
    HELD.lock().map_err(|e| e.to_string())?.push(write);
    Ok(read.into())
}

#[cfg(target_os = "macos")]
fn relaunch_args() -> Vec<String> {
    let scripted = cfg!(feature = "devtools") && crate::devtools::scripted();
    let mut args: Vec<String> = std::env::vars().filter(|(k, _)| k.starts_with("OH_MY_NOTES_") || k.starts_with("OH_MY_NOTE_") || scripted && (k.starts_with("FDL_") || k == "HOME"))
        .flat_map(|(k, v)| ["--env".to_string(), format!("{k}={v}")]).collect();
    if scripted {
        args.push("-g".into());
        if let Ok(log) = std::env::var("FDL_RELAUNCH_LOG") { args.extend(["--stdout".into(), log.clone(), "--stderr".into(), log]); }
    }
    args
}

#[cfg(target_os = "macos")]
fn start_installer(new: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let app = app_bundle().ok_or_else(|| crate::settings::tr("找不到正在运行的应用", "Could not find the running app").to_string())?;
    let parent = app.parent().ok_or("parent")?;
    if app.to_string_lossy().contains("/AppTranslocation/") {
        return Err(crate::settings::tr("请先把 Oh My Notes 移到「应用程序」文件夹，再更新", "Move Oh My Notes to the Applications folder first, then update").into());
    }
    let probe = parent.join(format!(".oh-my-notes-update-{}", fdl_core::vfs::process_id()));
    if let Err(e) = std::fs::create_dir(&probe) {
        if e.kind() == std::io::ErrorKind::ReadOnlyFilesystem {
            return Err(crate::settings::tr("Oh My Notes 正在安装盘里运行。请先把它拖到「应用程序」文件夹，从那里打开后再更新", "Oh My Notes is running from the installer disk image. Drag it to the Applications folder, open it from there, then update").into());
        }
        return Err(crate::localized_format!("没有写入 {} 的权限，请从网站下载新版本", "No permission to write to {}. Download the new version from the website instead.", parent.display()));
    }
    let _ = std::fs::remove_dir(&probe);
    let old = parent.join(format!(".oh-my-notes-old-{}.app", fdl_core::vfs::process_id()));
    let env = relaunch_args();
    Command::new("/bin/sh").arg("-c").arg(SWAP).arg("sh")
        .arg(fdl_core::vfs::process_id().to_string()).arg(&app).arg(new).arg(&old).arg(&app).args(env)
        .stdin(exit_pipe()?).stdout(Stdio::null()).stderr(Stdio::null())
        .process_group(0).spawn().map(drop).map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
fn start_installer(setup: &Path) -> Result<(), String> {
    let dir = setup.parent().ok_or("parent")?;
    let version = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let swap = fdl_core::app_dirs::env_var("OH_MY_NOTES_UPDATE_SWAP", "OH_MY_NOTE_UPDATE_SWAP").is_none_or(|v| v != "0");
    let files = if swap && dir.join("files.ok").is_file() && dir.join("files").is_dir() { dir.join("files") } else { PathBuf::new() };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app = exe.parent().ok_or("app")?;
    command(&exe).arg("--update-swap").arg(fdl_core::vfs::process_id().to_string()).arg(setup).arg(&files).arg(app).arg(&version)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map(drop).map_err(|e| e.to_string())
}

#[cfg(any(test, target_os = "windows"))]
fn validate_swap_inputs(files: &Path, app: &Path) -> Result<Vec<std::ffi::OsString>, String> {
    let mark = |d: &Path| std::fs::read_to_string(d.join("registration")).map(|s| s.trim().to_owned());
    if files.as_os_str().is_empty() { return Err(String::new()) }
    if !app.join("unins000.exe").is_file() { return Err("no uninstaller beside the app".into()) }
    let installed = mark(app).map_err(|_| "the installed copy predates swapping")?;
    if mark(files).map_err(|e| e.to_string())? != installed { return Err("the new version registers something else".into()) }
    let names: Vec<_> = std::fs::read_dir(files).map_err(|e| e.to_string())?.flatten().map(|e| e.file_name()).collect();
    if let Some(n) = names.iter().find(|n| !app.join(n).exists()) { return Err(format!("the new version adds {}", n.to_string_lossy())) }
    Ok(names)
}

#[cfg(any(test, target_os = "windows"))]
fn swap_files_with_rollback(files: &Path, app: &Path, old: &Path, names: &[std::ffi::OsString]) -> std::io::Result<()> {
    let (mut moved, mut placed) = (vec![], vec![]);
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(old)?;
        for n in names {
            std::fs::rename(app.join(n), old.join(n))?;
            moved.push(n);
            std::fs::rename(files.join(n), app.join(n))?;
            placed.push(n);
        }
        Ok(())
    })();
    if let Err(e) = result {
        for n in placed.into_iter().rev() { let _ = std::fs::rename(app.join(n), files.join(n)); }
        for n in moved.into_iter().rev() { let _ = std::fs::rename(old.join(n), app.join(n)); }
        let _ = std::fs::remove_dir_all(old);
        return Err(e);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn swap_main(args: &[std::ffi::OsString]) -> i32 {
    let [pid, setup, files, app, version] = args else { return 2 };
    let pid: u32 = pid.to_string_lossy().parse().unwrap_or(0);
    let (setup, files, app, version) = (PathBuf::from(setup), PathBuf::from(files), PathBuf::from(app), version.to_string_lossy().into_owned());
    let note = |m: &str| crate::logging::append(&format!("update: {m}"));
    let installer = || { if let Err(e) = command(&setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/UPDATE=1"]).spawn() { note(&format!("the installer did not start: {e}")) } };
    let names = validate_swap_inputs(&files, &app);
    wait_exit(pid);
    let names = match names {
        Ok(names) => names,
        Err(why) => { if !why.is_empty() { note(&format!("not moving the new files in ({why}); running the installer")) } installer(); return 0 }
    };
    let t = std::time::Instant::now();
    let old = app.join(format!(".update-old-{pid}"));
    if let Err(e) = swap_files_with_rollback(&files, &app, &old, &names) {
        note(&format!("moving the new files in failed ({e}); running the installer"));
        installer();
        return 0
    }
    if let Err(e) = Command::new(app.join("oh_my_notes.exe")).current_dir(&app).spawn() { note(&format!("the new version did not start: {e}")) }
    let swapped = t.elapsed().as_millis();
    if let Err(e) = register(&app, &version, &old) { note(&format!("the uninstaller's entry still says the old version: {e}")) }
    let _ = std::fs::remove_dir_all(&files);
    let _ = std::fs::remove_file(files.with_file_name("files.ok"));
    note(&format!("{version} moved in and started in {swapped} ms"));
    0
}

#[cfg(target_os = "windows")]
fn wait_exit(pid: u32) {
    use windows::Win32::{Foundation::CloseHandle, System::Threading::{OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE}};
    let Ok(h) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else { return };
    unsafe { WaitForSingleObject(h, INFINITE); let _ = CloseHandle(h); }
}

#[cfg(target_os = "windows")]
fn register(app: &Path, version: &str, aside: &Path) -> Result<(), String> {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8F3B4A7E-2D91-4C6A-B5E0-91A2F4C83D17}_is1";
    fn size(d: &Path, skip: &Path) -> u64 {
        std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.path() != skip)
            .map(|e| if e.file_type().is_ok_and(|t| t.is_dir()) { size(&e.path(), skip) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
    }
    let here = |l: &str| l.trim_end_matches('\\').eq_ignore_ascii_case(app.to_string_lossy().trim_end_matches('\\'));
    let mut found = false;
    for root in [windows_registry::CURRENT_USER, windows_registry::LOCAL_MACHINE] {
        let Ok(k) = root.options().read().write().open(KEY) else { continue };
        if !k.get_string("InstallLocation").is_ok_and(|l| here(&l)) { continue }
        found = true;
        let e = |e: windows_registry::Result<()>| e.map_err(|e| e.to_string());
        if let (Ok(name), Ok(was)) = (k.get_string("DisplayName"), k.get_string("DisplayVersion")) && !was.is_empty() { e(k.set_string("DisplayName", name.replace(&was, version)))? }
        e(k.set_string("DisplayVersion", version))?;
        let now = unsafe { GetLocalTime() };
        e(k.set_string("InstallDate", format!("{:04}{:02}{:02}", now.wYear, now.wMonth, now.wDay)))?;
        let mut v = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        let (major, minor) = (v.next().unwrap_or(0), v.next().unwrap_or(0));
        for n in ["MajorVersion", "VersionMajor"] { e(k.set_u32(n, major))? }
        for n in ["MinorVersion", "VersionMinor"] { e(k.set_u32(n, minor))? }
        e(k.set_u32("EstimatedSize", (size(app, aside) / 1024) as u32))?;
    }
    if found { Ok(()) } else { Err("no entry for this folder".into()) }
}

#[cfg(target_os = "windows")]
fn tidy_moved_aside() {
    let Some(app) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else { return };
    let Ok(entries) = std::fs::read_dir(&app) else { return };
    for e in entries.flatten() {
        if !e.file_name().to_string_lossy().starts_with(".update-old-") { continue }
        for _ in 0..120 {
            if std::fs::remove_dir_all(e.path()).is_ok() || !e.path().exists() { break }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{background_enabled, backoff, can_start_check, curl_proxy_from, curl_via, every, should_check_policy, stale, swap_files_with_rollback, toast_due, updates_dir_from, validate_swap_inputs, woke, BASE, CurlProxy, EVERY, LOOK_EVERY, State, download_verified, newer, newest_staged, offers, part_name, policy_comment, required_version, signed, stage_package, tidy_in, uncached, validate, verified, verify_policy, Manifest, Policy};
    use std::time::Duration;

    #[test]
    fn versions_compare_numerically() {
        assert!(newer("0.0.2", "0.0.1"));
        assert!(!newer("0.0.1", "0.0.1"));
        assert!(!newer("0.0.0", "0.0.1"));
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("0.2", "0.1.9"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.1.3", "0.1.3"));
        assert!(!newer("0.1.3.0", "0.1.3"));
        assert!(!newer("0.1.2", "0.1.3"));
        assert!(!newer("0.1.x", "0.1.3"));
        assert!(!newer("0.1.15-rc.1", "0.1.15-rc.1"));
        assert!(newer("0.1.15-rc.1", "0.1.14"));
        assert!(!newer("0.1.15-rc.2", "0.1.15-rc.1"));
        assert!(newer("0.1.15", "0.1.15-rc.1"));
        assert!(!newer("0.1.15-rc.1", "0.1.15"));
    }

    const TEST_KEY: &str = "RWSnPXVf5XPrSdXPTVonP7eCd3N3M27EgS7nsBZffG4ljwUXiW+T+ulj";
    const TEST_SIG: &str = "untrusted comment: signature from minisign secret key
RUSnPXVf5XPrSU5y6ABDwe5tdQthdtUhG7CSgUr/mt2rU2jNgpBsHyfG5e30jO074JJUGYHwkzQUPoVGzCCIBDOBdZvT9uPlPAU=
trusted comment: oh-my-notes-0.2.0-macos-arm64.zip
52C2aGqKel6urEKk8gJosAYdhV7z+0O71g4eCMgV5V2ASTPAZqe2oZdpOCegRWzhYWHIc+DRAboDruSXHqq5AA==
";

    fn manifest(version: &str, url: &str, comment: &str) -> Manifest {
        let signature = TEST_SIG.replace("trusted comment: oh-my-notes-0.2.0-macos-arm64.zip", &format!("trusted comment: {comment}"));
        Manifest { version: version.into(), url: url.into(), size: 11, signature, release_url: String::new(), asset_name: String::new(), notes: String::new() }
    }

    #[test]
    fn packages_verify_only_under_their_own_name() {
        let key = minisign_verify::PublicKey::from_base64(TEST_KEY).unwrap();
        let name = "oh-my-notes-0.2.0-macos-arm64.zip";
        assert!(signed(b"oh-my-notes", TEST_SIG, name, &key));
        assert!(!signed(b"oh-my-noteS", TEST_SIG, name, &key));
        assert!(!signed(b"oh-my-notes", TEST_SIG, "oh-my-notes-0.9.0-macos-arm64.zip", &key));
        let renamed = TEST_SIG.replace("0.2.0", "0.9.0");
        assert!(!signed(b"oh-my-notes", &renamed, "oh-my-notes-0.9.0-macos-arm64.zip", &key));
    }

    fn serve(bodies: Vec<&'static [u8]>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v0.2.0/oh-my-notes-0.2.0-macos-arm64.zip", listener.local_addr().unwrap());
        let seen = std::thread::spawn(move || bodies.into_iter().map(|body| {
            let (mut conn, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(conn.try_clone().unwrap());
            let mut asked = String::new();
            loop { let mut line = String::new(); if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break } asked += &line; }
            write!(conn, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            conn.write_all(body).unwrap();
            asked
        }).collect());
        (url, seen)
    }

    #[test]
    fn a_package_that_does_not_match_is_fetched_again_past_caches() {
        let key = minisign_verify::PublicKey::from_base64(TEST_KEY).unwrap();
        let name = "oh-my-notes-0.2.0-macos-arm64.zip";
        let dir = fdl_core::vfs::TestDir::new("omn-update-test");
        std::fs::create_dir_all(&dir).unwrap();
        let part = dir.join(format!("{name}.part"));
        let (url, seen) = serve(vec![b"stale package", b"oh-my-notes"]);
        let m = manifest("0.2.0", &url, name);
        assert_eq!(download_verified(&m, name, &key, &part), Ok(()));
        assert_eq!(std::fs::read(&part).unwrap(), b"oh-my-notes");
        let asked = seen.join().unwrap();
        assert!(!asked[0].contains("nocache") && !asked[0].to_lowercase().contains("cache-control"), "the first try is a plain one: {}", asked[0]);
        assert!(asked[1].starts_with("GET /v0.2.0/oh-my-notes-0.2.0-macos-arm64.zip?nocache="), "{}", asked[1]);
        let low = asked[1].to_lowercase();
        assert!(low.contains("cache-control: no-cache") && low.contains("pragma: no-cache"), "{}", asked[1]);
        let (url, seen) = serve(vec![b"oh-my-noteS", b"oh-my-noteS"]);
        let err = download_verified(&manifest("0.2.0", &url, name), name, &key, &part).unwrap_err();
        assert_eq!(seen.join().unwrap().len(), 2);
        assert!(err.contains("network cache") || err.contains("网络缓存"), "{err}");
        assert!(err.ends_with("(signature)"), "{err}");
        assert_eq!(std::fs::read(&part).unwrap(), b"oh-my-noteS", "the second copy stays to look at (the next download clears it)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp() -> fdl_core::vfs::TestDir {
        let dir = fdl_core::vfs::TestDir::new("omn-update-test");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_staged_package_is_reused_and_a_bad_one_discarded() {
        let key = minisign_verify::PublicKey::from_base64(TEST_KEY).unwrap();
        let name = "oh-my-notes-0.2.0-macos-arm64.zip";
        let root = temp();
        let dir = root.join("0.2.0");
        let (url, seen) = serve(vec![b"oh-my-notes"]);
        let m = manifest("0.2.0", &url, name);
        assert_eq!(stage_package(&m, &dir, name, &key, true), Ok(dir.join(name)));
        assert_eq!(seen.join().unwrap().len(), 1);
        assert!(verified(&dir.join(name), &m, name, &key));
        assert!(!dir.join(part_name(name)).exists());
        assert_eq!(newest_staged(&root, "0.1.9"), Some(m.clone()), "a later launch finds it");
        assert_eq!(newest_staged(&root, "0.2.0"), None, "not once it runs that version");
        assert_eq!(stage_package(&m, &dir, name, &key, true), Ok(dir.join(name)));
        assert_eq!(stage_package(&m, &dir, name, &key, false), Ok(dir.join(name)));
        std::fs::write(dir.join(name), b"oh-my-noteS").unwrap();
        assert!(stage_package(&m, &dir, name, &key, false).is_err());
        assert!(!dir.join(name).exists() && !dir.join("manifest.json").exists());
        assert_eq!(newest_staged(&root, "0.1.9"), None);
        let (url, seen) = serve(vec![b"oh-my-noteS", b"oh-my-noteS"]);
        let err = stage_package(&manifest("0.2.0", &url, name), &dir, name, &key, true).unwrap_err();
        assert_eq!(seen.join().unwrap().len(), 2);
        assert!(err.ends_with("(signature)"), "{err}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn launches_keep_only_the_newest_staged_version() {
        let root = temp();
        let put = |path: &str, text: &str| { let p = root.join(path); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, text).unwrap(); };
        let m = |v: &str| serde_json::to_string(&manifest(v, &format!("https://downloads.ohmynotes.example/v{v}/oh-my-notes-{v}-macos-arm64.zip"), "x")).unwrap();
        put("0.2.0/manifest.json", &m("0.2.0"));
        put("0.2.0/oh-my-notes-0.2.0-macos-arm64.zip", "old");
        put("0.3.0/manifest.json", &m("0.3.0"));
        put("0.3.0/oh-my-notes-0.3.0-macos-arm64.zip", "superseded");
        put("0.3.0/app-41/Oh My Notes.app/Contents/Info.plist", "a running copy's, about to install");
        put("0.4.0/manifest.json", &m("0.4.0"));
        put("0.4.0/oh-my-notes-0.4.0-macos-arm64.zip", "newest");
        put("0.4.0/oh-my-notes-0.4.0-macos-arm64.zip.part-41", "still downloading");
        put("0.4.0/oh-my-notes-0.4.0-macos-arm64.zip.part-42", "left by a crash");
        put("0.4.0/app-42/Oh My Notes.app/Contents/Info.plist", "left by a copy that quit");
        put("0.9.0/manifest.json", &m("0.4.0"));
        put("oh-my-notes-0.2.0-macos-arm64.zip", "loose");
        put("app/Oh My Notes.app/Contents/Info.plist", "loose");
        tidy_in(&root, "0.2.1", |pid| pid == 41);
        let mut left: Vec<String> = walkdir(&root);
        left.sort();
        assert_eq!(left, ["0.3.0/app-41/Oh My Notes.app/Contents/Info.plist", "0.4.0/manifest.json", "0.4.0/oh-my-notes-0.4.0-macos-arm64.zip", "0.4.0/oh-my-notes-0.4.0-macos-arm64.zip.part-41"]);
        tidy_in(&root, "0.4.0", |_| false);
        assert!(walkdir(&root).is_empty(), "{:?}", walkdir(&root));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn walkdir(root: &std::path::Path) -> Vec<String> {
        fn go(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.path().is_dir() { go(&e.path(), root, out) } else { out.push(e.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")) }
            }
        }
        let mut out = vec![];
        go(root, root, &mut out);
        out
    }

    #[test]
    fn looks_again_soon_after_a_release() {
        assert_eq!(every(true), Duration::from_secs(3600));
        assert_eq!(every(false), Duration::from_secs(6 * 3600));
        assert!(!stale(None));
        assert!(!stale(Some(Duration::from_secs(59 * 60))));
        assert!(stale(Some(EVERY)));
        assert!(!woke(None));
        assert!(!woke(Some(LOOK_EVERY + Duration::from_secs(5))));
        assert!(woke(Some(Duration::from_secs(3 * 3600))));
    }

    #[test]
    fn the_ready_toast_comes_once_per_version() {
        assert!(toast_due("", "0.2.7", false));
        assert!(!toast_due("0.2.7", "0.2.7", false));
        assert!(toast_due("0.2.7", "0.2.8", false));
        assert!(!toast_due("", "0.2.7", true));
    }

    #[test]
    fn failures_back_off_up_to_the_usual_interval() {
        let mins: Vec<u64> = (1..=7).map(|n| backoff(n).as_secs() / 60).collect();
        assert_eq!(mins, [10, 30, 60, 60, 60, 60, 60]);
        assert_eq!(backoff(0), Duration::from_secs(600));
        assert!(backoff(u32::MAX) <= super::EVERY);
    }

    #[test]
    fn no_cache_queries_join_what_is_there() {
        assert!(uncached("https://downloads.ohmynotes.example/v1/a.zip").starts_with("https://downloads.ohmynotes.example/v1/a.zip?nocache="));
        assert!(uncached("https://x.example/a.zip?sig=1").starts_with("https://x.example/a.zip?sig=1&nocache="));
        assert_ne!(uncached("u"), uncached("u"));
    }

    #[test]
    fn manifests_must_name_the_signed_package() {
        const TEST_PACKAGES: &str = "https://downloads.ohmynotes.example/";
        let check = |m: &Manifest, p: &str, t: bool| super::validate_against(m, p, TEST_PACKAGES, t);
        let ok = manifest("0.2.0", "https://downloads.ohmynotes.example/v0.2.0/oh-my-notes-0.2.0-macos-arm64.zip", "oh-my-notes-0.2.0-macos-arm64.zip");
        assert!(validate(&ok, "macos-arm64", false).is_err(), "unconfigured default rejects all remote hosts");
        assert_eq!(check(&ok, "macos-arm64", false), Ok(()));
        assert!(check(&ok, "macos-x86_64", false).is_err());
        let intel = manifest("0.2.0", "https://downloads.ohmynotes.example/v0.2.0/oh-my-notes-0.2.0-macos-x86_64.zip", "oh-my-notes-0.2.0-macos-x86_64.zip");
        assert_eq!(check(&intel, "macos-x86_64", false), Ok(()));
        assert!(check(&intel, "macos-arm64", false).is_err());
        let replay = manifest("0.9.0", "https://downloads.ohmynotes.example/v0.2.0/oh-my-notes-0.2.0-macos-arm64.zip", "oh-my-notes-0.2.0-macos-arm64.zip");
        assert!(check(&replay, "macos-arm64", false).is_err());
        let renamed = manifest("0.9.0", "https://downloads.ohmynotes.example/v0.9.0/oh-my-notes-0.9.0-macos-arm64.zip", "oh-my-notes-0.2.0-macos-arm64.zip");
        assert!(check(&renamed, "macos-arm64", false).is_err());
        let http = manifest("0.2.0", "http://downloads.ohmynotes.example/v0.2.0/oh-my-notes-0.2.0-macos-arm64.zip", "oh-my-notes-0.2.0-macos-arm64.zip");
        assert!(check(&http, "macos-arm64", false).is_err());
        assert_eq!(check(&http, "macos-arm64", true), Ok(()));
        for url in ["https://evil.example/v0.2.0/oh-my-notes-0.2.0-macos-arm64.zip", "https://downloads.ohmynotes.example.evil.example/oh-my-notes-0.2.0-macos-arm64.zip", "https://evil.example/downloads.ohmynotes.example/oh-my-notes-0.2.0-macos-arm64.zip"] {
            assert!(check(&manifest("0.2.0", url, "oh-my-notes-0.2.0-macos-arm64.zip"), "macos-arm64", false).is_err(), "{url}");
        }
        let windows = manifest("0.2.0", "https://downloads.ohmynotes.example/v0.2.0/oh-my-notes-0.2.0-windows-x64-setup.exe", "oh-my-notes-0.2.0-windows-x64-setup.exe");
        assert_eq!(check(&windows, "windows-x64", false), Ok(()));
        assert!(check(&windows, "windows-arm64", false).is_err());
        assert!(check(&windows, "macos-arm64", false).is_err());
        let windows_arm64 = manifest("0.2.0", "https://downloads.ohmynotes.example/v0.2.0/oh-my-notes-0.2.0-windows-arm64-setup.exe", "oh-my-notes-0.2.0-windows-arm64-setup.exe");
        assert_eq!(check(&windows_arm64, "windows-arm64", false), Ok(()));
        assert!(check(&windows_arm64, "windows-x64", false).is_err());
    }

    const POLICY_KEY: &str = "RWTLmOx6FvBbZvjjHwo2a7eVAk1RsjsXFCsha0lCghWjwrucgCRL76DM";
    const OTHER_KEY: &str = "RWRNcaZz4FI9WRJkrXqzzBuEhhJtsHnwRhtBrLkrgfhtzeL7YnXKS6MS";
    const POLICY: &str = r#"{"policy": "{\"message_en\":\"Fixes data loss.\",\"message_zh\":\"修复数据丢失。\",\"min_version\":\"0.2.0\",\"platforms\":{\"windows-x64\":\"0.3.0\"}}", "signature": "untrusted comment: signature from minisign secret key\nRUTLmOx6FvBbZvnd0CCUhC/UfcgME7YJXyqyhMNYlnZdyVzsMdv47i4HMVfwA8YY8TbYlVsNPJQ6mC0DHDzkcLT8YksOEPbvuwk=\ntrusted comment: oh-my-notes-policy sha256:ee553349d0473ae4478131f7fb7f00448d9cef47d746f9491f4536ab4e1b17a5\njRC57xe8TT7oyWeJm68Nvfn7itlV//DfJJHkep2mCse4rXqLnwp0AtPVquYRUDFFRl+Mo2KkUY4U+GcS+BNBCw==\n"}"#;

    #[test]
    fn policies_verify_only_as_signed() {
        let key = minisign_verify::PublicKey::from_base64(POLICY_KEY).unwrap();
        let p = verify_policy(POLICY.as_bytes(), &key).expect("genuine policy");
        assert_eq!(p.min_version, "0.2.0");
        assert_eq!(p.platforms.get("windows-x64").map(String::as_str), Some("0.3.0"));
        assert_eq!(p.message_zh, "修复数据丢失。");
        assert!(verify_policy(POLICY.as_bytes(), &minisign_verify::PublicKey::from_base64(OTHER_KEY).unwrap()).is_none());
        let raised = POLICY.replace(r#"\"min_version\":\"0.2.0\""#, r#"\"min_version\":\"0.9.0\""#);
        assert_ne!(raised, POLICY);
        assert!(verify_policy(raised.as_bytes(), &key).is_none());
        let body: serde_json::Value = serde_json::from_str(&raised).unwrap();
        let rehashed = raised.replace("ee553349d0473ae4478131f7fb7f00448d9cef47d746f9491f4536ab4e1b17a5", policy_comment(body["policy"].as_str().unwrap()).trim_start_matches("oh-my-notes-policy sha256:"));
        assert!(verify_policy(rehashed.as_bytes(), &key).is_none());
        let package_sig = serde_json::json!({ "policy": "oh-my-notes", "signature": TEST_SIG }).to_string();
        assert!(verify_policy(package_sig.as_bytes(), &minisign_verify::PublicKey::from_base64(TEST_KEY).unwrap()).is_none());
        let sig = serde_json::from_str::<serde_json::Value>(POLICY).unwrap()["signature"].as_str().unwrap().to_string();
        assert!(!signed(b"oh-my-notes", &sig, "oh-my-notes-0.2.0-macos-arm64.zip", &key));
        assert!(verify_policy(b"<html>not found</html>", &key).is_none());
        let manifest = serde_json::json!({ "version": "0.2.0", "url": "https://downloads.ohmynotes.example/v0.2.0/oh-my-notes-0.2.0-macos-arm64.zip", "size": 11, "signature": TEST_SIG }).to_string();
        assert!(verify_policy(manifest.as_bytes(), &key).is_none());
    }

    #[test]
    fn policies_require_only_newer_versions() {
        let p: Policy = serde_json::from_str(r#"{"min_version":"0.2.0","platforms":{"windows-x64":"0.3.0","windows-arm64":"0.3.1"},"later":"ignored"}"#).unwrap();
        assert_eq!(required_version(&p, "macos-arm64", "0.1.14").as_deref(), Some("0.2.0"));
        assert_eq!(required_version(&p, "macos-arm64", "0.2.0"), None);
        assert_eq!(required_version(&p, "macos-arm64", "0.2.1"), None);
        assert_eq!(required_version(&p, "windows-x64", "0.2.0").as_deref(), Some("0.3.0"));
        assert_eq!(required_version(&p, "windows-x64", "0.3.0"), None);
        assert_eq!(required_version(&p, "windows-arm64", "0.3.0").as_deref(), Some("0.3.1"));
        assert_eq!(required_version(&p, "windows-arm64", "0.3.1"), None);
        assert_eq!(required_version(&Policy::default(), "macos-arm64", "0.0.1"), None);
        assert_eq!(required_version(&serde_json::from_str::<Policy>("{}").unwrap(), "macos-arm64", "0.0.1"), None);
        let bad: Policy = serde_json::from_str(r#"{"min_version":"0.2.x"}"#).unwrap();
        assert_eq!(required_version(&bad, "macos-arm64", "0.1.0"), None);
        let one: Policy = serde_json::from_str(r#"{"platforms":{"windows-x64":"0.2.0"}}"#).unwrap();
        assert_eq!(required_version(&one, "macos-arm64", "0.1.0"), None);
        assert_eq!(required_version(&one, "windows-x64", "0.1.0").as_deref(), Some("0.2.0"));
    }

    #[test]
    fn a_policy_ahead_of_the_packages_forces_nothing() {
        let m = manifest("0.2.0", "https://downloads.ohmynotes.example/v0.2.0/oh-my-notes-0.2.0-macos-arm64.zip", "oh-my-notes-0.2.0-macos-arm64.zip");
        assert!(offers(&m, "0.2.0"));
        assert!(offers(&m, "0.1.15"));
        assert!(!offers(&m, "0.2.1"));
        assert!(!offers(&m, "1.0"));
    }

    #[test]
    fn policy_check_respects_auto_update_and_proxy_sanitization() {
        use fdl_core::remote::proxy::{Route, Source};
        assert!(!should_check_policy(false, false, None, false));
        assert!(!should_check_policy(false, false, None, true));
        assert!(should_check_policy(true, false, None, false));
        assert!(!should_check_policy(true, true, None, false));

        let env_route = Route { proxies: vec![" http://127.0.0.1:7890 ".into()], direct: false, bypass: "localhost".into(), from: Source::Env };
        let cp = curl_proxy_from(&env_route).expect("env proxy preserved");
        assert_eq!(cp, CurlProxy { url: "http://127.0.0.1:7890".into(), bypass: "localhost".into(), direct: false });
        let bad_route = Route { proxies: vec!["http://bad host:7890".into()], direct: true, bypass: "localhost".into(), from: Source::Manual };
        assert!(curl_proxy_from(&bad_route).is_none());

        let direct_cmd = curl_via(true, None);
        let args: Vec<_> = direct_cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(args.windows(2).any(|w| w == ["--noproxy", "*"]), "{args:?}");
        let envs: Vec<_> = direct_cmd.get_envs().collect();
        assert!(envs.iter().any(|(k, v)| k.eq_ignore_ascii_case("HTTPS_PROXY") && v.is_none()), "{envs:?}");
    }

    #[test]
    fn github_default_endpoint_and_background_loop_guards() {
        use super::{CheckTarget, GITHUB_LATEST_API, RELEASES_LATEST_URL, RELEASES_URL, REPO_URL, background_enabled_runtime, resolve_check_target};
        assert_eq!(REPO_URL, "https://github.com/retvyn/oh-my-notes");
        assert_eq!(RELEASES_URL, "https://github.com/retvyn/oh-my-notes/releases");
        assert_eq!(RELEASES_LATEST_URL, "https://github.com/retvyn/oh-my-notes/releases/latest");
        assert_eq!(GITHUB_LATEST_API, "https://api.github.com/repos/retvyn/oh-my-notes/releases/latest");
        assert!(!GITHUB_LATEST_API.is_empty());
        assert!(BASE.is_empty());
        assert!(super::PACKAGES.is_empty());
        assert!(super::KEY.is_empty() || option_env!("OH_MY_NOTES_UPDATE_PUBKEY").is_some() || option_env!("OH_MY_NOTE_UPDATE_PUBKEY").is_some());
        assert!(background_enabled_runtime());
        assert!(background_enabled(GITHUB_LATEST_API, "", false, false, false));
        assert!(!background_enabled(GITHUB_LATEST_API, "", false, true, false));
        assert!(!background_enabled(GITHUB_LATEST_API, "", true, true, false));
        assert!(!background_enabled(GITHUB_LATEST_API, "", false, false, true));
        assert!(background_enabled(GITHUB_LATEST_API, "", true, false, true));
        assert!(!background_enabled("", "", false, false, false));
        assert!(background_enabled("", "", true, false, false));
        assert!(background_enabled("", "https://updates.ohmynotes.example", false, false, false));

        assert_eq!(
            resolve_check_target(None, None, "", "", false, false, Some("macos-arm64")),
            CheckTarget::GitHubReleases { endpoint: GITHUB_LATEST_API.into() }
        );
        assert_eq!(
            resolve_check_target(None, Some("http://127.0.0.1:8080/releases/latest"), "", "", false, false, Some("macos-arm64")),
            CheckTarget::GitHubReleases { endpoint: "http://127.0.0.1:8080/releases/latest".into() }
        );
        assert_eq!(
            resolve_check_target(None, Some("http://127.0.0.1:8080/releases/latest"), "", "", true, false, Some("macos-arm64")),
            CheckTarget::GitHubReleases { endpoint: "http://127.0.0.1:8080/releases/latest".into() }
        );
        assert_eq!(
            resolve_check_target(None, Some("http://127.0.0.1:8080/latest"), "", "", true, false, Some("macos-arm64")),
            CheckTarget::SignedManifest { base: "http://127.0.0.1:8080/latest".into() }
        );
        assert_eq!(
            resolve_check_target(Some("http://127.0.0.1:8080"), None, "", "", true, false, Some("macos-arm64")),
            CheckTarget::SignedManifest { base: "http://127.0.0.1:8080".into() }
        );
        assert_eq!(
            resolve_check_target(None, None, "https://updates.example", "https://pkg.example/", true, true, Some("macos-arm64")),
            CheckTarget::SignedManifest { base: "https://updates.example".into() }
        );

        assert!(can_start_check(&State::Idle, false, false, false));
        assert!(!can_start_check(&State::Idle, true, false, false));
        assert!(!can_start_check(&State::Idle, true, false, true));
        assert!(!can_start_check(&State::Idle, false, true, false));
        assert!(!can_start_check(&State::Unsupported, false, false, false));
        assert!(can_start_check(&State::Unsupported, false, false, true));
        assert!(!can_start_check(&State::Checking, false, false, false));

        let home = std::path::Path::new("/tmp/omn-home");
        let explicit = std::path::Path::new("/tmp/omn-upd");
        let redir = std::path::Path::new("/tmp/omn-redir");
        assert_eq!(updates_dir_from(Some(redir), Some(explicit.as_os_str()), Some(home.as_os_str())), redir);
        assert_eq!(updates_dir_from(None, Some(explicit.as_os_str()), Some(home.as_os_str())), explicit);
        assert_eq!(updates_dir_from(None, None, Some(home.as_os_str())), home.join(".ohmynote").join("updates"));
    }

    #[test]
    fn swap_validates_registration_and_rolls_back_on_partial_failure() {
        let root = temp();
        let app = root.join("app");
        let files = root.join("files");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&files).unwrap();
        assert!(validate_swap_inputs(std::path::Path::new(""), &app).is_err());
        assert!(validate_swap_inputs(&files, &app).is_err());

        std::fs::write(app.join("unins000.exe"), b"u").unwrap();
        assert!(validate_swap_inputs(&files, &app).is_err());
        std::fs::write(app.join("registration"), "v1\n").unwrap();
        std::fs::write(files.join("registration"), "v2\n").unwrap();
        assert!(validate_swap_inputs(&files, &app).is_err());

        std::fs::write(files.join("registration"), "v1\n").unwrap();
        std::fs::write(app.join("oh_my_notes.exe"), b"old-exe").unwrap();
        std::fs::write(files.join("oh_my_notes.exe"), b"new-exe").unwrap();
        std::fs::write(files.join("extra.dll"), b"new-file").unwrap();
        assert!(validate_swap_inputs(&files, &app).is_err());
        std::fs::remove_file(files.join("extra.dll")).unwrap();

        let names = validate_swap_inputs(&files, &app).unwrap();
        assert_eq!(names.len(), 2);

        let mut bad_names = vec![std::ffi::OsString::from("oh_my_notes.exe"), std::ffi::OsString::from("missing.exe")];
        std::fs::write(app.join("missing.exe"), b"old-missing").unwrap();
        let old = app.join(".update-old-1");
        assert!(swap_files_with_rollback(&files, &app, &old, &bad_names).is_err());
        assert_eq!(std::fs::read(app.join("oh_my_notes.exe")).unwrap(), b"old-exe");
        assert_eq!(std::fs::read(app.join("missing.exe")).unwrap(), b"old-missing");
        assert_eq!(std::fs::read(files.join("oh_my_notes.exe")).unwrap(), b"new-exe");
        assert!(!old.exists());

        bad_names.pop();
        bad_names.push(std::ffi::OsString::from("registration"));
        swap_files_with_rollback(&files, &app, &old, &bad_names).unwrap();
        assert_eq!(std::fs::read(app.join("oh_my_notes.exe")).unwrap(), b"new-exe");
        assert_eq!(std::fs::read(old.join("oh_my_notes.exe")).unwrap(), b"old-exe");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn github_releases_parser_handles_404_versions_assets_notes_and_errors() {
        use super::{CheckOutcome, Error, RELEASES_LATEST_URL, RELEASES_URL, extract_release_notes, parse_github_release, split_curl_status};
        assert_eq!(parse_github_release(404, b"{\"message\":\"Not Found\"}", "0.0.1", Some("macos-arm64")), Ok(CheckOutcome::Current));
        assert_eq!(parse_github_release(404, b"", "0.0.1", Some("macos-arm64")), Ok(CheckOutcome::Current));

        let same = br#"{"tag_name":"v0.0.1","html_url":"https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.1","draft":false,"prerelease":false}"#;
        assert_eq!(parse_github_release(200, same, "0.0.1", Some("macos-arm64")), Ok(CheckOutcome::Current));

        let older = br#"{"tag_name":"v0.0.0","html_url":"https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.0"}"#;
        assert_eq!(parse_github_release(200, older, "0.0.1", Some("macos-arm64")), Ok(CheckOutcome::Current));

        let draft = br#"{"tag_name":"v0.0.2","html_url":"https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2","draft":true}"#;
        assert_eq!(parse_github_release(200, draft, "0.0.1", Some("macos-arm64")), Ok(CheckOutcome::Current));

        let pre = br#"{"tag_name":"v0.0.2","html_url":"https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2","prerelease":true}"#;
        assert_eq!(parse_github_release(200, pre, "0.0.1", Some("macos-arm64")), Ok(CheckOutcome::Current));

        let full_release = serde_json::json!({
            "tag_name": "v0.0.2",
            "html_url": "https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2",
            "body": "## What's Changed\n| Platform | Asset |\n|---|---|\n| macOS | dmg |\n- Faster startup\n- Better sync",
            "draft": false,
            "prerelease": false,
            "assets": [
                { "name": "SHA256SUMS.txt", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/SHA256SUMS.txt" },
                { "name": "dSYM-oh-my-notes-0.0.2-macos-arm64.zip", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/dSYM-oh-my-notes-0.0.2-macos-arm64.zip" },
                { "name": "oh-my-notes-0.0.2-macos-arm64.dmg", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-macos-arm64.dmg" },
                { "name": "oh-my-notes-0.0.2-macos-arm64.zip", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-macos-arm64.zip" },
                { "name": "oh-my-notes-0.0.2-macos-x86_64.dmg", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-macos-x86_64.dmg" },
                { "name": "oh-my-notes-0.0.2-macos-x86_64.zip", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-macos-x86_64.zip" },
                { "name": "oh-my-notes-0.0.2-windows-x64-setup.exe", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-windows-x64-setup.exe" },
                { "name": "oh-my-notes-0.0.2-windows-x64-portable.zip", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-windows-x64-portable.zip" },
                { "name": "oh-my-notes-0.0.2-windows-arm64-setup.exe", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-windows-arm64-setup.exe" },
                { "name": "oh-my-notes-0.0.2-windows-arm64-portable.zip", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-windows-arm64-portable.zip" }
            ]
        }).to_string();
        for (plat, expected_name) in [
            ("macos-arm64", "oh-my-notes-0.0.2-macos-arm64.dmg"),
            ("macos-x86_64", "oh-my-notes-0.0.2-macos-x86_64.dmg"),
            ("windows-x64", "oh-my-notes-0.0.2-windows-x64-setup.exe"),
            ("windows-arm64", "oh-my-notes-0.0.2-windows-arm64-setup.exe"),
        ] {
            let Ok(CheckOutcome::Release(m)) = parse_github_release(200, full_release.as_bytes(), "0.0.1", Some(plat)) else {
                panic!("expected release for {plat}");
            };
            assert_eq!(m.version, "0.0.2");
            assert_eq!(m.asset_name, expected_name);
            assert_eq!(m.url, format!("{RELEASES_URL}/download/v0.0.2/{expected_name}"));
            assert_eq!(m.release_url, format!("{RELEASES_URL}/tag/v0.0.2"));
            assert_eq!(m.notes, "What's Changed\n- Faster startup\n- Better sync");
            assert!(m.is_release_link());
            assert!(m.has_direct_asset());
        }

        let archive_fallback = serde_json::json!({
            "tag_name": "v0.0.2",
            "html_url": "https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2",
            "body": null,
            "assets": [
                { "name": "oh-my-notes-0.0.2-macos-arm64.zip", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-macos-arm64.zip" },
                { "name": "oh-my-notes-0.0.2-windows-arm64-portable.zip", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-windows-arm64-portable.zip" }
            ]
        }).to_string();
        let Ok(CheckOutcome::Release(mac_zip)) = parse_github_release(200, archive_fallback.as_bytes(), "0.0.1", Some("macos-arm64")) else {
            panic!("expected mac zip fallback");
        };
        assert_eq!(mac_zip.asset_name, "oh-my-notes-0.0.2-macos-arm64.zip");
        assert!(mac_zip.notes.is_empty());
        let Ok(CheckOutcome::Release(win_zip)) = parse_github_release(200, archive_fallback.as_bytes(), "0.0.1", Some("windows-arm64")) else {
            panic!("expected win portable fallback");
        };
        assert_eq!(win_zip.asset_name, "oh-my-notes-0.0.2-windows-arm64-portable.zip");
        let Ok(CheckOutcome::Release(no_asset)) = parse_github_release(200, archive_fallback.as_bytes(), "0.0.1", Some("macos-x86_64")) else {
            panic!("expected html_url fallback");
        };
        assert!(no_asset.asset_name.is_empty());
        assert!(!no_asset.has_direct_asset());
        assert_eq!(no_asset.url, "https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2");

        let mixed_case = br#"{"tag_name":"v0.0.2","html_url":"https://github.com/retvyn/Oh-My-Notes/releases/tag/v0.0.2"}"#;
        let Ok(CheckOutcome::Release(mc)) = parse_github_release(200, mixed_case, "0.0.1", Some("macos-arm64")) else {
            panic!("expected mixed-case repo url acceptance");
        };
        assert_eq!(mc.url, "https://github.com/retvyn/Oh-My-Notes/releases/tag/v0.0.2");

        let spoofed = serde_json::json!({
            "tag_name": "0.0.2",
            "html_url": "https://evil.example/download",
            "assets": [
                { "name": "oh-my-notes-0.0.2-macos-arm64.dmg", "browser_download_url": "https://evil.example/oh-my-notes-0.0.2-macos-arm64.dmg" }
            ]
        }).to_string();
        assert_eq!(
            parse_github_release(200, spoofed.as_bytes(), "0.0.1", Some("macos-arm64")),
            Ok(CheckOutcome::Release(Manifest::release_link(
                "0.0.2".into(),
                RELEASES_LATEST_URL.into(),
                RELEASES_LATEST_URL.into(),
                String::new(),
                String::new(),
            )))
        );

        let long_zh = "更".repeat(300);
        let trimmed = extract_release_notes(Some(&long_zh));
        assert_eq!(trimmed.chars().count(), 241);
        assert!(trimmed.ends_with('…'));

        assert!(matches!(parse_github_release(403, b"rate limit", "0.0.1", Some("macos-arm64")), Err(Error::Failed(_))));
        assert!(matches!(parse_github_release(429, b"rate limit", "0.0.1", Some("macos-arm64")), Err(Error::Failed(_))));
        assert!(matches!(parse_github_release(500, b"boom", "0.0.1", Some("macos-arm64")), Err(Error::Failed(_))));
        assert!(matches!(parse_github_release(200, b"{not json", "0.0.1", Some("macos-arm64")), Err(Error::Failed(_))));
        assert!(matches!(parse_github_release(200, b"", "0.0.1", Some("macos-arm64")), Err(Error::Failed(_))));

        assert_eq!(split_curl_status(b"{\"ok\":true}\n200"), Some((200, &b"{\"ok\":true}"[..])));
        assert_eq!(split_curl_status(b"\n404\n"), Some((404, &b""[..])));
        assert_eq!(split_curl_status(b"bad"), None);

        let rel_manifest = Manifest::release_link("0.0.2".into(), RELEASES_LATEST_URL.into(), RELEASES_LATEST_URL.into(), String::new(), String::new());
        assert!(rel_manifest.is_release_link());
        assert_eq!(rel_manifest.release_page_url(), RELEASES_LATEST_URL);
        let signed_manifest = Manifest { version: "0.0.2".into(), url: RELEASES_URL.into(), size: 100, signature: "sig".into(), release_url: String::new(), asset_name: String::new(), notes: String::new() };
        assert!(!signed_manifest.is_release_link());
    }

    #[test]
    fn github_releases_http_fetch_sends_headers_and_handles_responses() {
        use std::io::{BufRead, Write};
        use super::{CheckOutcome, Error, RELEASES_URL, fetch_github_release_from};
        let serve_status = |responses: Vec<(&'static str, String)>| -> (String, std::thread::JoinHandle<Vec<String>>) {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/repos/retvyn/oh-my-notes/releases/latest", listener.local_addr().unwrap());
            let seen = std::thread::spawn(move || responses.into_iter().map(|(status, body)| {
                let (mut conn, _) = listener.accept().unwrap();
                let mut reader = std::io::BufReader::new(conn.try_clone().unwrap());
                let mut req = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break }
                    req += &line;
                }
                write!(conn, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                conn.write_all(body.as_bytes()).unwrap();
                req
            }).collect());
            (url, seen)
        };
        let release_json = serde_json::json!({
            "tag_name": "v0.0.2",
            "html_url": "https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2",
            "body": "## Release 0.0.2\n- Added GitHub Releases updater",
            "draft": false,
            "prerelease": false,
            "assets": [
                { "name": "oh-my-notes-0.0.2-macos-arm64.dmg", "browser_download_url": "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-macos-arm64.dmg" }
            ]
        }).to_string();
        let (url, seen) = serve_status(vec![
            ("200 OK", release_json),
            ("404 Not Found", r#"{"message":"Not Found"}"#.into()),
        ]);
        let got = fetch_github_release_from(&url, Some("macos-arm64"), "0.0.1", true).unwrap();
        let CheckOutcome::Release(m) = got else { panic!("expected Release, got {got:?}") };
        assert_eq!(m.version, "0.0.2");
        assert_eq!(m.asset_name, "oh-my-notes-0.0.2-macos-arm64.dmg");
        assert_eq!(m.url, format!("{RELEASES_URL}/download/v0.0.2/oh-my-notes-0.0.2-macos-arm64.dmg"));
        assert_eq!(m.notes, "Release 0.0.2\n- Added GitHub Releases updater");
        assert_eq!(fetch_github_release_from(&url, Some("macos-arm64"), "0.0.1", true), Ok(CheckOutcome::Current));

        let reqs = seen.join().unwrap();
        assert_eq!(reqs.len(), 2);
        let low = reqs[0].to_ascii_lowercase();
        assert!(low.contains("accept: application/vnd.github+json"), "{}", reqs[0]);
        assert!(low.contains(&format!("user-agent: oh-my-notes/{}", env!("CARGO_PKG_VERSION")).to_ascii_lowercase()), "{}", reqs[0]);

        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dead_url = format!("http://{}/repos/retvyn/oh-my-notes/releases/latest", closed.local_addr().unwrap());
        drop(closed);
        assert!(matches!(fetch_github_release_from(&dead_url, Some("macos-arm64"), "0.0.1", true), Err(Error::Failed(_))));
    }
}
