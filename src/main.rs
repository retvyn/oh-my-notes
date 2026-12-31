#![recursion_limit = "512"]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

pub(crate) const APP_ID: &str = "com.ohmynotes.app";

mod ai_rewrite;
mod app;
mod app_backup;
mod agent_connect;
#[cfg(any(unix, feature = "devtools"))]
mod big_alloc;
mod board;
#[cfg(any(unix, feature = "devtools"))]
#[global_allocator]
static ALLOC: big_alloc::Alloc = big_alloc::Alloc;
mod shared_store;
mod quick_note;
mod assets;
mod guides;
mod clipboard;
mod hotpatch;
mod cloud;
#[cfg(feature = "devtools")]
mod devtools;
#[cfg(not(feature = "devtools"))]
mod devtools {
    pub fn scripted() -> bool { crate::selftest::active() }
    pub fn mark(_: &str) {}
    pub fn start(_: &mut gpui::Window, _: &mut gpui::App) {}
    pub fn opened(_: &mut gpui::Window, _: &mut gpui::App) {}
    pub fn parked(options: gpui::WindowOptions, _: &gpui::App) -> gpui::WindowOptions { options }
    pub fn take_pick() -> Option<Vec<std::path::PathBuf>> { None }
    pub fn file_drag() -> bool { false }
    pub fn rows_begin(_: &gpui::Window) {}
    pub fn row_probe(_: impl Into<gpui::SharedString>) -> Option<gpui::AnyElement> { None }
    pub fn anchor_probe(_: impl Into<gpui::SharedString>) -> Option<gpui::AnyElement> { None }
    pub fn frame_begin() {}
    pub fn frame_probe() -> Option<gpui::AnyElement> { None }
    pub fn span(_: &'static str) -> Option<()> { None }
    pub fn parks() -> bool { false }
    pub fn hide_cursor(cx: &mut gpui::App) { cx.hide_cursor_until_mouse_moves(); }
    pub fn before_windows() {}
}
mod design;
mod disk_watch;
mod disk_poll;
mod docinfo;
mod copy_path;
mod docmenu;
mod editor;
mod emoji_style;
mod export_formats;
mod highlight;
mod history;
mod history_folder;
mod mirror_settings;
mod folder_page;
mod folder_table;
mod masonry;
mod html;
mod input;
mod logging;
mod crash;
mod crypto_ui;
mod lock_ui;
mod modes;
mod spelling;
mod typewriter;
mod zoom;
mod import_sources;
mod nav_history;
#[cfg(target_os = "macos")]
mod native_header;
#[cfg(target_os = "windows")]
#[path = "native_header_windows.rs"]
mod native_header;
mod mermaid;
mod on_top;
mod focus;
mod regions;
mod reminders;
mod tree_keys;
mod page_keys;
mod printing;
mod reduce_motion;
mod search;
mod comments_page;
mod assets_page;
mod siyuan;
mod selftest;
mod sidebar;
mod sidebar_slide;
mod local_backup;
mod local_files;
mod loading;
mod local_folders;
mod folder_zip;
mod external_link;
#[cfg(any(windows, test))]
mod single_instance;
mod tray;
#[cfg(windows)]
mod toast;
mod autostart;
mod sidebar_drag;
mod sidebar_drop;
mod folder_card;
mod folders;
mod file_history;
mod pin_drag;
mod profile;
mod profile_ui;
mod settings;
mod table;
mod tabs;
mod restore;
mod templates;
mod l10n;
mod themes;
mod fonts;
mod font_classes;
mod font_downloads;
mod gallery;
mod shortcuts;
mod feishu_theme;
mod editor_theme;
mod editor_ui;
mod theme;
mod transfer;
mod trash;
mod tree;
mod entries;
mod tree_writes;
mod ui;
mod update;
mod web_clipper;
#[cfg(test)]
mod property_tests;

use fdl_core::{docxml, lang, markdown, model, palette, paste, store, time, whiteboard};

use gpui::*;

#[cfg(target_os = "macos")]
fn set_app_icon() {
    use objc::{class, msg_send, sel, sel_impl};
    use objc::runtime::Object;
    let Some(png) = crate::assets::get("branding/app-icon-352.png") else { return };
    unsafe {
        let bundle: *mut Object = msg_send![class!(NSBundle), mainBundle];
        let key: *mut Object = msg_send![class!(NSString), stringWithUTF8String: c"CFBundleIconFile".as_ptr()];
        let own: *mut Object = msg_send![bundle, objectForInfoDictionaryKey: key];
        if !own.is_null() { return }
        let data: *mut Object = msg_send![class!(NSData), dataWithBytes:png.as_ptr() length:png.len()];
        let image: *mut Object = msg_send![class!(NSImage), alloc];
        let image: *mut Object = msg_send![image, initWithData:data];
        if !image.is_null() {
            let _: () = msg_send![image, setSize: core_graphics::geometry::CGSize::new(256., 256.)];
            let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, setApplicationIconImage:image];
            let _: () = msg_send![image, release];
        }
    }
}

pub(crate) fn main_window_options(scripted: bool, at: Option<Bounds<Pixels>>, cx: &mut App) -> WindowOptions {
    let (display_id, mut bounds) = match at { Some(at) => (None, at), None => quick_note::main_window_bounds(cx) };
    let maximized = at.is_none() && quick_note::main_window_maximized(cx);
    bounds.origin = bounds.origin.map(|v| v.round());
    WindowOptions {
        window_bounds: Some(if maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }),
        display_id,
        window_background: crate::theme::window_background(),
        app_id: Some(crate::APP_ID.into()),
        window_decorations: None,
        titlebar: Some(TitlebarOptions {
            title: Some("Oh My Notes".into()),
            appears_transparent: true,
            traffic_light_position: Some(crate::focus::lights_at()),
        }),
        window_min_size: Some(size(px(app::DOC_MIN_W), px(480.))),
        app_owns_titlebar_drag: true,
        low_power_frame_interval: None,
        focus: !scripted,
        ..Default::default()
    }
}

pub(crate) fn open_main_window(scripted: bool, at: Option<Bounds<Pixels>>, cx: &mut App) {
    open_main_window_with(scripted, at, None, cx);
}

fn open_main_window_with(scripted: bool, at: Option<Bounds<Pixels>>, initial_confirm: Option<app::Confirm>, cx: &mut App) {
    let options = devtools::parked(main_window_options(scripted, at, cx), cx);
    let open = cx.open_window(options, move |window, cx| {
        devtools::start(window, cx);
        selftest::start(window, cx);
        cx.new(|cx| {
            let mut w = app::Workspace::new(window, cx);
            if let Some(confirm) = initial_confirm {
                w.confirm = Some(confirm);
            }
            w
        })
    });
    cx.spawn(async move |_| {
        if let Err(err) = open.await {
            logging::write(&format!("open window skipped: {err}"));
        }
    }).detach();
}

fn start(scripted: bool, background: bool, opening: impl FnOnce() -> (fdl_core::top_folders::TopFolders, Option<(std::path::PathBuf, anyhow::Error)>), incoming: local_files::Incoming, cx: &mut App) {
    shortcuts::init(cx);
    let (tops, failed) = opening();
    cx.set_global(shared_store::SharedStore::with_top_folders(tops));
    cx.global::<shared_store::SharedStore>().each(|s| { let _ = s.migrated.take(); });
    settings::top_switched(cx);
    quick_note::install(cx, !scripted);
    app::set_menus(cx);
    update::init(cx);
    cloud::init(cx);
    local_backup::init(cx);
    crash::init(cx);
    devtools::before_windows();
    let initial_confirm = if let Some((at, err)) = failed {
        Some(local_folders::library_failed(at, &err))
    } else if let store::MigrationState::NeedsConsent(r) = store::Store::migration_state(&store::Store::active_dir()) && settings::migrate_ask_due() {
        Some(app::Confirm::Migrate(r))
    } else {
        None
    };
    let quiet = background && initial_confirm.is_none() && (cfg!(target_os = "macos") || tray::keeps_running());
    if quiet { logging::write("started at login: no window") }
    else { open_main_window_with(scripted, None, initial_confirm, cx) }
    incoming.deliver(cx);
    local_folders::follow_folder_list(cx);
}

pub(crate) fn init_app(cx: &mut App) {
    cx.set_cursor_hide_mode(CursorHideMode::Never);
    cx.set_reduce_motion(crate::reduce_motion::on());
    editor::math::load_fonts(cx);
    font_downloads::init(cx);
    board::fonts::load(cx);
    editor::image::init_pictures(cx);
    input::bind_keys(cx);
    editor::keymap::bind_keys(cx);
    app::bind_keys(cx);
    editor::image::bind_keys(cx);
    board::bind_keys(cx);
    board::bind_late_keys(cx);
    regions::bind_keys(cx);
    settings::load();
    settings::apply_appearance(&settings::prefs().appearance);
    settings::sync_dark(cx);
    themes::load(&settings::prefs().theme_id(), false, || cx.text_system().all_font_names());
    emoji_style::init(cx);
    settings::check_fonts(cx);
    cx.observe_global::<font_downloads::Changed>(settings::font_changed).detach();
}

fn cli_args() -> Option<Vec<String>> {
    let mut args = std::env::args_os();
    let named = args.next().and_then(|a| std::path::Path::new(&a).file_stem().map(|s| s.eq_ignore_ascii_case("omn"))).unwrap_or(false);
    let rest: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
    (named || rest.first().is_some_and(|a| a == "--cli")).then_some(rest)
}

fn main() {
    #[cfg(windows)]
    if let Some(rest) = std::env::args_os().nth(1).filter(|a| a == "--update-swap").map(|_| std::env::args_os().skip(2).collect::<Vec<_>>()) { std::process::exit(update::swap_main(&rest)) }
    if let Some(args) = cli_args() { oh_my_notes_cli::main(args) }
    if let Some(code) = selftest::command() { std::process::exit(code) }
    logging::init();
    hotpatch::start();
    if gallery::wanted() { return gallery::run(); }
    let scripted = devtools::scripted();
    let incoming = local_files::Incoming::from_args();
    #[cfg(windows)]
    if !scripted {
        let handoff = incoming.handoff();
        let nothing = if autostart::at_login() { single_instance::HERE } else { single_instance::SHOW };
        if single_instance::hand_over(&if handoff.is_empty() { vec![nothing.into()] } else { handoff }) { return }
        single_instance::listen();
    }
    #[cfg(target_os = "macos")]
    store::set_ubiquity_probe(import_sources::ubiquitous);
    let root = store::Store::legacy_dir();
    let fixed = fdl_core::app_dirs::home_env().is_some()
        && fdl_core::app_dirs::folders_env().is_none();
    logging::write(&format!("library {}", root.display()));
    let existed = (!fixed && fdl_core::top_folders::TopFolders::has_saved_list()) || guides::seeded(&root).unwrap_or(false);
    let seed = (fixed || !existed) && (!scripted || selftest::active() || (cfg!(feature = "devtools") && std::env::var_os("FDL_SEED").is_some()));
    let first = !existed && !scripted && !fixed;
    let chinese = seed && settings::prefs().lang() == settings::Lang::Zh;
    let opening = std::thread::spawn(move || {
        let mut failed = None;
        if seed && let Err(err) = guides::initialize(&root, chinese) {
            if !first { logging::fatal(&format!("无法初始化文档库 / Could not set up the library at {}", root.display()), &err) }
            logging::write(&format!("ERROR could not set up the library at {}: {err:#}", root.display()));
            failed = Some((root.clone(), err));
        }
        let mut tops = fdl_core::top_folders::TopFolders::load();
        if first && failed.is_none() { let _ = tops.add(&root); }
        (tops, failed)
    });
    let app = platform_application().with_assets(assets::Assets).with_quit_mode(gpui::QuitMode::Explicit);
    let urls = incoming.clone();
    app.on_open_urls(move |u| urls.push_urls(u));
    app.on_reopen(|cx| {
        cx.spawn(async |cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            cx.update(|cx| if cx.windows().is_empty() { open_main_window(false, None, cx) });
        }).detach();
    });
    let launch = move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        set_app_icon();
        init_app(cx);
        hotpatch::watch(cx);
        let quick_enabled = !scripted;
        let background = !scripted && autostart::at_login();
        tray::init(cx);
        start(scripted, background, move || opening.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), incoming, cx);
        cx.on_window_closed(move |cx, _| {
            if !cx.windows().is_empty() || quick_enabled && cfg!(target_os = "macos") { return }
            if quick_enabled && tray::keeps_running() { tray::left_running(cx) } else { cx.quit() }
        })
        .detach();
        if !scripted && !background {
            cx.activate(true);
        }
    };
    app.run(launch);
    devtools::mark("ran");
}

pub(crate) fn platform_application() -> Application {
    gpui_platform::application()
}
