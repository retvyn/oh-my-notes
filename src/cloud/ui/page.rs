use super::*;
use crate::design::{Button, ButtonSize, Card, Item, Notice, Pointer as _, Progress, Spinner, color, geo, icon};
use gpui::FontWeight;
use crate::ui::TipExt as _;
use crate::settings::group;
use fdl_core::remote::cloud::api::{DeletedLibrary, Export, Library, Session};
use gpui::prelude::FluentBuilder;

pub struct Local { pub rows: std::collections::HashMap<String, String>, pub add: AnyElement, pub drives: std::collections::HashMap<String, String>, pub under: std::collections::HashMap<String, AnyElement> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sub { Devices, Space, Export, Conflicts, Encryption }

impl Sub {
    pub fn title(self) -> &'static str {
        match self { Sub::Devices => tr("登录的设备", "Where you’re signed in"), Sub::Space => tr("云端空间", "Cloud storage"), Sub::Export => tr("导出数据", "Export your data"), Sub::Conflicts => tr("待确认的改动", "Edits to review"), Sub::Encryption => tr("端到端加密", "End-to-end encryption") }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View { pub sub: Option<Sub>, pub elsewhere: bool, pub deleted: bool }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold { Elsewhere, Deleted }

pub fn drive_name(id: &str) -> String {
    match id {
        "icloud" => tr("iCloud 云盘", "iCloud Drive").into(),
        "google" => tr("Google 云端硬盘", "Google Drive").into(),
        "nutstore" => tr("坚果云", "Nutstore").into(),
        "baidu" => tr("百度网盘", "Baidu Netdisk").into(),
        "onedrive" => "OneDrive".into(),
        "dropbox" => "Dropbox".into(),
        "box" => "Box".into(),
        other => other.to_string(),
    }
}

pub fn drive_note(id: &str, on: bool) -> String {
    let n = drive_name(id);
    match (id == "icloud", on) {
        (true, false) => crate::localized_format!("这个文件夹在{}里，已经在你的苹果设备之间同步。只在苹果设备上用，可以不开 Oh My Notes 同步；要在 Windows 上用，再打开。", "This folder is in {}, so your Apple devices already keep it in sync. If you only use Apple devices, you can leave Oh My Notes sync off; turn it on to use it on Windows.", n),
        (false, false) => crate::localized_format!("这个文件夹已经由 {} 同步。只在装了 {} 的电脑上用，可以不开 Oh My Notes 同步；需要实时合并或版本历史时再打开。", "{} already keeps this folder in sync. If you only use it on computers with {}, you can leave Oh My Notes sync off; turn it on if you want live merging or version history.", n, n),
        (_, true) => crate::localized_format!("这个文件夹也由 {} 同步，云端会各存一份。同一篇在两台设备上同时改时，Oh My Notes 会合并，{} 可能另存一份冲突副本。", "{} also keeps this folder in sync, so there are two copies in the cloud. If the same note changes on two devices at once, Oh My Notes merges it, and {} may keep a conflict copy.", n, n),
    }
}

pub fn page(s: &CloudStatus, view: View, on: &OnAct, local: Option<Local>, inputs: Option<super::own::Inputs>) -> Div {
    let g = geo();
    let column = div().w_full().flex().flex_col().gap(px(g.section_gap)).children(view.sub.is_none().then(|| sync_switch(s, on)));
    if s.sync_off { return column }
    let body = column.children(view.sub.is_none().then(beta_note));
    if let Some(srv) = &s.server {
        return match &s.account {
            AccountState::SignedIn { .. } => match view.sub {
                None => body.children(match &s.setup { Some(Setup::Keep { link, .. }) => Some(super::own::keep_notice(link, on)), _ => None }).children(alerts(s, on)).child(super::own::server_card(s, srv, on)).child(folders(s, view, on, local)).child(links_of(s, on)).child(super::own::footer(on)),
                Some(Sub::Devices) => body.child(devices_of(&s.devices, on)),
                Some(Sub::Space) => body.child(storage(s)).children(super::space::space(s.space.as_ref().unwrap_or(&Default::default()), s, on)),
                Some(Sub::Export) => body.child(data(s.export.as_ref(), on)),
                Some(Sub::Conflicts) => body.child(conflicts(s, on)),
                Some(Sub::Encryption) => body.children(super::e2ee::alerts(&s.e2ee, on)).children(super::e2ee::page(&s.e2ee, on)),
            },
            _ => body.child(super::own::disconnected(srv, s, on, inputs)).children(local.map(|l| folders(s, view, on, Some(l)))),
        };
    }
    let show_folders = matches!(s.setup, None | Some(Setup::Choose));
    body.child(super::own::setup(s, on, inputs)).children(local.filter(|_| show_folders).map(|l| folders(s, view, on, Some(l))))
}

fn beta_note() -> Div {
    let g = geo();
    div().w_full().mt(px(4. - g.section_gap)).px(px(4.)).text_size(px(g.text_xs)).line_height(px(g.text_xs * 1.5)).text_color(color::muted_foreground())
        .child(crate::ui::ui_para(SharedString::from(tr("同步目前是 Beta 版，还在快速迭代，可能偶尔不稳定。重要内容建议另外备份；遇到问题可以在 GitHub 反馈，我们会尽快修。", "Sync is in beta and still changing quickly, so it may be unstable at times. Keep a separate backup of anything important, and report problems on GitHub — we fix them fast."))))
}

pub fn sync_switch(s: &CloudStatus, on: &OnAct) -> Div {
    let off = s.sync_off;
    let text = if off {
        tr("笔记只在这台电脑上，是普通文件。", "Your notes stay on this computer as ordinary files.")
    } else {
        tr("文件夹在你的所有设备上保持一致。", "Your folders stay the same on all your devices.")
    };
    let signed_in = matches!(s.account, AccountState::SignedIn { .. } | AccountState::Expired { .. });
    let act = if off { Act::SyncSwitch(true) } else if signed_in { Act::Ask(super::space::Ask::SyncOff) } else { Act::SyncSwitch(false) };
    group("sync-switch", None, vec![crate::settings::row(tr("Cloudflare Workers 同步", "Cloudflare Workers Sync"), Some(text.into()), crate::settings::switch("sync-switch-on", !off).on_click(send(on, act))).into_any_element()])
}

pub fn alerts(s: &CloudStatus, on: &OnAct) -> Vec<AnyElement> {
    let quota = s.usage.map(|u| u.quota);
    let mut out: Vec<AnyElement> = super::e2ee::alerts(&s.e2ee, on);
    out.extend(s.folders.iter().filter_map(|f| {
        let (text, fixes) = attention(f, quota)?;
        let id = format!("sync-alert-{}", f.key);
        let mut n = Notice::new(text).title(f.name.clone());
        for b in fix_buttons(&id, fixes, on) { n = n.action(b) }
        Some(n.into_any_element())
    }));
    if s.folders.iter().any(|f| matches!(f.state, SyncState::Offline)) {
        let host = s.server.as_ref().map(|srv| super::own::host(&srv.base)).unwrap_or_default();
        let text = own_unreachable_text(&host, "");
        out.push(Notice::new(text).title(tr("暂时连不上云端", "Can’t reach the cloud right now")).into_any_element());
    }
    let full_named = s.folders.iter().any(|f| matches!(f.state, SyncState::Attention(Reason::QuotaFull)));
    if let Some(u) = s.usage && u.quota > 0 && !full_named {
        let share = (u.current + u.history) as f64 / u.quota as f64;
        let manage = || Button::outline("sync-alert-space").sized(ButtonSize::Sm).label(tr("管理空间", "Manage Storage")).on_click(send(on, Act::Go(Some(Sub::Space))));
        if share >= 1. {
            out.push(Notice::new(tr("新的改动只留在这台设备上，腾出空间后自动补传。", "New changes stay on this device and upload once there’s room.")).title(tr("云端空间已满", "Cloud storage is full")).action(manage()).into_any_element());
        } else if share >= 0.8 {
            out.push(Notice::new(tr("清除旧的历史版本或清空回收站能腾出空间。", "Clearing old version history or emptying the Trash makes room.")).title(tr("云端空间快满了", "Cloud storage is almost full")).action(manage()).into_any_element());
        }
    }
    out
}

fn storage(s: &CloudStatus) -> Card {
    let g = geo();
    let mut card = Card::new("sync-storage").w_full();
    if let Some(u) = &s.usage {
        card = card.child(div().w_full().px(px(g.item_px)).py(px(g.item_py)).child(super::space::usage(u, s.space.as_ref().and_then(|v| v.space.as_ref()), true, None)));
    }
    card
}

fn links_of(s: &CloudStatus, on: &OnAct) -> Div {
    let export = match &s.export {
        Some(x) if x.status == "running" => tr("正在打包…", "Packing…").to_string(),
        Some(x) if x.status == "ready" && x.expires.is_some_and(|e| e > crate::time::now() * 1000) => tr("可以下载", "Ready to download").to_string(),
        _ => String::new(),
    };
    let devices = if s.devices.is_empty() { String::new() } else { crate::localized_count!(s.devices.len(), "{} 台", "{}", "{}", s.devices.len()) };
    let mut rows: Vec<(Sub, String, Option<AnyElement>)> = vec![(Sub::Devices, devices, None), (Sub::Export, export, None)];
    if s.e2ee.on { let (lock, note) = super::e2ee::note(&s.e2ee); rows.insert(rows.len() - 1, (Sub::Encryption, note, lock)) }
    let g = geo();
    let n = rows.len();
    group("sync-links", None, rows.into_iter().enumerate().map(|(i, (sub, note, lead))| {
        crate::settings::card_edges(div(), i == 0, i + 1 == n).id(SharedString::from(format!("sync-go-{sub:?}"))).w_full().px(px(g.item_px)).py(px(g.item_py)).flex().items_center().gap(px(12.)).cursor_control()
            .hover(|d| d.bg(color::accent())).active(|d| d.bg(color::accent()))
            .child(div().flex_1().min_w_0().truncate().text_size(px(crate::settings::settings_primary_px())).line_height(px(crate::settings::settings_primary_lh())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(sub.title()))
            .children(lead)
            .child(div().flex_none().text_size(px(crate::settings::settings_secondary_px())).line_height(px(crate::settings::settings_secondary_lh())).text_color(color::muted_foreground()).child(note))
            .child(icon("chevron-right", 16., color::muted_foreground()))
            .relative().children(crate::devtools::anchor_probe(format!("sync-go-{sub:?}")))
            .on_click(send(on, Act::Go(Some(sub))))
            .into_any_element()
    }).collect())
}

pub fn own_unreachable_text(host: &str, said: &str) -> String {
    let mut text = crate::localized_format!("连不上你自己的服务器（{}）。请检查网络；如果用了代理，请在 设置 › 网络与隐私 ›「网络代理」填代理软件的地址（如 127.0.0.1:7890），或打开代理软件的 TUN 模式，再试一次。", "Couldn’t reach your own server ({}). Check your connection; if you use a proxy, enter your proxy app’s address under Settings › Network & Privacy › Proxy (such as 127.0.0.1:7890), or turn on its TUN mode, then try again.", host);
    if host.ends_with(".workers.dev") {
        text.push_str(tr("workers.dev 的地址在部分地区（比如中国大陆）连接不稳定，可以给服务器绑一个自己的域名：在 Cloudflare 上这个 Worker 的「域和路由」里添加自定义域，再把连接链接里的 workers.dev 地址换成这个域名，用它连接。", " workers.dev addresses are unreliable in some regions (such as mainland China); a domain of your own helps: add a custom domain under the Worker’s Domains & Routes on Cloudflare, then connect with the link, its workers.dev address replaced by that domain."));
    }
    if said.trim().is_empty() { text } else { format!("{text}\n{}", said.trim()) }
}

pub fn folder_row(f: &FolderSync, signed_in: bool, on: &OnAct, place: Option<String>, drive: Option<&str>, paired: bool, locked: bool) -> Div {
    let g = geo();
    let synced = f.library.is_some();
    let id = SharedString::from(format!("sync-folder-{}", f.key));
    let dot = |c: Hsla| crate::design::StatusDot::new().color(c).into_any_element();
    let syncing = matches!(&f.state, SyncState::Syncing { phase, .. } if *phase != Phase::Checking);
    let pending = |l: String| if synced && f.conflicts > 0 { format!("{l} · {}", crate::localized_count!(f.conflicts, "{} 处改动待确认", "{} edit to review", "{} edits to review", f.conflicts)) } else { l };
    let (lead, line): (Option<AnyElement>, Option<String>) = match &f.state {
        SyncState::Attention(Reason::LocalOnly) => (Some(dot(color::warning())), Some(tr("只在这台设备上", "Only on this device").into())),
        SyncState::Attention(Reason::Missing { files }) => (Some(dot(color::warning())), Some(super::missing_line(files.len()))),
        SyncState::Attention(_) => (Some(dot(color::destructive())), Some(tr("出错，需要处理", "Needs attention").into())),
        _ if syncing => (Some(Spinner::new(12.).id(SharedString::from(format!("{id}-spin"))).into_any_element()), Some(format!("{} · {}", tr("同步中", "Syncing"), state_line(f)))),
        SyncState::Paused { .. } => (Some(dot(color::muted_foreground())), Some(pending(state_line(f)))),
        SyncState::Offline => (Some(icon("cloud-slash", 12., color::muted_foreground()).into_any_element()), Some(pending(state_line(f)))),
        _ if synced && f.conflicts > 0 => (Some(dot(color::warning())), Some(format!("{} · {}", tr("有冲突", "Conflicts"), crate::localized_count!(f.conflicts, "{} 处改动待确认", "{} edit to review", "{} edits to review", f.conflicts)))),
        _ if synced => (Some(dot(color::success())), Some(tr("已同步", "Synced").into())),
        _ if paired => (None, Some(tr("云端有，未同步", "In the cloud, not syncing here").into())),
        _ => (None, None),
    };
    let progress = progress(&f.state);
    let paused = matches!(f.state, SyncState::Paused { .. });
    let mut items: Vec<(String, Act)> = vec![];
    if f.conflicts > 0 { items.push((tr("查看冲突", "Review Conflicts").into(), Act::Conflicts(f.key.clone()))) }
    let review = (f.conflicts > 0).then(|| Act::Conflicts(f.key.clone()));
    if synced {
        if progress.is_some() { items.push((if paused { tr("继续同步", "Resume Sync") } else { tr("暂停同步", "Pause Sync") }.into(), Act::Pause(f.key.clone(), !paused))) }
        if place.is_some() { items.push((tr("检查未使用资源", "Check for Unused Assets").into(), Act::CheckUnused(f.key.clone()))) }
        if place.is_some() { items.push((tr("镜像到 Git 仓库…", "Mirror to Git…").into(), Act::Mirror(f.key.clone()))) }
        if signed_in && place.is_some() { items.push((tr("和云端那个分开…", "Separate from the Cloud One…").into(), Act::Ask(super::space::Ask::Separate { key: f.key.clone(), name: f.name.clone() }))) }
        items.push((tr("复制同步日志", "Copy Sync Log").into(), Act::CopyLog(f.key.clone())));
    }
    let button = if synced {
        Button::ghost(SharedString::from(format!("{id}-off"))).sized(ButtonSize::Sm).label(tr("取消同步", "Stop Syncing"))
            .on_click(send(on, Act::Ask(super::space::Ask::Unsync { key: f.key.clone(), name: f.name.clone() }))).into_any_element()
    } else {
        Button::outline(SharedString::from(format!("{id}-on"))).sized(ButtonSize::Sm).label(tr("同步", "Sync")).on_click(send(on, Act::Toggle(f.key.clone(), true))).into_any_element()
    };
    let tip: Option<String> = match (&place, drive) {
        (Some(p), Some(d)) => Some(format!("{p}\n{}", drive_note(d, synced))),
        (Some(p), None) => Some(p.clone()),
        (None, Some(d)) => Some(drive_note(d, synced)),
        (None, None) => None,
    };
    let name = div().id(SharedString::from(format!("{id}-name"))).min_w_0().flex().items_center().gap(px(6.))
        .child(div().min_w_0().truncate().text_size(px(crate::settings::settings_primary_px())).line_height(px(crate::settings::settings_primary_lh())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(crate::ui::ui_text(f.name.clone())))
        .children(drive.map(|_| icon("info", 12., color::muted_foreground())))
        .children(locked.then(|| icon("lock", 12., color::muted_foreground())));
    let tip = match (tip, locked) { (Some(t), true) => Some(format!("{t}\n{}", tr("端到端加密", "End-to-end encrypted"))), (None, true) => Some(tr("端到端加密", "End-to-end encrypted").to_string()), (t, false) => t };
    let name = match &tip { Some(t) => name.tip(t, None).into_any_element(), None => name.into_any_element() };
    div().w_full().flex().flex_col()
        .child(div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().items_center().gap(px(10.))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                .child(div().flex().min_w_0().child(name))
                .children(line.map(|line| div().id(SharedString::from(format!("{id}-line"))).flex().items_center().gap(px(6.)).text_size(px(crate::settings::settings_secondary_px())).line_height(px(crate::settings::settings_secondary_lh())).text_color(color::muted_foreground())
                    .children(lead.map(|l| div().h(px(crate::settings::settings_secondary_lh())).flex().items_center().child(l)))
                    .child(div().min_w_0().truncate().child(crate::ui::ui_text(line)))
                    .when_some(review.filter(|_| synced && matches!(f.state, SyncState::Synced { .. } | SyncState::Offline | SyncState::Paused { .. })), |d, act| d.cursor_control().hover(|s| s.text_color(color::foreground()))
                        .child(icon("chevron-right", 12., color::muted_foreground())).on_click(send(on, act))
                        .children(crate::devtools::anchor_probe(format!("sync-conflicts-{}", f.name)))))))
            .when(!items.is_empty(), |d| d.child(super::space::more(format!("{id}-more"), items, false, on)))
            .child(div().relative().flex_none().child(button).children(crate::devtools::anchor_probe(format!("sync-button-{}", f.name)))))
        .when_some(progress, |d, p| d.child(div().w_full().px(px(g.item_px)).pb(px(g.item_py))
            .child(Progress::new(p).id(SharedString::from(format!("{id}-progress"))).w_full())))
}

pub fn folders(s: &CloudStatus, view: View, on: &OnAct, local: Option<Local>) -> Div {
    let g = geo();
    let signed_in = matches!(s.account, AccountState::SignedIn { .. });
    let (mut places, add, drives, mut under) = local.map_or((Default::default(), None, Default::default(), Default::default()), |l| (l.rows, Some(l.add), l.drives, l.under));
    let mut rows: Vec<AnyElement> = if s.folders.is_empty() {
        vec![div().px(px(g.item_px)).py(px(g.item_py)).text_size(px(g.text)).text_color(color::muted_foreground()).child(tr("这台电脑上还没有文件夹。", "There are no folders on this computer yet.")).into_any_element()]
    } else { s.folders.iter().map(|f| folder_row(f, signed_in, on, places.remove(&f.key), drives.get(&f.key).map(String::as_str), s.paired.contains_key(&f.key), f.library.as_ref().is_some_and(|l| s.e2ee.encrypted.contains(l))).children(under.remove(&f.key)).into_any_element()).collect() };
    rows.extend(add);
    let fold = |which: Fold, open: bool, label: String, last: bool| crate::settings::card_edges(div(), false, last && !open).id(SharedString::from(format!("sync-fold-{which:?}"))).w_full().px(px(g.item_px)).py(px(g.item_py)).flex().items_center().gap(px(8.)).cursor_control()
        .hover(|d| d.bg(color::accent()))
        .child(icon(if open { "chevron-down" } else { "chevron-right" }, 16., color::muted_foreground()))
        .child(div().flex_1().min_w_0().truncate().text_size(px(g.text)).line_height(px(g.text * 1.5)).text_color(color::muted_foreground()).child(label))
        .relative().children(crate::devtools::anchor_probe(format!("sync-fold-{which:?}")))
        .on_click(send(on, Act::Fold(which)))
        .into_any_element();
    if signed_in && !s.elsewhere.is_empty() {
        let n = s.elsewhere.len();
        rows.push(fold(Fold::Elsewhere, view.elsewhere, crate::localized_count!(n, "云端还有 {} 个文件夹", "{} more folder in the cloud", "{} more folders in the cloud", n), s.deleted.is_empty()));
        if view.elsewhere { rows.extend(s.elsewhere.iter().map(|l| elsewhere_row(l, on).pl(px(24.)).into_any_element())) }
    }
    if signed_in && !s.deleted.is_empty() {
        rows.push(fold(Fold::Deleted, view.deleted, crate::localized_format!("最近删除（{}）", "Recently removed ({})", s.deleted.len()), true));
        if view.deleted { rows.extend(s.deleted.iter().map(|d| deleted_row(d, on).pl(px(24.)).into_any_element())) }
    }
    group("sync-folders", Some(tr("文件夹", "Folders")), rows)
}

pub fn elsewhere_row(l: &Library, on: &OnAct) -> Div {
    let files = crate::localized_count!(l.files as usize, "{} 个文件", "{} file", "{} files", count(l.files));
    let desc = format!("{} · {files} · {}", size(l.bytes), crate::localized_format!("更新于 {}", "Changed {}", ago(l.updated)));
    let locked = crate::cloud::locked(l);
    let desc = if locked { tr("端到端加密 · 这台设备加入后才能打开", "End-to-end encrypted · opens once this device has joined").to_string() } else { desc };
    div().w_full().child(Item::new(if locked { tr("加密的文件夹", "Encrypted folder").to_string() } else { l.name.clone() }).description(Some(desc))
        .child(Button::outline(SharedString::from(format!("sync-download-{}", l.id))).sized(ButtonSize::Sm).icon("cloud-download").disabled(locked).label(tr("同步到这台电脑", "Sync to this computer"))
            .on_click(send(on, Act::SyncHere(l.id.clone(), l.name.clone()))))
        .child(super::space::more(format!("sync-elsewhere-more-{}", l.id), {
            let elsewhere = (!locked).then(|| (tr("同步到其他位置…", "Sync to Another Location…").to_string(), Act::Download(l.id.clone(), l.name.clone())));
            elsewhere.into_iter().chain([(tr("从云端删除…", "Remove from Cloud…").into(), Act::Ask(super::space::Ask::Remove { lib: l.id.clone(), name: if locked { tr("加密的文件夹", "Encrypted folder").to_string() } else { l.name.clone() } }))]).collect()
        }, true, on)))
}

pub fn devices_of(list: &[Session], on: &OnAct) -> Div {
    let rows: Vec<AnyElement> = list.iter().map(|d| {
        let kind = match d.kind.as_str() { "app" => tr("Oh My Notes 应用", "Oh My Notes app"), "cli" => tr("命令行", "Command line"), "web" => tr("网页", "Web"), k => k };
        let name = if d.device_name.is_empty() { kind.to_string() } else { d.device_name.clone() };
        let used = if d.current { tr("这台电脑", "This computer").to_string() } else { crate::localized_format!("上次使用 {}", "Last used {}", ago(d.last_seen)) };
        let desc = [kind.to_string(), d.app_version.clone(), used].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let act = if d.current { Act::SignOut } else { Act::SignOutDevice(d.id.clone()) };
        div().w_full().child(Item::new(name).description(Some(desc))
            .child(Button::outline(SharedString::from(format!("sync-device-{}", d.id))).sized(ButtonSize::Sm).label(if !d.current { tr("移除", "Remove") } else { tr("断开", "Disconnect") }).on_click(send(on, act))))
            .into_any_element()
    }).collect();
    group("sync-devices", None, rows)
}

pub fn deleted_row(d: &DeletedLibrary, on: &OnAct) -> Div {
    let l = &d.library;
    let left = d.purge_at.saturating_sub(crate::time::now_ms()).div_ceil(86_400_000).clamp(1, 30);
    let desc = format!("{} · {} · {}", size(l.bytes), crate::localized_format!("删除于 {}", "Removed {}", ago(d.deleted)),
        crate::localized_count!(left as usize, "{} 天后彻底删除", "deleted for good in {} day", "deleted for good in {} days", left));
    div().w_full().child(Item::new(l.name.clone()).description(Some(desc))
        .child(Button::outline(SharedString::from(format!("sync-restore-{}", l.id))).sized(ButtonSize::Sm).label(tr("找回", "Restore"))
            .on_click(send(on, Act::Restore(l.id.clone()))))
        .child(super::space::more(format!("sync-deleted-more-{}", l.id), vec![(tr("永久删除…", "Delete Permanently…").into(), Act::Ask(super::space::Ask::Purge { lib: l.id.clone(), name: l.name.clone() }))], true, on)))
}

pub fn data(x: Option<&Export>, on: &OnAct) -> Div {
    let now = crate::time::now() * 1000;
    let start = |history: bool, label: &str| Button::outline(SharedString::from(format!("sync-export-{history}"))).sized(ButtonSize::Sm).label(label.to_string()).on_click(send(on, Act::StartExport(history))).into_any_element();
    let fresh = || vec![start(false, tr("导出", "Export")), start(true, tr("连同历史版本导出", "Export with history"))];
    let (desc, lead, controls): (String, Option<AnyElement>, Vec<AnyElement>) = match x {
        Some(x) if x.status == "running" => (tr("正在打包，完成后在这里下载。可以先做别的。", "Packing it up; download it here when it’s done. Feel free to carry on meanwhile.").into(),
            Some(Spinner::new(14.).id("sync-export-spin").into_any_element()), vec![]),
        Some(x) if x.status == "ready" && x.expires.is_some_and(|e| e > now) => (
            format!("{} · {} · {}", size(x.bytes), crate::localized_count!(x.files as usize, "{} 个文件", "{} file", "{} files", count(x.files)),
                crate::localized_format!("{}前可以下载", "download by {}", crate::ui::format_time(x.expires.unwrap_or(0) / 1000))),
            None,
            vec![Button::primary("sync-export-download").sized(ButtonSize::Sm).icon("cloud-download").label(tr("下载", "Download")).on_click(send(on, Act::DownloadExport(x.id.clone()))).into_any_element(),
                start(x.history, tr("重新导出", "Export again"))]),
        Some(x) if x.status == "failed" => (tr("上次导出没有完成，请再试一次。", "The last export didn’t finish; try again.").into(), None, fresh()),
        _ => (tr("把云端所有文件夹打包成一个 zip，里面是原样的文件。", "Pack every folder in the cloud into one zip of plain files.").into(), None, fresh()),
    };
    let g = geo();
    group("sync-data", None, vec![
        div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(10.))
            .child(div().flex().items_start().gap(px(6.)).text_size(px(g.text)).line_height(px(g.text * 1.5)).text_color(color::muted_foreground())
                .children(lead.map(|l| div().h(px(g.text * 1.5)).flex().items_center().child(l)))
                .child(div().flex_1().min_w_0().child(crate::ui::ui_para(desc))))
            .when(!controls.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(8.)).children(controls)))
            .into_any_element(),
    ])
}

impl Workspace {
    pub(crate) fn sync_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let on = self.cloud_on(cx);
        super::space::set_open_menu(self.pref_menu.as_ref().map(|m| m.id().clone()));
        let local = Some(self.local_folders(cx));
        if cx.global::<Cloud>().fake && let Some(l) = &local {
            let mut s = Cloud::status(cx).clone();
            let tops = self.store.top_folders();
            for (f, t) in s.folders.iter_mut().zip(&tops) { (f.key, f.name) = (t.0.clone(), t.1.clone()); }
            if l.rows.len() > s.folders.len() { s.folders.extend(tops[s.folders.len()..].iter().map(|t| FolderSync { key: t.0.clone(), name: t.1.clone(), library: None, state: SyncState::Off, conflicts: 0 })); }
            return page(&s, Cloud::view(cx), &on, local, None).into_any_element();
        }
        let view = Cloud::view(cx);
        if view.sub.is_none() {
            let storage_section = super::storage::render_storage_page(cx);
            let local_backup_section = self.local_backup_section(cx);
            let wants = {
                let own = Cloud::status(cx);
                !own.sync_off && (own.server.is_none() || super::own::choosing(own) || !matches!(own.account, AccountState::SignedIn { .. }))
            };
            let inputs = wants.then(|| super::own::inputs(cx));
            let cf_section = page(Cloud::status(cx), view, &on, local, inputs);
            return div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(geo().section_gap))
                .child(storage_section)
                .child(local_backup_section)
                .child(cf_section)
                .into_any_element();
        }
        let own = Cloud::status(cx);
        let wants = !own.sync_off && (own.server.is_none() || super::own::choosing(own) || !matches!(own.account, AccountState::SignedIn { .. }));
        let inputs = wants.then(|| super::own::inputs(cx));
        page(Cloud::status(cx), view, &on, local, inputs).into_any_element()
    }

    pub(crate) fn proxy_typed(&mut self, text: String, cx: &mut Context<Self>) {
        if text.is_empty() || fdl_core::remote::proxy::valid(&text) {
            fdl_core::remote::proxy::set_override(Some(text.clone()));
            self.set_pref(|p| p.sync_proxy = text, cx);
        }
        cx.notify();
    }

    pub(crate) fn proxy_group(&self, cx: &mut Context<Self>) -> Div {
        let f = self.sync_proxy_field.read(cx);
        let text = f.text.trim().to_string();
        let ok = text.is_empty() || fdl_core::remote::proxy::valid(&text);
        let field = crate::design::Field::new("sync-proxy").sized(crate::design::FieldSize::Sm).invalid(!ok).w(px(200.))
            .child(div().flex_1().min_w_0().child(self.sync_proxy_field.clone()));
        group("privacy-proxy", None, vec![crate::settings::row(tr("网络代理", "Proxy"), Some(tr("留空则跟随系统代理。连不上时填代理地址，如 127.0.0.1:7890。", "Empty follows the system proxy. Can’t connect? Enter your proxy’s address, like 127.0.0.1:7890.").into()), field).into_any_element()])
    }
}

pub fn conflicts(s: &CloudStatus, on: &OnAct) -> Div {
    let g = geo();
    let mut out = div().w_full().flex().flex_col().gap(px(g.section_gap));
    out = out.child(div().text_size(px(g.text)).line_height(px(g.text * 1.5)).text_color(color::muted_foreground())
        .child(crate::ui::ui_para(tr("两台设备改了同一段时，Oh My Notes 先留这台设备的，另一台的版本记在这里，等你决定。打开文档能在冲突的地方看到两边，再选。", "When two devices change the same part, Oh My Notes keeps this device’s and keeps the other one’s here for you to decide. Open the document to see both side by side where they differ, then choose.").to_string())));
    let mut any = false;
    for f in &s.folders {
        let Some(list) = s.pending.get(&f.key).filter(|l| !l.is_empty()) else { continue };
        any = true;
        let rows: Vec<AnyElement> = list.iter().enumerate().map(|(i, p)| conflict_row(f, p, i, on).into_any_element()).collect();
        out = out.child(div().w_full().flex().flex_col().gap(px(g.label_gap))
            .child(div().px(px(4.)).text_size(px(crate::settings::settings_section_px())).line_height(px(crate::settings::settings_section_lh())).font_weight(FontWeight::SEMIBOLD).text_color(crate::theme::Theme::sidebar_section()).child(crate::ui::ui_text(f.name.clone())))
            .child(group(SharedString::from(format!("sync-conflicts-{}", f.key)), None, rows)));
    }
    if !any { out = out.child(group("sync-conflicts-none", None, vec![div().w_full().child(Item::new(tr("没有待确认的改动", "Nothing to review").to_string())).into_any_element()])) }
    out
}

fn conflict_row(f: &FolderSync, p: &fdl_core::remote::cloud::conflict::Pending, i: usize, on: &OnAct) -> Div {
    use crate::cloud::Keep;
    let g = geo();
    let id = format!("sync-conflict-{}-{i}", f.key);
    let title = super::space::display_name(&p.path);
    let title = title.rsplit_once('.').filter(|(n, _)| !n.is_empty()).map_or(title.clone(), |(n, _)| n.to_string());
    let dir = p.path.rsplit_once('/').map(|(d, _)| d.replace('/', " / "));
    let device = super::conflict::outside_name(&p.device);
    let who = if p.outside { crate::localized_format!("{} 改的", "Changed by {}", device) } else { crate::localized_format!("在 {} 上改的", "Changed on {}", device) };
    let places = (p.places > 1).then(|| crate::localized_count!(p.places, "{} 处", "{} place", "{} places", p.places));
    let desc = [dir, Some(who), places, Some(ago(p.time))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let b = |n: &str, label: String, act: Act, outline: bool| {
        let bid = SharedString::from(format!("{id}-{n}"));
        div().relative().child((if outline { Button::outline(bid) } else { Button::ghost(bid) }).sized(ButtonSize::Sm).label(label).on_click(send(on, act)))
            .children(crate::devtools::anchor_probe(format!("conflict-{n}-{title}"))).into_any_element()
    };
    let settle = |k: Keep| Act::Settle(p.record.clone(), k);
    let buttons: Vec<AnyElement> = if p.gone { vec![
        b("theirs", crate::localized_format!("用 {} 的恢复", "Restore {}’s", device), settle(Keep::Theirs), true),
        b("mine", tr("不用了", "Let it go").into(), settle(Keep::Mine), false),
    ] } else if p.reverse { vec![
        b("open", tr("打开", "Open").into(), Act::OpenConflict(f.key.clone(), p.path.clone()), true),
        b("mine", tr("知道了", "Got it").into(), settle(Keep::Mine), false),
        b("theirs", tr("恢复我的", "Restore mine").into(), settle(Keep::Theirs), false),
        b("both", tr("都保留", "Keep both").into(), settle(Keep::Both), false),
    ] } else { vec![
        b("open", tr("打开", "Open").into(), Act::OpenConflict(f.key.clone(), p.path.clone()), true),
        b("mine", if p.outside { tr("保留我的", "Keep mine") } else { tr("保留这台设备的", "Keep this device’s") }.into(), settle(Keep::Mine), false),
        b("theirs", crate::localized_format!("用 {} 的", "Use {}’s", device), settle(Keep::Theirs), false),
        b("both", tr("都保留", "Keep both").into(), settle(Keep::Both), false),
    ] };
    div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(8.))
        .child(div().flex().flex_col().gap(px(2.)).min_w_0()
            .child(div().min_w_0().truncate().text_size(px(g.text)).line_height(px(g.text * 1.375)).text_color(color::foreground()).child(crate::ui::ui_text(title)))
            .child(div().min_w_0().truncate().text_size(px(g.text_xs)).line_height(px(g.text_xs * 1.5)).text_color(color::muted_foreground()).child(crate::ui::ui_text(desc)))
            .when(p.gone, |d| d.child(div().flex().items_center().gap(px(6.)).text_size(px(g.text_xs)).line_height(px(g.text_xs * 1.5)).text_color(color::muted_foreground())
                .child(crate::design::StatusDot::new().color(color::warning()))
                .child(crate::ui::ui_text(tr("这个文件已经删除或移走了", "This file was deleted or moved away").to_string())))))
        .child(div().flex().flex_wrap().items_center().gap(px(6.)).children(buttons))
}
