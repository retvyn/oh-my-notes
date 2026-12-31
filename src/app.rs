use crate::design::Pointer;
use crate::docinfo::DocInfo;
use crate::docmenu::DocSub;
use crate::editor::view::{Editor, EditorEvent};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::display_title;
use crate::shared_store::SharedStore;
use crate::theme::{self, Theme};
use crate::ui::{TipExt, TipSide, TitleBarExt, ToastKind, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

const SAVE_DELAY: Duration = Duration::from_millis(500);
const SAVE_DELAY_WATCHED: Duration = Duration::from_millis(300);
const SAVE_MAX_DELAY: Duration = Duration::from_secs(2);

actions!(workspace, [NewDoc, OpenFile, OpenFolder, ImportDoc, ImportFolder, ImportFromApps, ClipWebPage, ToggleSidebar, RevealInSidebar, FocusSearch, FindInDoc, ReplaceInDoc, OpenSettings, OpenAbout, CheckForUpdates, CloseWindow, Quit,
    HideApp, HideOthers, ShowAll, Minimize, Zoom, ToggleFullScreen, ToggleDarkMode]);
actions!(confirm, [ConfirmOk, ConfirmCancel]);

thread_local! {
    static MENU_MARKDOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MENU_LANG: std::cell::Cell<Option<crate::settings::Lang>> = const { std::cell::Cell::new(None) };
    static MENU_UNDO: std::cell::RefCell<(Option<String>, Option<String>)> = const { std::cell::RefCell::new((None, None)) };
}

pub fn menus_follow(markdown: bool, undo: (Option<String>, Option<String>), cx: &mut App) {
    let lang = crate::settings::lang();
    let new_lang = MENU_LANG.replace(Some(lang)) != Some(lang);
    let new_undo = MENU_UNDO.with(|u| if *u.borrow() != undo { *u.borrow_mut() = undo; true } else { false });
    if (MENU_MARKDOWN.replace(markdown) != markdown) | new_undo | new_lang { set_menus(cx); }
}

pub fn set_menus(cx: &mut App) {
    let lang = crate::settings::lang();
    if MENU_LANG.replace(Some(lang)) != Some(lang) {
        MENU_UNDO.with(|u| *u.borrow_mut() = (None, None));
    }
    cx.set_menus(menu_bar(MENU_MARKDOWN.get()));
}

fn menu_bar(markdown: bool) -> Vec<Menu> {
    use crate::settings::tr;
    vec![
        Menu {
            name: "Oh My Notes".into(),
            items: vec![
                MenuItem::action(tr("关于 Oh My Notes", "About Oh My Notes"), OpenAbout),
                MenuItem::action(tr("检查更新…", "Check for Updates…"), CheckForUpdates),
                MenuItem::separator(),
                MenuItem::action(tr("设置…", "Settings…"), OpenSettings),
                MenuItem::separator(),
                MenuItem::os_submenu(tr("服务", "Services"), SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(tr("隐藏 Oh My Notes", "Hide Oh My Notes"), HideApp),
                MenuItem::action(tr("隐藏其他", "Hide Others"), HideOthers),
                MenuItem::action(tr("全部显示", "Show All"), ShowAll),
                MenuItem::separator(),
                MenuItem::action(tr("退出 Oh My Notes", "Quit Oh My Notes"), Quit),
            ],
            disabled: false,
        },
        Menu {
            name: tr("文件", "File").into(),
            items: vec![
                MenuItem::action(tr("新建文档", "New Document"), NewDoc),
                MenuItem::action(tr("新建笔记窗口", "New Note Window"), crate::quick_note::QuickNew),
                MenuItem::action(tr("打开 Markdown 文件…", "Open Markdown File…"), OpenFile),
                MenuItem::action(tr("添加空间…", "Add Space…"), OpenFolder),
                MenuItem::separator(),
                MenuItem::action(tr("导入为文档…", "Import as Document…"), ImportDoc),
                MenuItem::action(tr("导入文件夹…", "Import Folder…"), ImportFolder),
                MenuItem::action(tr("从其他应用导入…", "Import from Another App…"), ImportFromApps),
                MenuItem::action(tr("剪藏网页…", "Clip Web Page…"), ClipWebPage),
                MenuItem::separator(),
                MenuItem::action(tr("新建标签页", "New Tab"), crate::tabs::NewTab),
                MenuItem::action(tr("重新打开关闭的标签页", "Reopen Closed Tab"), crate::tabs::ReopenClosedTab),
                MenuItem::separator(),
                MenuItem::action(tr("关闭标签页", "Close Tab"), crate::tabs::CloseTab),
                MenuItem::action(tr("关闭窗口", "Close Window"), CloseWindow),
            ],
            disabled: false,
        },
        Menu {
            name: tr("编辑", "Edit").into(),
            items: {
                use crate::editor::keymap as k;
                vec![
                    MenuItem::os_action(MENU_UNDO.with(|u| u.borrow().0.clone()).unwrap_or_else(|| tr("撤销", "Undo").into()), k::Undo, OsAction::Undo),
                    MenuItem::os_action(MENU_UNDO.with(|u| u.borrow().1.clone()).unwrap_or_else(|| tr("重做", "Redo").into()), k::Redo, OsAction::Redo),
                    MenuItem::separator(),
                    MenuItem::os_action(tr("剪切", "Cut"), k::Cut, OsAction::Cut),
                    MenuItem::os_action(tr("拷贝", "Copy"), k::Copy, OsAction::Copy),
                    MenuItem::action(tr("拷贝为 Markdown", "Copy as Markdown"), k::CopyMarkdown),
                    MenuItem::os_action(tr("粘贴", "Paste"), k::Paste, OsAction::Paste),
                    MenuItem::os_action(tr("全选", "Select All"), k::SelectAll, OsAction::SelectAll),
                    MenuItem::separator(),
                    MenuItem::action(tr("整理本文空格", "Add Spaces Between Chinese and English"), k::SpaceCjk),
                    MenuItem::action(tr("格式化 JSON", "Format JSON"), k::FormatJson),
                    MenuItem::action(tr("压缩 JSON", "Compact JSON"), k::CompactJson),
                ]
            },
            disabled: false,
        },
        Menu {
            name: tr("插入", "Insert").into(),
            items: {
                use crate::editor::keymap as k;
                let mut items = vec![
                    MenuItem::action(tr("链接", "Link"), k::Link),
                    MenuItem::action(tr("表格", "Table"), k::InsertTable),
                    MenuItem::action(tr("分隔线", "Divider"), k::InsertDivider),
                ];
                if !markdown { items.push(MenuItem::action(tr("提醒", "Reminder"), k::InsertReminder)); }
                items
            },
            disabled: false,
        },
        Menu {
            name: tr("格式", "Format").into(),
            items: {
                use crate::editor::keymap as k;
                let mut items = vec![MenuItem::action(tr("粗体", "Bold"), k::Bold), MenuItem::action(tr("斜体", "Italic"), k::Italic)];
                if !markdown { items.push(MenuItem::action(tr("下划线", "Underline"), k::Underline)); }
                items.extend([
                    MenuItem::action(tr("删除线", "Strikethrough"), k::Strike),
                    MenuItem::action(tr("行内代码", "Inline code"), k::InlineCode),
                    MenuItem::separator(),
                    MenuItem::submenu(Menu {
                        name: tr("转换为", "Turn into").into(),
                        items: vec![
                            MenuItem::action(tr("正文", "Text"), k::TurnText),
                            MenuItem::action(tr("一级标题", "Heading 1"), k::TurnH1),
                            MenuItem::action(tr("二级标题", "Heading 2"), k::TurnH2),
                            MenuItem::action(tr("三级标题", "Heading 3"), k::TurnH3),
                            MenuItem::action(tr("无序列表", "Bulleted list"), k::TurnBullet),
                            MenuItem::action(tr("有序列表", "Numbered list"), k::TurnOrdered),
                            MenuItem::action(tr("任务", "Task"), k::TurnTodo),
                            MenuItem::action(tr("引用", "Quote"), k::TurnQuote),
                            MenuItem::action(tr("代码块", "Code block"), k::TurnCode),
                        ],
                        disabled: false,
                    }),
                ]);
                if !markdown {
                    items.push(MenuItem::submenu(Menu {
                        name: tr("对齐", "Align").into(),
                        items: vec![
                            MenuItem::action(tr("左对齐", "Align left"), k::AlignLeft),
                            MenuItem::action(tr("居中对齐", "Align center"), k::AlignCenter),
                            MenuItem::action(tr("右对齐", "Align right"), k::AlignRight),
                        ],
                        disabled: false,
                    }));
                }
                items
            },
            disabled: false,
        },
        Menu {
            name: {
                use crate::settings::Lang as L;
                match crate::settings::lang() { L::Zh => "显示", L::ZhTw => "顯示", L::En => "View", L::Ja => "表示", L::Ko => "보기", L::Fr => "Présentation", L::Es => "Visualización", L::Ar => "عرض", L::Tr => "Görüntü", L::Vi => "Xem" }.into()
            },
            items: vec![
                MenuItem::action(tr("放大", "Zoom In"), crate::zoom::ZoomInText),
                MenuItem::action(tr("缩小", "Zoom Out"), crate::zoom::ZoomOutText),
                MenuItem::action(tr("实际大小", "Actual Size"), crate::zoom::ResetTextZoom),
                MenuItem::separator(),
                MenuItem::action(tr("切换深色 / 浅色", "Toggle Dark Mode"), ToggleDarkMode),
                MenuItem::separator(),
                MenuItem::action(tr("在侧栏中显示", "Reveal in Sidebar"), RevealInSidebar),
            ],
            disabled: false,
        },
        crate::nav_history::menu(),
        Menu {
            name: tr("窗口", "Window").into(),
            items: vec![
                MenuItem::action(tr("最小化", "Minimize"), Minimize),
                MenuItem::action(tr("缩放", "Zoom"), Zoom),
                MenuItem::separator(),
                MenuItem::action(tr("显示上一个标签页", "Show Previous Tab"), crate::tabs::PreviousTab),
                MenuItem::action(tr("显示下一个标签页", "Show Next Tab"), crate::tabs::NextTab),
                MenuItem::action(tr("向右分屏", "Split Right"), crate::tabs::SplitRight),
                MenuItem::action(tr("向下分屏", "Split Down"), crate::tabs::SplitDown),
                MenuItem::separator(),
                MenuItem::action(tr("进入 / 退出全屏幕", "Enter / Exit Full Screen"), ToggleFullScreen),
            ],
            disabled: false,
        },
    ]
}

pub fn bind_keys(cx: &mut App) {
    let keys = vec![
        KeyBinding::new("cmd-a", crate::editor::keymap::SelectAll, Some("Workspace")),
        KeyBinding::new("cmd-z", crate::editor::keymap::Undo, Some("Workspace")),
        KeyBinding::new("cmd-shift-z", crate::editor::keymap::Redo, Some("Workspace")),
        KeyBinding::new("cmd-y", crate::editor::keymap::Redo, Some("Workspace")),
        KeyBinding::new(crate::shortcuts::NEW_DOC, NewDoc, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-shift-i", ImportDoc, None),
        KeyBinding::new("cmd-shift-u", ClipWebPage, None),
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("cmd-shift-o", OpenFolder, None),
        KeyBinding::new("cmd-alt-b", ToggleSidebar, None),
        KeyBinding::new("cmd-\\", ToggleSidebar, None),
        KeyBinding::new("cmd-shift-b", RevealInSidebar, None),
        KeyBinding::new(crate::copy_path::KEYS[0], crate::copy_path::CopyPath, None),
        KeyBinding::new(crate::copy_path::KEYS[1], crate::copy_path::CopyRelativePath, None),
        KeyBinding::new("cmd-j", FocusSearch, None),
        KeyBinding::new("cmd-f", FindInDoc, None),
        KeyBinding::new("cmd-shift-h", ReplaceInDoc, None),
        KeyBinding::new("enter", ConfirmOk, Some("Confirm")),
        KeyBinding::new("escape", ConfirmCancel, Some("Confirm")),
        KeyBinding::new("cmd-shift-n", crate::quick_note::QuickNew, None),
        KeyBinding::new("cmd-w", crate::tabs::CloseTab, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("cmd-q", Quit, None),
    ];
    cx.bind_keys(keys);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("ctrl-cmd-d", ToggleDarkMode, None),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new("f11", ToggleFullScreen, None), KeyBinding::new("cmd-h", ReplaceInDoc, None)]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new("cmd-shift-d", ToggleDarkMode, None)]);
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(handle) = cx.active_window().and_then(|w| w.downcast::<Workspace>()) {
            cx.defer(move |cx| {
                if let Err(e) = handle.update(cx, |ws, window, cx| ws.close_window(window, cx)) { eprintln!("无法关闭笔记窗口：{e}"); }
            });
        }
    });
    cx.on_action(|_: &Quit, cx| cx.defer(quit));
    cx.on_action(|_: &ToggleDarkMode, cx| cx.defer(|cx| {
        let Some(h) = cx.windows().into_iter().find_map(|w| w.downcast::<Workspace>()) else { return };
        let to = if crate::theme::dark() { "light" } else { "dark" };
        let _ = h.update(cx, |ws, _, cx| {
            if ws.active_space_dark_override().is_some()
                && let Some((_, key, _, _)) = ws.resolved_active_space()
            {
                let _ = ws.store.update_space_meta(&key, |m| { m.space_appearance = Some(to.into()); });
                ws.sync_active_space_theme(cx);
            } else {
                ws.set_pref(|p| p.appearance = to.into(), cx);
            }
        });
    }));
    crate::modes::bind_keys(cx);
    crate::typewriter::bind_keys(cx);
    crate::editor::vim::bind_keys(cx);
    crate::zoom::bind_keys(cx);
    crate::focus::bind_keys(cx);
    crate::nav_history::bind_keys(cx);
    crate::tabs::bind_keys(cx);
    crate::shortcuts::bind_space_keys(cx);
}

pub fn quit(cx: &mut App) {
    quit_after(cx, quit, |_| true);
}

pub fn quit_for_update(cx: &mut App, before_quit: impl FnOnce(&mut App) -> bool) {
    quit_after(cx, crate::update::install, before_quit);
}

fn quit_after(cx: &mut App, retry: fn(&mut App), before_quit: impl FnOnce(&mut App) -> bool) {
    crate::devtools::mark("quit");
    let ready = cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<Workspace>())
        .map(|w| w.update(cx, |ws, window, cx| { ws.save_tabs(); ws.save_all_before(window, cx, move |_, _, cx| cx.defer(retry)) }).unwrap_or(false))
        .fold(true, |ready, saved| ready & saved);
    if ready && before_quit(cx) {
        if let Some(store) = cx.try_global::<SharedStore>() {
            store.key_cache().lock_all();
        }
        crate::devtools::mark("quitting");
        cx.quit();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SaveStatus {
    Idle,
    Saved,
    Saving,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct RowMenu {
    pub id: String,
    pub pos: Point<Pixels>,
    pub corner: Anchor,
    pub sub: bool,
    pub batch: bool,
    pub from: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Doc,
    Default,
    Folder,
    Trash,
    Settings,
}

#[derive(Clone, Debug)]
pub enum Confirm {
    Delete { ids: Vec<String>, batch: bool },
    Restore(String),
    Purge(String),
    EmptyTrash,
    RemoveUnused(std::path::PathBuf, Vec<(String, u64)>),
    Refs { show: bool, no_ask: bool },
    SaveFailed,
    Migrate(crate::store::ConsentReason),
    RemoveFolder(String, String),
    RemoveFromCloud(String, String),
    EmptyTrashOf(String, String, usize),
    Space(crate::cloud::ui::space::Ask),
    RestoreFolder,
    RotateKey,
    Convert { id: String, markdown: bool, losses: Vec<crate::markdown::Loss> },
    Import { what: DropImport, target: crate::sidebar_drop::SidebarDropAt },
    AddFolder(Vec<(std::path::PathBuf, fdl_core::shown::Survey)>),
    HistoryOff,
    RunFile(std::path::PathBuf),
    OpenApp { url: String, scheme: String, always: bool },
    LibraryFailed { at: std::path::PathBuf, why: String, denied: bool },
}

#[derive(Clone, Debug)]
pub enum DropImport { Files(Vec<std::path::PathBuf>) }

pub type AfterSave = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Default)]
struct ListedDocs { root: String, entries: crate::shared_store::Rows, trash: Vec<crate::store::TrashEntry>, warnings: Vec<String> }
struct DeletedDocs { deleted: Vec<String>, errors: Vec<String>, changes: Vec<crate::store::FileDelta> }

type MarkdownRestSlot = std::sync::Arc<(std::sync::Mutex<Option<Option<(crate::model::Document, Vec<usize>)>>>, std::sync::Condvar)>;

struct PendingMarkdownRest {
    id: String,
    editor: Entity<Editor>,
    slot: MarkdownRestSlot,
    first_blocks: usize,
    _task: Task<()>,
}

pub struct Rename {
    pub id: String,
    pub field: Entity<TextField>,
    _subs: Vec<Subscription>,
}

pub struct Workspace {
    pub quick_note: bool,
    pub frame: crate::quick_note::Frame,
    quick_made: Option<(String, String)>,
    pub shortcut_recording: Option<String>,
    pub shortcut_strokes: Vec<String>,
    pub shortcut_error: Option<(String, String)>,
    pub settings_page: crate::settings::Page,
    pub settings_from: View,
    pub history_retention_days: u32,
    pub theme_menu: Option<String>,
    pub theme_anchor: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    pub lang_menu: Option<crate::settings::Lang>,
    pub lang_anchor: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    pub pref_menu: Option<crate::settings::PrefMenu>,
    pub pref_anchors: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<SharedString, Bounds<Pixels>>>>,
    pub font_menu: Option<crate::settings::FontMenu>,
    pub font_anchors: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>>>,
    pub settings_filter: Entity<TextField>,
    pub quick_path_field: Entity<TextField>,
    pub quick_name_field: Entity<TextField>,
    pub sync_proxy_field: Entity<TextField>,
    pub profile_name_field: Entity<TextField>,
    pub avatar_crop: Option<crate::profile_ui::AvatarCrop>,
    pub ai_settings: Entity<crate::ai_rewrite::AiSettingsState>,
    pub(crate) mdz: crate::export_formats::MdzRegistry,
    pub(crate) mdz_conflict: Option<String>,
    pub(crate) pending_search_hit: Option<(String, (String, String, usize))>,
    pub(crate) pending_open_at: Option<(String, usize)>,
    pub(crate) refocus_editor: bool,
    pub(crate) autosave: crate::shared_store::autosave::Autosave,
    autosave_task: Option<Task<()>>,
    markdown_rest: Option<PendingMarkdownRest>,
    pub(crate) crypto_dialog: Option<crate::crypto_ui::CryptoDialog>,
    crypto_dialog_subs: Vec<Subscription>,
    pub(crate) locked_screen: Option<crate::crypto_ui::LockedDocScreen>,
    locked_screen_subs: Vec<Subscription>,
    current_encrypted: Option<(String, bool)>,
    _crypto_idle_task: Task<()>,
    native_sidebar: crate::native_header::NativeSidebar,
    pub store: SharedStore,
    pub entries: crate::entries::Entries,
    pub current: Option<String>,
    pub editor: Option<Entity<Editor>>,
    pub search: Entity<TextField>,
    pub search_sel: Option<usize>,
    pub sidebar_open: bool,
    pub(crate) slide: Option<crate::sidebar_slide::Slide>,
    pub sidebar_width: f32,
    pub sidebar_drag: bool,
    sidebar_was_open: bool,
    last_fullscreen: Option<bool>,
    widen_from: Option<f32>,
    keyboard_inset: f32,
    pub(crate) sidebar_auto_hidden: bool,
    pub folder_current: Option<String>,
    pub create_menu: Option<(Option<String>, Point<Pixels>, SharedString)>,
    pub create_nav: crate::folders::CreateNav,
    pub crumb_menu: Option<(Vec<crate::folders::Crumb>, Point<Pixels>, Anchor)>,
    pub folder_drag: crate::sidebar_drag::SidebarDrag,
    pub(crate) tree_writes: crate::tree_writes::TreeWrites,
    pub(crate) window: AnyWindowHandle,
    pub search_open: bool,
    pub downloading: Option<String>,
    pub opening: Option<String>,
    pub(crate) preloaded: Option<(String, anyhow::Result<crate::store::ReadMarkdown>)>,
    pub(crate) tabs: crate::tabs::Layout,
    pub(crate) tab_pending: Option<String>,
    pub status: SaveStatus,
    pub row_menu: Option<RowMenu>,
    pub cloud_pop: Option<(String, Point<Pixels>)>,
    pub conflicts_for: Option<(String, usize)>,
    pub rename: Option<Rename>,
    pub(crate) file_history: crate::file_history::FileHistory,
    pub(crate) nav: crate::nav_history::NavHistory,
    pub more_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    pub doc_menu: bool,
    pub doc_sub: Option<DocSub>,
    pub on_top: bool,
    pub focus_mode: crate::focus::Focus,
    pub doc_sub_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub doc_info: Option<DocInfo>,
    pub comments_page: Option<crate::comments_page::CommentsPage>,
    pub assets_page: Option<crate::assets_page::AssetsPage>,
    pub vault_switch: Option<crate::settings::VaultSwitchDialog>,
    pub app_import: Option<crate::app_backup::ImportDialog>,
    pub local_backup_mgr: Option<crate::local_backup::BackupManagerDialog>,
    pub e2ee_recover: Option<crate::cloud::ui::e2ee::Form>,
    pub history: Option<crate::history::HistoryView>,
    pub preview: Option<crate::history::Preview>,
    pub version_rename: Option<crate::history::VersionRename>,
    pub(crate) synced_note_generation: u64,
    pub list_scroll: ScrollHandle,
    pub search_scroll: ScrollHandle,
    pub search_cache: std::cell::RefCell<crate::search::SearchCache>,
    pub row_sub_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub batch: Option<Vec<String>>,
    pub batch_top: Option<String>,
    pub confirm: Option<Confirm>,
    pub confirm_focus: FocusHandle,
    pub confirm_return: Option<Option<WeakFocusHandle>>,
    pub dialog_focus: crate::design::DialogFocus,
    pub(crate) parts: crate::regions::Parts,
    pub(crate) tree_cursor: Option<String>,
    pub(crate) tree_lit: Option<String>,
    pub(crate) page_nav: crate::page_keys::PageNav,
    pub view: View,
    pub folder_page: crate::folder_page::FolderPage,
    pub settings_scroll: ScrollHandle,
    pub trash: Vec<crate::store::TrashEntry>,
    pub trash_menu: Option<(String, Point<Pixels>, Anchor)>,
    pub trash_days_menu: bool,
    pub folded: [bool; 3],
    pub folded_tops: std::collections::HashSet<String>,
    pub expanded: HashSet<String>,
    pub(crate) sidebar_here: Option<String>,
    pub(crate) here_from: Option<(View, Option<String>, Option<String>, u64, HashSet<String>)>,
    pub sidebar_drop: Option<crate::sidebar_drop::SidebarDropAt>,
    pub move_dlg: Option<crate::tree::MoveDialog>,
    pub export_md: Option<crate::transfer::ExportMd>,
    pub import_apps: Option<crate::transfer::ImportApps>,
    pub web_clipper: Option<crate::web_clipper::WebClipper>,
    pub mode_menu: bool,
    pub mode_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub more_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub shortcuts: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) save_task: Option<Task<()>>,
    view_state_task: Option<Task<()>>,
    pub(crate) place_seen: Option<u64>,
    pub(crate) place_task: Option<Task<()>>,
    pub(crate) dirty_since: Option<Instant>,
    pub(crate) unsaved: bool,
    pub(crate) after_save: Option<AfterSave>,
    pub(crate) editor_sub: Option<Subscription>,
    start_later: bool,
    load_cover: bool,
    _subs: Vec<Subscription>,
}

pub(crate) fn notify_system(title: &str, body: &str, cx: &mut App) {
    if crate::devtools::scripted() {
        return eprintln!("notification: {title} / {body}");
    }
    crate::logging::write(&format!("notification: {title}"));
    #[cfg(target_os = "macos")]
    {
        let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("display notification \"{}\" with title \"{}\"", q(body), q(title));
        std::thread::spawn(move || std::process::Command::new("osascript").arg("-e").arg(script).status());
    }
    #[cfg(windows)]
    if let Err(e) = crate::toast::show(title, body) {
        crate::logging::write(&format!("toast: {e}"));
        crate::tray::notify(title, body, cx);
    }
    let _ = cx;
}

impl Workspace {
    pub(crate) fn sync_peers(&self, cx: &mut Context<Self>, entries: &crate::shared_store::Rows, trash: Option<&[crate::store::TrashEntry]>) {
        for peer in Self::other_workspaces(cx) {
            let (entries, trash) = (entries.clone(), trash.map(<[_]>::to_vec));
            peer.update(cx, |ws, cx| {
                ws.entries.set(entries); if let Some(trash) = trash { ws.trash = trash; } ws.sort();
                cx.notify();
            });
        }
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_window(false, window, cx)
    }

    pub fn new_window(quick: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build_window(quick, None, None, window, cx)
    }

    pub fn new_document_window(document: Option<String>, opener: Option<crate::quick_note::Opener>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build_window(true, document, opener, window, cx)
    }

    fn build_window(quick: bool, document: Option<String>, opener: Option<crate::quick_note::Opener>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        use crate::quick_note::Frame;
        let frame = if !quick { Frame::Main } else if document.is_some() { Frame::Document } else { Frame::Quick };
        crate::settings::load();
        crate::settings::check_fonts(cx);
        cx.observe_global::<crate::font_downloads::Tick>(|ws, cx| if ws.font_menu.is_some() { cx.notify() }).detach();
        cx.observe_global::<crate::font_downloads::Changed>(|_, cx| cx.notify()).detach();
        if cx.has_global::<crate::cloud::Cloud>() { cx.observe_global::<crate::cloud::Cloud>(|_, cx| cx.notify()).detach(); }
        if !cx.has_global::<SharedStore>() { cx.set_global(SharedStore::open()); }
        let mut store = cx.global::<SharedStore>().clone();
        let listed = crate::loading::begin(&mut store, cx);
        let start_later = listed.is_none();
        let entries = listed.unwrap_or_default();
        let search = cx.new(|cx| {
            let mut f = TextField::new("搜索", cx);
            f.tab_events = true;
            f
        });
        let settings_filter = cx.new(|cx| TextField::new("搜索快捷键", cx));
        let quick_field = |placeholder: SharedString, text: &str, cx: &mut Context<Self>| cx.new(|cx| {
            let mut f = TextField::new(placeholder, cx);
            f.set_text(text, cx);
            f
        });
        let p = crate::settings::prefs();
        let (quick_path_field, quick_name_field) = (quick_field("YYYY/MM".into(), &p.quick_note_path, cx), quick_field("YYYYMMDD".into(), &p.quick_note_name, cx));
        let sync_proxy_field = quick_field("跟随系统".into(), &p.sync_proxy, cx);
        let profile_name_field = quick_field(fdl_core::comments::system_author().into(), &p.profile_name, cx);
        let ai_settings = cx.new(crate::ai_rewrite::AiSettingsState::new);
        let crypto_idle_task = cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(30)).await;
            let alive = this.update_in(cx, |w, window, cx| {
                let has_expired = w.store.key_cache().with(|c| c.has_expired());
                let mut flush_ok = true;
                if has_expired {
                    let all_clean = !w.has_any_unsaved(cx)
                        && Self::other_workspaces(cx).iter().all(|p| !p.read(cx).has_any_unsaved(cx));
                    if !all_clean {
                        if !w.flush_all_unsaved(cx) { flush_ok = false; }
                        for peer in Self::other_workspaces(cx) {
                            if !peer.update(cx, |pw, cx| pw.flush_all_unsaved(cx)) { flush_ok = false; }
                        }
                    }
                }
                let evicted = if flush_ok { w.store.key_cache().with(|c| c.evict_expired()) } else { 0 };
                let stale = evicted > 0
                    || w.has_stale_unlocked_view(cx)
                    || Self::other_workspaces(cx).iter().any(|p| p.read(cx).has_stale_unlocked_view(cx));
                if stale {
                    w.reconcile_locked_crypto(window, cx);
                    let me = window.window_handle().window_id();
                    for h in cx.windows().into_iter().filter(|win| win.window_id() != me).filter_map(|win| win.downcast::<Workspace>()) {
                        let _ = h.update(cx, |pw, win, cx| pw.reconcile_locked_crypto(win, cx));
                    }
                }
            });
            if alive.is_err() { break; }
        });
        crate::profile::sync_person();
        let subs = vec![
            cx.observe_window_visibility(window, |_, v, _, _| if v.is_visible() { crate::disk_poll::poke() }),
            cx.subscribe_in(&settings_filter, window, |this, field, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Changed => cx.notify(),
                TextFieldEvent::Cancel => {
                    match resolve_settings_filter_cancel(!field.read(cx).text.is_empty()) {
                        SettingsFilterCancelAction::ClearQuery => field.update(cx, |f, cx| f.set_text("", cx)),
                        SettingsFilterCancelAction::BlurToWorkspace => window.focus(&this.focus, cx),
                    }
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe(&quick_path_field, |w, f, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { let t = f.read(cx).text.clone(); w.set_pref(|p| p.quick_note_path = t, cx); }),
            cx.subscribe(&quick_name_field, |w, f, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { let t = f.read(cx).text.clone(); w.set_pref(|p| p.quick_note_name = t, cx); }),
            cx.subscribe(&profile_name_field, |w, f, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { let t = f.read(cx).text.trim().to_string(); w.set_pref(|p| p.profile_name = t, cx); crate::profile::sync_person(); }),
            cx.subscribe(&sync_proxy_field, |w, f, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { w.proxy_typed(f.read(cx).text.trim().to_string(), cx) }),
            cx.observe_window_bounds(window, |this, window, cx| crate::quick_note::remember(window, this.frame, cx)),
            cx.on_focus_lost(window, |this, window, cx| if !crate::design::focus::restore(window, cx) {
                let f = window.focus_lost_restore_target(cx).unwrap_or_else(|| this.focus.clone());
                window.focus(&f, cx);
            }),
            cx.observe_window_appearance(window, |this, _, cx| {
                cx.set_reduce_motion(crate::reduce_motion::on());
                if crate::settings::sync_dark(cx) { crate::settings::refresh_all(this, cx); }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                let _s = crate::devtools::span("activate");
                crate::cloud::e2ee::FRONT.store(window.is_window_active(), std::sync::atomic::Ordering::Relaxed);
                if window.is_window_active() {
                    if window.focused(cx).is_none_or(|f| !f.is_rendered(window)) && this.focus.is_rendered(window) {
                        window.focus(&this.focus, cx);
                    }
                    cx.set_reduce_motion(crate::reduce_motion::on());
                    crate::settings::reread(this, cx);
                    if let Some(id) = &this.current { crate::quick_note::used(id, cx); }
                    if let Some(id) = this.current.clone().or_else(|| this.folder_current.clone()) && this.store.set_active(&id) { cx.defer(crate::settings::top_switched); }
                    if !this.store.file_task_busy() && !this.store.loading() && !this.tree_writes_pending() {
                        let keys = this.store.top_keys_dirs().into_iter().map(|(k, _)| k).collect();
                        this.relist(keys, cx);
                        this.refresh_external(Some(window.window_handle().window_id()), cx);
                    }
                    if let Some(ed) = this.editor.clone() { ed.update(cx, |e, cx| e.files_changed(cx)); }
                    crate::update::check_if_stale(cx); crate::cloud::Cloud::focused(cx); cx.notify();
                }
                else if !this.store.file_task_busy() { this.cancel_card_drag(cx); this.end_folder_drag(true, cx); this.cancel_shortcut_recording(cx); if !this.tree_writes_pending() {
                    if crate::shared_store::autosave::blur_saves_off_thread() {
                        this.autosave_in_use(true, cx);
                    } else {
                        this.flush_in_use(cx);
                    }
                } }
            }),
            cx.subscribe_in(&search, window, |this, _, ev: &TextFieldEvent, window, cx| {
                match ev {
                    TextFieldEvent::Changed => {
                        this.search_sel = this.default_search_sel(cx);
                        this.search_scroll.set_offset(point(px(0.), px(0.)));
                    }
                    TextFieldEvent::Tab => this.search_tab(window, cx),
                    TextFieldEvent::Up => this.move_search_sel(-1, cx),
                    TextFieldEvent::Down => this.move_search_sel(1, cx),
                    TextFieldEvent::Submit => {
                        if let Some(ix) = this.search_sel {
                            this.pick_search(ix, crate::tabs::OpenIn::Here, window, cx)
                        }
                    }
                    TextFieldEvent::SecondarySubmit => {
                        if let Some(ix) = this.search_sel {
                            this.pick_search(ix, crate::tabs::OpenIn::Tab, window, cx)
                        }
                    }
                    TextFieldEvent::Cancel => this.close_search(window, cx),
                    _ => {}
                }
                cx.notify();
            }),
            cx.on_app_quit(|this, cx| {
                crate::quick_note::persist(cx);
                this.remember_scrolls(cx); this.flush_view_state(); this.save_tabs(); this.save_place(cx);
                let busy = this.store.file_task_busy();
                if !busy { this.settle_tree_writes(cx); }
                if !busy { this.flush_all_unsaved(cx); }
                this.land_markdown_rest(cx);
                let mut seen = std::collections::HashSet::new();
                let is_plaintext = |id: Option<&str>, store: &SharedStore| {
                    id.is_none_or(|id| !store.is_encrypted(id) && store.enclosing_vault(id).is_none())
                };
                if this.preview.is_none() {
                    if let Some(id) = &this.current { seen.insert(id.clone()); }
                    if this.unsaved
                        && is_plaintext(this.current.as_deref(), &this.store)
                        && let Some(ed) = &this.editor
                        && let Err(error) = this.store.recover_later(this.current.as_deref(), ed.read(cx).core.committed_doc().as_ref())
                    {
                        crate::logging::write(&format!("Could not preserve unsaved document: {error:#}"));
                    }
                }
                for pane in &this.tabs.panes {
                    for tab in &pane.tabs {
                        if let Some(st) = &tab.state
                            && st.unsaved
                            && st.preview.is_none()
                            && is_plaintext(st.current.as_deref(), &this.store)
                            && let Some(ed) = &st.editor
                            && st.current.as_ref().is_none_or(|id| seen.insert(id.clone()))
                            && let Err(error) = this.store.recover_later(st.current.as_deref(), ed.read(cx).core.committed_doc().as_ref())
                        {
                            crate::logging::write(&format!("Could not preserve unsaved document: {error:#}"));
                        }
                    }
                }
                if !this.unsaved && let Some(id) = &this.current { this.store.forget_loaded(id); }
                let keys = this.store.key_cache();
                async move { keys.lock_all(); }
            }),
        ];
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            crate::quick_note::persist(cx);
            this.update(cx, |w, cx| {
                w.prepare_window_close(cx);
                let saved = w.save_all_before(window, cx, |w, window, cx| { w.drop_blank_quick_note(cx); w.forget_on_close(window, cx); window.remove_window() });
                if saved { w.drop_blank_quick_note(cx); w.forget_on_close(window, cx); }
                saved
            }).unwrap_or(true)
        });
        if !quick {
            crate::local_files::main_window_registered();
            crate::settings::watch_themes(cx);
        }
        crate::disk_poll::start(cx);
        crate::reminders::start(cx);
        let settings = store.settings();
        let (sidebar_open, sidebar_width) = if quick { crate::quick_note::new_window_sidebar(opener, settings.sidebar_width.unwrap_or(theme::SIDEBAR_WIDTH)) } else { (!crate::settings::prefs().sidebar_closed, settings.sidebar_width.unwrap_or(theme::SIDEBAR_WIDTH)) };
        let history_retention_days = store.history_retention_days();
        let mut ws = Workspace {
            quick_note: quick,
            frame,
            quick_made: None,
            shortcut_recording: None,
            shortcut_strokes: vec![],
            shortcut_error: None,
            settings_page: Default::default(),
            settings_from: View::Default,
            history_retention_days,
            theme_menu: None,
            theme_anchor: Default::default(),
            lang_menu: None,
            lang_anchor: Default::default(),
            pref_menu: None,
            pref_anchors: Default::default(),
            font_menu: None,
            font_anchors: Default::default(),
            settings_filter,
            quick_path_field,
            quick_name_field,
            sync_proxy_field,
            profile_name_field,
            avatar_crop: None,
            ai_settings,
            mdz: crate::export_formats::MdzRegistry::shared(),
            mdz_conflict: None,
            pending_search_hit: None,
            pending_open_at: None,
            refocus_editor: false,
            autosave: Default::default(),
            autosave_task: None,
            markdown_rest: None,
            crypto_dialog: None,
            crypto_dialog_subs: vec![],
            locked_screen: None,
            locked_screen_subs: vec![],
            current_encrypted: None,
            _crypto_idle_task: crypto_idle_task,
            store,
            entries: entries.into(),
            current: None,
            editor: None,
            search,
            search_sel: None,
            sidebar_open,
            slide: None,
            sidebar_width,
            sidebar_was_open: quick && sidebar_open,
            last_fullscreen: None,
            widen_from: None,
            keyboard_inset: 0.,
            sidebar_auto_hidden: false,
            sidebar_drag: false,
            folder_current: None,
            create_menu: None,
            create_nav: Default::default(),
            crumb_menu: None,
            folder_drag: Default::default(),
            tree_writes: Default::default(),
            window: window.window_handle(),
            search_open: false,
            downloading: None,
            opening: None,
            preloaded: None,
            status: SaveStatus::Idle,
            row_menu: None,
            cloud_pop: None,
            conflicts_for: None,
            rename: None,
            file_history: Default::default(),
            nav: Default::default(),
            more_bounds: Default::default(),
            doc_menu: false,
            on_top: false,
            focus_mode: Default::default(),
            doc_sub: None,
            doc_sub_bounds: Rc::new(Cell::new(None)),
            doc_info: None,
            comments_page: None,
            assets_page: None,
            vault_switch: None,
            app_import: None,
            local_backup_mgr: None,
            e2ee_recover: None,
            history: None,
            preview: None,
            version_rename: None,
            synced_note_generation: 0,
            list_scroll: ScrollHandle::new(),
            search_scroll: ScrollHandle::new(),
            search_cache: Default::default(),
            row_sub_bounds: Rc::new(Cell::new(None)),
            batch: None,
            batch_top: None,
            confirm: None,
            confirm_focus: cx.focus_handle(),
            confirm_return: None,
            dialog_focus: crate::design::DialogFocus::new(cx),
            parts: crate::regions::Parts::new(cx),
            tree_cursor: None,
            tree_lit: None,
            page_nav: crate::page_keys::PageNav::new(cx),
            view: View::Default,
            folder_page: Default::default(),
            tabs: Default::default(),
            tab_pending: None,
            settings_scroll: ScrollHandle::new(),
            trash: vec![],
            trash_menu: None,
            trash_days_menu: false,
            mode_menu: false,
            mode_btn_bounds: Rc::new(Cell::new(None)),
            more_btn_bounds: Rc::new(Cell::new(None)),
            native_sidebar: Default::default(),
            shortcuts: false,
            folded: [false; 3],
            folded_tops: Default::default(),
            expanded: HashSet::new(),
            sidebar_here: None,
            here_from: None,
            sidebar_drop: None,
            move_dlg: None,
            export_md: None,
            import_apps: None,
            web_clipper: None,
            focus: cx.focus_handle(),
            save_task: None,
            view_state_task: None,
            place_seen: None,
            place_task: None,
            dirty_since: None,
            unsaved: false,
            after_save: None,
            editor_sub: None,
            start_later: start_later && document.is_none() && !quick,
            load_cover: false,
            _subs: subs,
        };
        ws.sync_active_space_theme_atomics();
        ws.sort();
        ws.load_page_view();
        match document {
            Some(id) => { ws.reveal_in_tree(&id); ws.open(&id, window, cx); }
            None if quick => ws.new_quick_note(window, cx),
            None if ws.start_later => { ws.view = View::Default; window.focus(&ws.focus, cx); }
            None => ws.open_start(window, cx),
        }
        ws.show_warnings(cx);
        ws
    }

    pub(crate) fn starting(&self) -> bool { self.start_later || self.store.loading() }

    fn switch_space_slot(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.switch_space_by_index(idx, window, cx);
    }

    fn open_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tree = self.restore_tree();
        let active_folder = self.active_space_tree_scope().map(|k| crate::shared_store::top_row(&k)).or_else(|| self.default_folder());
        let start_folder = crate::settings::prefs().start_folder;
        if start_folder {
            match resolve_start_action(true, active_folder.is_some(), false) {
                StartAction::OpenSpaceFolder => {
                    if let Some(row) = active_folder { self.open_folder(&row, window, cx); }
                }
                StartAction::ShowEmpty | StartAction::KeepRestored => {
                    self.view = View::Default;
                    self.current = None;
                    self.folder_current = None;
                    window.focus(&self.focus, cx);
                }
            }
            return;
        }
        let restored = self.restore_tabs(!tree, window, cx);
        if matches!(resolve_start_action(false, active_folder.is_some(), restored), StartAction::KeepRestored) {
            return;
        }
        self.view = View::Default;
        self.current = None;
        self.folder_current = None;
        window.focus(&self.focus, cx);
    }

    fn show_warnings(&mut self, cx: &mut Context<Self>) {
        let warnings = self.store.take_warnings();
        if !warnings.is_empty() {
            let msg = warnings.iter().map(|s| crate::settings::diagnostic(s)).collect::<Vec<_>>().join(crate::settings::tr("；", "; "));
            self.show_toast_kind(ToastKind::Error, &msg, cx);
            self.status = SaveStatus::Failed(msg);
        }
    }

    pub(crate) fn loaded(&mut self, entries: crate::shared_store::Rows, window: &mut Window, cx: &mut Context<Self>) {
        self.entries.set(entries);
        if !self.store.loading() { let _ = self.store.prune_favorites(); }
        self.sort();
        self.load_page_view();
        self.load_cover = matches!(self.view, View::Default | View::Folder);
        if std::mem::take(&mut self.start_later) && self.current.is_none() && self.view == View::Default { self.open_start(window, cx); }
        self.show_warnings(cx);
        cx.notify();
    }

    pub(crate) fn check_folders(&mut self, cx: &mut Context<Self>) {
        if self.store.file_task_busy() || self.store.loading() || self.tree_writes_pending() { return }
        self.store.follow();
        self.tops_moved(cx);
        let (lost, back) = self.store.check_presence();
        if lost.is_empty() && back.is_empty() { return }
        self.presence_changed(&lost, &back, cx);
        for peer in Self::other_workspaces(cx) { peer.update(cx, |w, cx| w.presence_changed(&lost, &[], cx)); }
    }

    fn presence_changed(&mut self, lost: &[String], back: &[String], cx: &mut Context<Self>) {
        let in_lost = |w: &Self, id: &Option<String>| id.as_deref().and_then(|id| w.store.top_of(id)).is_some_and(|k| lost.contains(&k));
        if !lost.is_empty() {
            if in_lost(self, &self.current) { self.current = None; self.editor = None; self.editor_sub = None; if self.view == View::Doc { self.view = View::Default; } }
            if in_lost(self, &self.folder_current) || self.folder_current.as_deref().and_then(crate::shared_store::top_of_row).is_some_and(|k| lost.iter().any(|l| l == k)) {
                self.folder_current = None;
                if self.view == View::Folder { self.view = View::Default; }
            }
            self.entries.set(self.store.listed_rows());
            self.sort();
            cx.defer(crate::settings::top_switched);
        }
        for k in back {
            if let Some(entries) = crate::loading::begin_added(&mut self.store, k, cx) { self.entries.set(entries); self.sort(); crate::entries::share_with_all(cx, self.entries.shared()); }
        }
        if !back.is_empty() { cx.defer(crate::settings::top_switched); }
        cx.notify();
    }

    pub(crate) fn relist(&mut self, keys: Vec<String>, cx: &mut Context<Self>) -> bool {
        if keys.is_empty() { return true }
        let Some(writers) = self.store.begin_relist(&keys) else { return false };
        let task = cx.background_executor().spawn(async move {
            writers.into_iter().map(|(k, n, mut w)| { let e = w.list(); (k, n, w, e) }).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |w, cx| {
                let _s = crate::devtools::span("relist-adopt");
                let entries = w.store.end_relist(done);
                if !w.store.loading() && !w.store.file_task_busy() { let _ = w.store.prune_favorites(); }
                if w.rename.is_some() || w.move_dlg.is_some() { return }
                w.entries.set(entries);
                w.sort();
                crate::entries::share_with_all(cx, w.entries.shared());
                cx.notify();
            });
        }).detach();
        true
    }

    pub(crate) fn still_loading(&mut self, cx: &mut Context<Self>) -> bool {
        if !crate::loading::active(cx) { return false }
        self.show_toast_kind(ToastKind::Info, crate::settings::tr("文档库还在载入，稍后再试", "The library is still loading; try again in a moment"), cx);
        true
    }

    pub(crate) fn sort(&mut self) {
        let _s = crate::devtools::span("sort");
        self.reapply_pending_tree_writes();
        let list = &self.entries;
        let mut at: Vec<u32> = (0..list.len() as u32).collect();
        at.sort_by(|&a, &b| crate::entries::newest_first(&list[a as usize], &list[b as usize]));
        if at.iter().enumerate().any(|(i, &j)| i as u32 != j) {
            let list = self.entries.edit();
            for start in 0..at.len() {
                let mut dest = start;
                loop {
                    let src = std::mem::replace(&mut at[dest], dest as u32) as usize;
                    if src == start { break }
                    list.swap(dest, src);
                    dest = src;
                }
            }
        }
        self.sync_note_rows();
        self.open_fresh_guides();
    }

    fn open_fresh_guides(&mut self) {
        let same = |a: &std::path::Path, b: &std::path::Path| a == b || std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(a, b)| a == b);
        for root in crate::guides::fresh() {
            let key = self.store.shown_tops().into_iter().find(|t| same(&t.2, &root)).map(|t| t.0);
            let parents: Vec<String> = key.map(|k| self.entries.iter().filter(|e| e.top == k).filter_map(|e| e.meta.parent.clone()).collect()).unwrap_or_default();
            if parents.is_empty() { crate::guides::keep_fresh(root); continue }
            self.expanded.extend(parents);
        }
    }

    pub fn query(&self, cx: &App) -> String {
        self.search.read(cx).text.trim().to_lowercase()
    }

    pub fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_in(id, crate::tabs::OpenIn::Here, window, cx);
    }

    pub(crate) fn open_beside(&mut self, id: &str, sidebar_keys: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open(id, window, cx);
        if sidebar_keys { window.focus(&self.focus, cx); }
    }

    pub(crate) fn sidebar_keys(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window)
            || (self.confirm_focus.contains_focused(window, cx) && matches!(&self.confirm_return, Some(Some(f)) if f.upgrade().is_some_and(|f| f == self.focus)))
    }

    fn download_then_open(&mut self, id: &str, path: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.downloading = Some(id.to_string());
        self.show_toast(crate::settings::tr("正在从 iCloud 下载…", "Downloading from iCloud…"), cx);
        let target = id.to_string();
        let read = cx.background_spawn(async move { std::fs::read(&path).map(|_| ()) });
        cx.spawn_in(window, async move |this, cx| {
            let r = read.await;
            let _ = this.update_in(cx, |w, window, cx| {
                if w.downloading.as_deref() != Some(target.as_str()) { return }
                w.downloading = None;
                match r {
                    Ok(()) if w.store.cloud_only(&target).is_none() => { w.entries.set(w.store.list()); w.sort(); w.open(&target, window, cx); }
                    Ok(()) => w.show_toast_kind(ToastKind::Error, crate::settings::tr("这篇文档仍在从 iCloud 下载", "This document is still downloading from iCloud"), cx),
                    Err(e) => w.show_toast_with(crate::design::Toast::new(ToastKind::Error, crate::settings::tr("从 iCloud 下载失败", "Downloading from iCloud failed")).description(e.to_string()), cx),
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn opening_placeholder(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.opening.as_deref()?;
        let title = self.entries.iter().find(|e| e.id == id).map(|e| e.title.to_string()).filter(|t| !t.is_empty()).unwrap_or_default();
        let g = crate::design::geo();
        let text = if title.is_empty() { crate::settings::tr("正在打开…", "Opening…").to_string() }
            else { format!("{} {title}…", crate::settings::tr("正在打开", "Opening")) };
        Some(div().absolute().inset_0().flex().items_center().justify_center()
            .text_size(px(g.text)).text_color(crate::design::color::muted_foreground()).child(text).into_any_element())
    }

    fn load_then_open(&mut self, id: &str, job: crate::store::MarkdownLoad, window: &mut Window, cx: &mut Context<Self>) {
        self.opening = Some(id.to_string());
        let target = id.to_string();
        let read = cx.background_spawn(async move { job.run() });
        cx.spawn_in(window, async move |this, cx| {
            let r = read.await;
            let _ = this.update_in(cx, |w, window, cx| {
                if w.opening.as_deref() != Some(target.as_str()) { return }
                if w.view != View::Doc { w.opening = None; cx.notify(); return }
                w.preloaded = Some((target.clone(), r));
                w.open(&target, window, cx);
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn library_event(&mut self, ev: &EditorEvent, cx: &mut Context<Self>) {
        match ev {
            EditorEvent::LibraryChanged => {
                self.entries.set(self.store.list());
                self.sort();
                self.sync_sub_pages(cx);
                self.trash = self.store.list_trash();
                self.sync_peers(cx, &self.entries.shared(), Some(&self.trash));
            }
            EditorEvent::NoteSaved(n) => {
                let enc = self.store.is_encrypted(&n.id);
                if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == n.id) {
                    (e.title, e.icon, e.body) = (
                        n.title.clone(),
                        n.icon.clone(),
                        if enc { std::sync::Arc::from("") } else { n.body.clone() },
                    );
                    e.meta = self.store.as_row(&n.id, n.meta.clone());
                }
                if !enc
                    && self.store.enclosing_vault(&n.id).is_none()
                    && let Some(top) = self.store.top_of(&n.id)
                {
                    let _ = self.store.update_favorite_meta(&top, &n.id, n.title.clone(), n.icon.clone());
                }
                self.sort();
            }
            _ => return,
        }
        cx.notify();
    }

    pub fn try_open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.open_in(id, crate::tabs::OpenIn::Here, window, cx)
    }

    pub(crate) fn try_open_in_place(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let _s = crate::devtools::span("try-open");
        if self.opening.as_deref().is_some_and(|o| o != id) { self.opening = None; self.preloaded = None; cx.notify(); }
        if self.history.is_some() { self.close_history(cx); }
        self.remember_scroll(cx);
        if let Some(note) = self.entries.iter().find(|e| e.id == id).and_then(|e| e.note.clone()) { return self.try_open_in_place(&note, window, cx); }
        if self.entries.iter().any(|e| e.id == id && e.meta.folder.is_some()) { return self.open_folder(id, window, cx); }
        if self.view != View::Doc {
            self.view = View::Doc;
            cx.notify();
        }
        if self.current.as_deref() == Some(id) && self.editor.is_some() && self.locked_screen.is_none() {
            return true;
        }
        let target = id.to_string();
        if (self.unsaved || self.awaits_tree_write(id)) && { let later = target.clone(); self.after_tree_writes(move |w, window, cx| w.open(&later, window, cx)) } { return false; }
        if !self.save_before(cx, move |w, window, cx| {
            w.open(&target, window, cx);
        }) {
            return false;
        }
        self.finish_save_job(cx);
        self.land_markdown_rest(cx);
        let table = |w: &Self, i: &str| w.entries.iter().any(|e| e.id == i && e.meta.kind == crate::store::DocKind::Table);
        if let Some(cur) = self.current.clone() && table(self, &cur) { let _ = self.store.snapshot_table(&cur, true); }
        if table(self, id) { let _ = self.store.snapshot_table(id, true); }
        if let Some(path) = self.store.cloud_only(id) {
            if self.downloading.as_deref() != Some(id) { self.download_then_open(id, path, window, cx); }
            return false;
        }
        self.downloading = None;
        let encrypted = self.store.is_encrypted(id);
        if encrypted && !self.store.is_unlocked(id) {
            self.show_locked_doc_screen(id, window, cx);
            return true;
        }
        let preloaded = self.preloaded.take().filter(|(i, _)| i == id).map(|(_, r)| r);
        if preloaded.is_none() && let Some(job) = self.store.markdown_load(id) {
            if self.opening.as_deref() != Some(id) { self.load_then_open(id, job, window, cx); }
            return false;
        }
        self.opening = None;
        let shared = cx.windows().into_iter().filter(|w| w.window_id() != window.window_handle().window_id()).filter_map(|w| w.downcast::<Workspace>())
            .any(|w| w.update(cx, |ws, _, _| ws.current.as_deref() == Some(id) || !ws.parked_editors(id).is_empty()).unwrap_or(false))
            || !self.parked_editors(id).is_empty()
            || !crate::table::note_editors(id, None).is_empty();
        let loaded = match preloaded {
            Some(r) => r.and_then(|read| self.store.finish_markdown_load_progressive(id, read, shared, false)),
            None => self.store.load_for_edit_with_gaps(id, shared).map(|(d, g)| (d, g, None)),
        };
        let (doc, md_gaps, md_rest) = match loaded {
            Ok(d) => d,
            Err(e) => {
                if e.downcast_ref::<fdl_core::doc_crypto::CryptoError>().is_some_and(|ce| matches!(ce, fdl_core::doc_crypto::CryptoError::Locked(_))) {
                    self.show_locked_doc_screen(id, window, cx);
                    return true;
                }
                if self.current.is_none() { self.view = View::Default; }
                self.show_toast_with(crate::design::Toast::new(ToastKind::Error, crate::settings::tr("打开文档失败", "Opening the document failed")).description(crate::settings::diagnostic(&e.to_string())), cx);
                cx.notify();
                return false;
            }
        };
        let first_blocks = doc.blocks.len();
        let locked = self.store.is_locked(id);
        let meta = self.entries.iter().find(|e| e.id == id).map(|e| e.meta.clone());
        let modified = meta.as_ref().map_or_else(crate::time::now, |m| m.modified);
        let width = meta.as_ref().and_then(|m| m.width);
        let pinned = crate::settings::outline_initial_pinned();
        let doc_path = self.store.file_path(id);
        let html_path = meta.as_ref().filter(|m| m.html()).and_then(|_| doc_path.clone());
        let embed_self_path = doc_path.clone();
        let doc_dir = doc_path.and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        let has_md_rest = md_rest.is_some();
        let board_file = meta.as_ref().is_some_and(|m| m.kind == crate::store::DocKind::Board);
        let table_file = meta.as_ref().is_some_and(|m| m.kind == crate::store::DocKind::Table || m.obsidian_base());
        let editor = cx.new(|cx| {
            let mut e = Editor::new(doc, modified, width, window, cx);
            e.cat_pinned = pinned && !board_file && !table_file;
            e.loading_more = has_md_rest;
            e.markdown = meta.as_ref().is_some_and(|m| m.markdown);
            e.core.markdown = e.markdown;
            e.board_file = board_file;
            e.doc_id = id.to_string();
            e.doc_dir = doc_dir;
            e.set_embed_self_path(embed_self_path);
            if e.markdown {
                e.tight_blocks = crate::editor::tight_markdown_blocks(&e.core.doc.blocks, &md_gaps);
            }
            e.table_file = table_file;
            e.html_file = html_path;
            e.locked = locked;
            if let Some(m) = &meta {
                e.created = m.created;
                e.info = m.info;
                if e.board_file || e.table_file {
                    if locked { e.set_read_only(true, cx); }
                } else {
                    e.set_read_only(m.reading || m.html() || locked, cx);
                }
            } else if locked {
                e.set_read_only(true, cx);
            }
            e
        });
        for pw in Self::other_workspaces(cx) {
            if pw.read(cx).markdown_rest.as_ref().is_some_and(|p| self.store.same_file(&p.id, id)) {
                pw.update(cx, |w, cx| w.land_markdown_rest(cx));
            }
        }
        if let Some(peer) = self.document_peers(id, window, cx).first() {
            let core = peer.read(cx).core.clone();
            editor.update(cx, |e, cx| e.receive_document(&core, cx));
        }
        let top = self.store.scroll_top(id);
        let caret = self.saved_caret(id);
        editor.update(cx, |e, _| { e.set_restore_top(top); if let Some(c) = caret { e.put_caret(c) } });
        self.editor_sub = Some(cx.subscribe_in(&editor, window, |this, ed, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::LibraryChanged | EditorEvent::NoteSaved(_) => this.library_event(ev, cx),
            EditorEvent::Catalogue(pinned) => {
                let doc_id = if this.editor.as_ref() == Some(ed) {
                    this.current.clone()
                } else {
                    let id = ed.read(cx).doc_id.clone();
                    (!id.is_empty()).then_some(id)
                };
                this.record_outline_pinned_for(doc_id.as_deref(), *pinned);
            }
            EditorEvent::ScrollSettled => {
                if this.editor.as_ref() == Some(ed) {
                    this.remember_scroll(cx);
                    this.note_place(cx);
                } else {
                    let (id, top) = {
                        let e = ed.read(cx);
                        (e.doc_id.clone(), e.scroll_top())
                    };
                    if !id.is_empty() {
                        this.store.remember_scroll(&id, top);
                        this.schedule_view_state(cx);
                    }
                }
            }
            _ if this.editor.as_ref() != Some(ed) => {}
            EditorEvent::Changed => {
                let rejected = this.editor.clone().is_some_and(|ed| ed.update(cx, |e, cx| e.reject_read_only_edit(cx)));
                if !rejected {
                    this.sync_document(window, cx);
                    this.schedule_save(window, cx);
                } else if let Some(id) = this.current.clone()
                    && let Some(by) = this.store.lock_of(&id)
                {
                    this.show_locked_refused(&id, &by, cx);
                }
            }
            EditorEvent::Mode(reading) => this.set_mode(*reading, window, cx),
            EditorEvent::Info(info) => this.set_info_row(*info),
            EditorEvent::Save => {
                if !this.flush(cx) { this.confirm = Some(Confirm::SaveFailed); cx.notify(); }
            }
            EditorEvent::Search(q) => {
                this.open_search(window, cx);
                this.search.update(cx, |s, cx| s.set_text(q, cx));
                this.search_sel = this.default_search_sel(cx);
            }
            EditorEvent::OpenRelative(url) => this.open_relative(url, window, cx),
            EditorEvent::OpenFile(path) => this.open_attachment(path, window, cx),
            EditorEvent::OpenPath(path) => this.open_local_path(path, "", window, cx),
            EditorEvent::FolderOps(dir, state, ops) => this.base_table_ops(dir, state, ops.clone(), window, cx),
            EditorEvent::FolderViews(dir, views) => this.base_table_views(dir, views),
            EditorEvent::OpenDoc(id) => this.open(id, window, cx),
            EditorEvent::OpenDocAt(id, ordinal) => this.open_at(id, *ordinal, window, cx),
            EditorEvent::HideRefs => this.ask_refs(false, cx),
            EditorEvent::FocusEscape => cx.defer_in(window, |w, window, cx| w.leave_focus(window, cx)),
            EditorEvent::HistoryEscape => {
                let this = cx.entity();
                cx.defer(move |cx| {
                    this.update(cx, |w, cx| w.close_history(cx));
                });
            }
            EditorEvent::Duplicate => {
                if let Some(id) = this.current.clone() {
                    this.duplicate_doc(&id, window, cx);
                }
            }
            EditorEvent::CloudPick(record, keep) => { let (r, k) = (record.clone(), *keep); cx.defer_in(window, move |w, _, cx| w.resolve_conflict(r, k, cx)); }
            EditorEvent::Leave | EditorEvent::Dismiss => cx.defer_in(window, |this, window, cx| { this.dismiss_active_view(window, cx); }),
            EditorEvent::OpenAiSettings => this.open_settings(crate::settings::Page::Agents, cx),
            EditorEvent::LockedEdit => {
                if let Some(id) = this.current.clone()
                    && let Some(by) = this.store.lock_of(&id)
                {
                    this.show_locked_refused(&id, &by, cx);
                }
            }
        }));
        if !self.search_open {
            { let f = editor.read(cx).focus.clone(); window.focus(&f, cx); }
        }
        editor.update(cx, |e, cx| { e.open_board_file(window, cx); e.open_table_file(window, cx); });
        if let Some((hit_id, (term, line, nth))) = self.pending_search_hit.take() {
            if hit_id == id {
                editor.update(cx, |e, cx| e.reveal_body_hit(&term, Some((&line, nth)), window, cx));
                self.update_sidebar_here();
                if md_rest.is_some() {
                    self.pending_search_hit = Some((hit_id, (term, line, nth)));
                }
            } else {
                self.pending_search_hit = Some((hit_id, (term, line, nth)));
            }
        }
        self.hold_visit(id);
        if let Some(m) = self.store.touch(id) && self.entries.iter().any(|e| e.id == id) {
            self.edit_rows_everywhere(cx, |rows| if let Some(e) = rows.iter_mut().find(|e| e.id == id) { e.meta.opened = m.opened; });
        }
        self.schedule_view_state(cx);
        if let Some(previous) = &self.current
            && previous != id
            && self.document_peers(previous, window, cx).is_empty()
        {
            self.store.forget_loaded(previous);
        }
        self.locked_screen = None;
        self.locked_screen_subs.clear();
        self.current_encrypted = Some((id.to_string(), encrypted));
        self.editor = Some(editor.clone());
        self.current = Some(id.to_string());
        if let Some(rest) = md_rest {
            self.start_markdown_rest(id.to_string(), editor, first_blocks, rest, window, cx);
        }
        crate::disk_watch::look_again();
        if self.store.set_active(id) { cx.defer(crate::settings::top_switched); }
        if let Some(e) = self.editor.clone() { e.update(cx, |e, cx| e.adopt_remote(cx)); }
        crate::quick_note::used(id, cx);
        self.nav.visit(id);
        self.sync_sub_pages(cx);
        self.status = SaveStatus::Idle;
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        self.mode_menu = false;
        cx.notify();
        true
    }

    pub fn new_doc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.creation_parent();
        self.create_doc(self.quick_markdown(parent.as_deref()), parent, window, cx);
    }

    fn new_quick_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = crate::settings::prefs();
        let now = crate::time::now();
        let top = self.store.quick_note_folder().map(|k| crate::shared_store::top_row(&k));
        let path: Vec<String> = p.quick_note_path.split(['/', '\\']).map(str::trim).filter(|s| !matches!(*s, "" | "." | "..")).map(|s| crate::time::expand_date(s, now)).collect();
        let parent = if path.is_empty() { top } else {
            self.store.folder_at(top.as_deref(), &path.iter().map(String::as_str).collect::<Vec<_>>()).unwrap_or_else(|e| {
                crate::logging::write(&format!("Could not make the quick note folder {}: {e:#}", p.quick_note_path));
                top
            })
        };
        let title = crate::time::expand_date(p.quick_note_name.trim(), now);
        self.create_titled(self.quick_markdown(parent.as_deref()), parent, title.clone(), window, cx);
        self.quick_made = self.current.clone().map(|id| (id, title));
    }

    fn prepare_window_close(&mut self, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording(cx);
        self.remember_scrolls(cx);
        self.flush_view_state();
        self.save_place(cx);
    }

    pub(crate) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::quick_note::persist(cx);
        self.prepare_window_close(cx);
        if self.save_all_before(window, cx, |w, window, cx| { w.drop_blank_quick_note(cx); w.forget_on_close(window, cx); window.remove_window() }) { self.drop_blank_quick_note(cx); self.forget_on_close(window, cx); window.remove_window(); }
    }

    fn forget_on_close(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.finish_save_job(cx);
        self.land_markdown_rest(cx);
        self.save_tabs();
        let parked = self.tabs.close();
        if !self.unsaved && let Some(id) = self.current.clone() && self.document_peers(&id, window, cx).is_empty() {
            self.store.forget_loaded(&id);
            if self.mdz.get(&id).is_some() {
                let _ = self.mdz.close_doc(&id);
                self.store.remove_local_entry(&id);
            }
        }
        for id in parked {
            if self.document_peers(&id, window, cx).is_empty() {
                self.store.forget_loaded(&id);
                if self.mdz.get(&id).is_some() {
                    let _ = self.mdz.close_doc(&id);
                    self.store.remove_local_entry(&id);
                }
            }
        }
    }

    fn drop_blank_quick_note(&mut self, cx: &mut Context<Self>) {
        if !crate::settings::prefs().quick_note_drop_empty { return }
        let Some((id, title)) = self.quick_made.take() else { return };
        let Some(ed) = self.editor.clone().filter(|_| self.current.as_ref() == Some(&id)) else { return };
        let mut doc = ed.read(cx).core.committed_doc().into_owned();
        if doc.title.text == title { doc.title = Default::default(); }
        if !doc.is_blank() { return }
        match self.store.delete(&id) {
            Ok(()) => { self.editor = None; self.current = None; }
            Err(e) => crate::logging::write(&format!("Could not remove the empty quick note: {e:#}")),
        }
    }

    pub fn ask_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        let row = self.row_of(id);
        if let Some(by) = self.store.lock_of(&row) {
            self.show_locked_refused(&row, &by, cx);
            return;
        }
        if let Err(e) = self.store.ensure_none_locked_in(&row)
            && self.handle_lock_error(&e, &row, true, cx)
        {
            return;
        }
        self.confirm = Some(Confirm::Delete { ids: vec![row], batch: false });
        cx.notify();
    }

    pub fn delete_docs(&mut self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) {
        if self.store.file_task_busy() || self.file_history.busy { return; }
        let later = ids.to_vec();
        if self.after_tree_writes(move |w, window, cx| w.delete_docs(&later, window, cx)) { return; }
        let ids: Vec<String> = ids.iter().filter(|id| crate::shared_store::top_of_row(id).is_none()).cloned().collect();
        let ids = &ids[..];
        let tree = crate::tree::Tree::new(&self.entries);
        let mut all: Vec<(String, Option<String>)> = vec![];
        for id in &tree.outermost(ids) {
            for d in tree.subtree(id) {
                if !all.iter().any(|(x, _)| *x == d) {
                    let root = (d != *id).then(|| id.clone());
                    all.push((d, root));
                }
            }
        }
        let groups = all;
        let all: Vec<String> = groups.iter().map(|(d, _)| d.clone()).collect();
        let dirs: Vec<std::path::PathBuf> = all.iter().filter(|id| self.entries.iter().any(|e| e.id == **id && e.meta.folder.is_some())).filter_map(|id| self.store.folder_dir(Some(id))).collect();
        let inner: Vec<String> = self.store.tops_within(&dirs).into_iter().map(|(k, _)| k).collect();
        let going = |ws: &Workspace, id: &String| all.contains(id) || ws.store.top_of(id).is_some_and(|k| inner.contains(&k)) || all.iter().any(|a| ws.store.same_file(a, id));
        for handle in cx.windows().into_iter().filter(|w| w.window_id() != window.window_handle().window_id()) {
            if let Some(handle) = handle.downcast::<Workspace>()
                && handle.update(cx, |ws, _, _| {
                    ws.current.as_ref().is_some_and(|id| going(ws, id))
                        || ws.tabs.parked_pages().iter().any(|id| going(ws, id))
                        || all.iter().any(|id| !ws.parked_editors(id).is_empty())
                }).unwrap_or(false)
            {
                self.show_toast_kind(ToastKind::Error, crate::settings::text("请先关闭正在编辑这些文档的其他窗口，再删除"), cx);
                return;
            }
        }
        let back_to = self.current.as_ref().filter(|c| going(self, c)).map(|c| self.row_of(c))
            .and_then(|r| self.entries.iter().find(|e| e.id == r).and_then(|e| e.meta.parent.clone()).or_else(|| self.store.top_of(&r).map(|k| crate::shared_store::top_row(&k))));
        let folder_back = self.folder_current.as_ref().filter(|f| going(self, f)).and_then(|f| {
            let mut up = self.entries.iter().find(|e| e.id == *f).and_then(|e| e.meta.parent.clone());
            while let Some(p) = up.clone().filter(|p| going(self, p)) { up = self.entries.iter().find(|e| e.id == p).and_then(|e| e.meta.parent.clone()) }
            up.or_else(|| self.store.top_of(f).map(|k| crate::shared_store::top_row(&k)))
        });
        if self.current.as_ref().is_some_and(|c| going(self, c)) {
            let retry = ids.to_vec();
            if !self.save_before(cx, move |w, window, cx| w.delete_docs(&retry, window, cx)) {
                return;
            }
        }
        let parked_going: Vec<(usize, usize)> = self.tabs.panes.iter().enumerate()
            .flat_map(|(pi, p)| p.tabs.iter().enumerate().map(move |(ti, t)| (pi, ti, t)))
            .filter(|(_, _, t)| t.state.as_ref().and_then(|s| s.current.as_ref()).is_some_and(|c| going(self, c)))
            .map(|(pi, ti, _)| (pi, ti))
            .collect();
        for (pi, ti) in parked_going {
            if !self.flush_parked_tab(pi, ti, cx) {
                let tab = self.tabs.panes[pi].tabs[ti].id;
                let retry = ids.to_vec();
                if self.activate_tab(tab, window, cx) {
                    self.save_before(cx, move |w, window, cx| w.delete_docs(&retry, window, cx));
                }
                return;
            }
        }
        let Some(task_guard) = self.store.begin_file_task() else { return };
        let taken = if inner.is_empty() { vec![] } else { self.store.take_tops_within(&dirs) };
        if !taken.is_empty() {
            self.clear_folder_tabs(&inner, cx);
            if self.current.as_ref().is_some_and(|c| self.store.top_of(c).is_none()) { self.save_task = None; self.unsaved = false; self.current = None; self.editor = None; self.editor_sub = None; }
            self.tops_changed(cx);
        }
        let mut writers: Vec<(String, crate::store::Store, Vec<(String, Option<String>)>)> = vec![];
        for g in groups {
            let Some(key) = self.store.top_of(&g.0) else { continue };
            match writers.iter_mut().find(|(k, _, _)| *k == key) {
                Some((_, _, v)) => v.push(g),
                None => if let Some(w) = self.store.top_writer(&key) { writers.push((key, w, vec![g])); },
            }
        }
        let task = cx.background_executor().spawn(async move {
            let (mut done, mut listed) = (DeletedDocs { deleted: vec![], errors: vec![], changes: vec![] }, vec![]);
            for (key, mut writer, groups) in writers {
                let journal = writer.track_file_changes();
                let (deleted, result) = writer.delete_many(&groups);
                done.deleted.extend(deleted);
                done.errors.extend(result.err().map(|e| match fdl_core::lock::LockedError::from_anyhow(&e) {
                    Some(le) => crate::lock_ui::describe_locked_error(le),
                    None => crate::localized_format!("删除失败：{}", "Could not delete document: {}", crate::settings::diagnostic(&e.to_string())),
                }));
                let warnings = writer.take_warnings();
                listed.push(ListedDocs { root: key, entries: writer.list().into(), trash: writer.list_trash(), warnings });
                done.changes.extend(journal.take());
            }
            (done, listed)
        });
        let all: std::collections::HashSet<String> = all.into_iter().collect();
        self.entries.edit().retain(|e| !all.contains(&e.id));
        self.batch = None;
        self.row_menu = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (done, lists) = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                let mut listed = ListedDocs { root: String::new(), entries: w.entries.shared(), trash: w.trash.clone(), warnings: vec![] };
                for l in lists {
                    listed.entries = w.store.merge_entries(&l.root, std::sync::Arc::unwrap_or_clone(l.entries));
                    listed.trash = w.store.merge_trash(&l.root, l.trash);
                    listed.warnings.extend(l.warnings);
                }
                for d in &done.deleted { let _ = w.mdz.close_doc(d); }
                if w.current.as_ref().is_some_and(|c| done.deleted.contains(c)) {
                    w.save_task = None;
                    w.unsaved = false;
                    w.current = None;
                    w.editor = None;
                    w.editor_sub = None;
                    w.locked_screen = None;
                    w.locked_screen_subs.clear();
                    w.current_encrypted = None;
                }
                w.clear_deleted_tabs(&done.deleted);
                for peer in Self::other_workspaces(cx) { peer.update(cx, |pw, _| pw.clear_deleted_tabs(&done.deleted)); }
                let _ = w.store.remove_favorites(&done.deleted);
                w.sync_peers(cx, &listed.entries, Some(&listed.trash));
                w.entries.set(listed.entries); w.trash = listed.trash;
                let mut back_to = back_to;
                if w.folder_current.as_ref().is_some_and(|id| done.deleted.contains(id)) {
                    w.folder_current = None;
                    if w.view == View::Folder { w.view = View::Default; back_to = folder_back.or(back_to); }
                }
                w.row_menu = None;
                let folder_left = back_to.filter(|f| matches!(w.view, View::Doc | View::Default) && (w.entries.iter().any(|e| e.id == *f) || crate::shared_store::top_of_row(f).is_some_and(|k| w.store.top_path(k).is_some())));
                if w.current.is_none() && let Some(f) = folder_left { drop(task_guard); w.open_folder(&f, window, cx); }
                else if w.current.is_none() && w.view == View::Doc {
                    w.view = View::Default;
                    window.focus(&w.focus, cx);
                }
                let token = w.remember_file_changes(done.changes, crate::settings::tr("删除", "Delete"));
                let (stayed, taken): (Vec<_>, Vec<_>) = taken.into_iter().partition(|t| fdl_core::vfs::PathExt::fs_is_dir(t.path.as_path()));
                if !stayed.is_empty() { w.store.put_back(stayed); w.tops_changed(cx); }
                if !taken.is_empty() { w.file_change_took_tops(token, taken); }
                w.sync_sub_pages(cx);
                let mut errors = done.errors;
                errors.extend(listed.warnings.iter().map(|s| crate::settings::diagnostic(s)));
                if errors.is_empty() { w.show_toast(crate::settings::text("删除成功"), cx); }
                else {
                    let msg = errors.join("；");
                    w.show_toast_kind(ToastKind::Error, &msg, cx);
                    w.status = SaveStatus::Failed(msg);
                }
                cx.notify();
            });
        }).detach();
    }

    pub fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut on = false;
        let key = fdl_core::pins::top_key(&fdl_core::pins::sorted(self.entries.iter()));
        if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
            e.meta.pinned = !e.meta.pinned;
            on = e.meta.pinned;
            e.meta.pin_order = on.then_some(key);
            let _ = self.store.set_pin(id, on.then(|| e.meta.pin_order.clone()));
        }
        self.sort();
        self.row_menu = None;
        self.show_toast(if on { crate::settings::text("已添加到“置顶”") } else { crate::settings::text("已从“置顶”移除") }, cx);
        cx.notify();
    }

    pub fn toggle_folder_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut on = false;
        if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
            e.meta.folder_pinned = !e.meta.folder_pinned;
            on = e.meta.folder_pinned;
            let _ = self.store.set_folder_pinned(id, on);
        }
        self.sort();
        self.row_menu = None;
        self.show_toast(if on { crate::settings::tr("已在文件夹内置顶", "Pinned in its folder") } else { crate::settings::tr("已取消在文件夹内置顶", "Unpinned in its folder") }, cx);
        cx.notify();
    }

    pub(crate) fn finish_active_board_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.clone() {
            ed.update(cx, |e, cx| {
                if let Some(bv) = e.board_view() {
                    bv.update(cx, |v, cx| v.finish_pending(window, cx));
                }
            });
        }
    }

    pub(crate) fn clear_active_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_save_job(cx);
        self.land_markdown_rest(cx);
        self.finish_active_board_pending(window, cx);
        if let Some(cur) = self.current.clone()
            && self.entries.iter().any(|e| e.id == cur && e.meta.kind == crate::store::DocKind::Table)
        {
            let _ = self.store.snapshot_table(&cur, true);
        }
        self.cancel_shortcut_recording(cx);
        if self.view == View::Settings {
            crate::editor::text::sync_emoji_style();
        }
        if self.history.is_some() { self.close_history(cx); }
        self.remember_scroll(cx);
        if self.focus_mode.on() { self.leave_focus(window, cx); }
        self.opening = None;
        self.downloading = None;
        self.preloaded = None;
        self.tab_pending = None;
        if let Some(previous) = self.current.take() && self.document_peers(&previous, window, cx).is_empty() {
            self.store.forget_loaded(&previous);
            if self.mdz.get(&previous).is_some() {
                let _ = self.mdz.close_doc(&previous);
                if self.store.remove_local_entry(&previous) {
                    self.entries.set(self.store.list());
                    self.sort();
                }
            }
        }
        self.editor = None;
        self.editor_sub = None;
        self.locked_screen = None;
        self.locked_screen_subs.clear();
        self.current_encrypted = None;
        self.conflicts_for = None;
        self.folder_current = None;
        self.view = View::Default;
        self.status = SaveStatus::Idle;
        self.unsaved = false;
        self.dirty_since = None;
        self.save_task = None;
        self.shortcuts = false;
        self.search_open = false;
        self.search_cache.borrow_mut().menu = None;
        self.row_menu = None;
        self.create_menu = None;
        self.crumb_menu = None;
        self.tabs.menu = None;
        self.folder_drag.fav_menu = None;
        self.folder_drag.space_switcher = None;
        self.folder_drag.space_editor = None;
        self.doc_menu = false;
        self.doc_sub = None;
        self.mode_menu = false;
        self.doc_info = None;
        self.folder_page.view_menu = false;
        self.folder_page.sort_sub = false;
        self.trash_menu = None;
        self.trash_days_menu = false;
        self.theme_menu = None;
        self.lang_menu = None;
        self.pref_menu = None;
        self.close_font_menu(cx);
        self.tree_cursor = None;
        window.focus(&self.focus, cx);
        self.tabs_changed(cx);
        cx.notify();
    }

    pub(crate) fn dismiss_active_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.view == View::Default
            && self.current.is_none()
            && self.folder_current.is_none()
            && self.opening.is_none()
            && self.downloading.is_none()
        {
            return false;
        }
        self.finish_active_board_pending(window, cx);
        if !self.save_before(cx, |w, window, cx| { w.dismiss_active_view(window, cx); }) {
            return false;
        }
        self.clear_active_pane(window, cx);
        if let Some((_, key, _, _)) = self.resolved_active_space() {
            let _ = self.store.set_space_last_doc(&key, None);
        }
        true
    }

    fn has_unfocused_popover(&self, window: &Window) -> bool {
        if crate::design::menu_has_focus(window) {
            return false;
        }
        self.doc_menu
            || self.mode_menu
            || self.crumb_menu.is_some()
            || self.tabs.menu.is_some()
            || self.folder_drag.fav_menu.is_some()
            || self.folder_drag.space_switcher.is_some()
            || self.folder_page.view_menu
            || self.trash_menu.is_some()
            || self.trash_days_menu
            || self.font_menu.is_some()
    }

    fn close_unfocused_popovers(&mut self, cx: &mut Context<Self>) -> bool {
        let had = self.doc_menu
            || self.mode_menu
            || self.crumb_menu.is_some()
            || self.tabs.menu.is_some()
            || self.folder_drag.fav_menu.is_some()
            || self.folder_drag.space_switcher.is_some()
            || self.folder_page.view_menu
            || self.trash_menu.is_some()
            || self.trash_days_menu
            || self.font_menu.is_some();
        if !had {
            return false;
        }
        self.doc_menu = false;
        self.doc_sub = None;
        self.mode_menu = false;
        self.crumb_menu = None;
        self.tabs.menu = None;
        self.folder_drag.fav_menu = None;
        self.folder_drag.space_switcher = None;
        self.folder_page.view_menu = false;
        self.folder_page.sort_sub = false;
        self.trash_menu = None;
        self.trash_days_menu = false;
        self.close_font_menu(cx);
        cx.notify();
        true
    }

    fn escape_capture_state(&self, include_top: bool, window: &Window, cx: &App) -> WorkspaceEscapeCapture {
        let dialog_focused = self.dialog_focus.handle.contains_focused(window, cx);
        let in_page_view = self.editor.as_ref().is_some_and(|e| {
            let e = e.read(cx);
            page_view_holds_escape(e.holds_focus(window, cx), e.board_open(), e.table_block_open())
        });
        let list_menu = (self.create_menu.is_some() && !self.create_nav.is_focused(window))
            || (self.row_menu.is_some() && !crate::design::menu_has_focus(window));
        WorkspaceEscapeCapture {
            preview: include_top && self.preview.is_some(),
            version_rename: include_top && self.version_rename.is_some(),
            history: include_top && self.history.is_some(),
            card_drag: include_top && self.has_card_drag(),
            folder_drag: include_top && (self.folder_drag.active.is_some() || self.folder_drag.pins.active.is_some()),
            confirm: self.confirm.is_some(),
            web_clipper: self.web_clipper.is_some(),
            modal_dialog: self.export_md.is_some()
                || self.import_apps.is_some()
                || self.vault_switch.is_some()
                || self.app_import.is_some()
                || self.local_backup_mgr.is_some()
                || self.avatar_crop.is_some()
                || self.crypto_dialog.is_some()
                || self.mdz_conflict.is_some()
                || crate::cloud::ui::storage::folder_browser_open(cx),
            e2ee_recover: self.e2ee_recover.is_some(),
            move_dlg: self.move_dlg.is_some(),
            search_open: self.search_open,
            rename: self.rename.is_some(),
            unfocused_dialog: !dialog_focused
                && (self.doc_info.is_some() || self.comments_page.is_some() || self.assets_page.is_some()),
            space_editor: self.folder_drag.space_editor.is_some(),
            cloud_pop: self.cloud_pop.is_some(),
            list_menu,
            unfocused_popover: self.has_unfocused_popover(window),
            shortcuts: self.shortcuts,
            batch: self.batch.is_some(),
            focus_mode_outside_page: self.focus_mode.on() && !in_page_view,
        }
    }

    fn handle_escape_capture(&mut self, include_top: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match resolve_workspace_escape_capture(self.escape_capture_state(include_top, window, cx)) {
            WorkspaceEscapeAction::None => false,
            WorkspaceEscapeAction::ExitPreview => { self.exit_preview(cx); true }
            WorkspaceEscapeAction::CancelVersionRename => { self.finish_version_rename(false, window, cx); true }
            WorkspaceEscapeAction::CloseHistory => { self.close_history(cx); true }
            WorkspaceEscapeAction::CancelCardDrag => { self.cancel_card_drag(cx); true }
            WorkspaceEscapeAction::CancelFolderDrag => { self.end_folder_drag(true, cx); true }
            WorkspaceEscapeAction::CancelConfirm => {
                self.confirm = None;
                self.after_save = None;
                self.recover_clipper_after_save_cancel();
                cx.notify();
                true
            }
            WorkspaceEscapeAction::WebClipper => { self.web_clipper_escape(cx); true }
            WorkspaceEscapeAction::CloseModal => {
                if self.crypto_dialog.is_some() {
                    self.close_crypto_dialog(window, cx);
                    return true;
                }
                if self.mdz_conflict.is_some() {
                    self.mdz_conflict = None;
                    cx.notify();
                    return true;
                }
                if self.local_backup_mgr.is_some() {
                    self.close_local_backup_manager_escape(cx);
                    return true;
                }
                if crate::cloud::ui::storage::folder_browser_open(cx) {
                    crate::cloud::ui::storage::dismiss_folder_browser_escape(cx);
                    cx.notify();
                    return true;
                }
                self.export_md = None;
                self.import_apps = None;
                self.vault_switch = None;
                self.app_import = None;
                self.avatar_crop = None;
                cx.notify();
                true
            }
            WorkspaceEscapeAction::CloseE2eeRecover => { self.close_e2ee_form(window, cx); true }
            WorkspaceEscapeAction::CloseMoveDialog => { self.close_move(window, cx); true }
            WorkspaceEscapeAction::CloseSearch => { self.close_search(window, cx); true }
            WorkspaceEscapeAction::CancelRename => { self.finish_rename(false, window, cx); true }
            WorkspaceEscapeAction::CloseUnfocusedDialog => {
                self.doc_info = None;
                if self.comments_page.is_some() { self.close_comments_page(cx); }
                if self.assets_page.is_some() { self.close_assets_page(cx); }
                cx.notify();
                true
            }
            WorkspaceEscapeAction::CloseSpaceEditor => {
                self.folder_drag.space_editor = None;
                cx.notify();
                true
            }
            WorkspaceEscapeAction::CloseCloudPop => {
                self.cloud_pop = None;
                cx.notify();
                true
            }
            WorkspaceEscapeAction::CloseListMenus => self.close_list_menus(window, cx),
            WorkspaceEscapeAction::ClosePopovers => self.close_unfocused_popovers(cx),
            WorkspaceEscapeAction::CloseShortcuts => {
                self.shortcuts = false;
                cx.notify();
                true
            }
            WorkspaceEscapeAction::ClearBatch => {
                self.batch = None;
                self.batch_top = None;
                cx.notify();
                true
            }
            WorkspaceEscapeAction::LeaveFocus => { self.leave_focus(window, cx); true }
            WorkspaceEscapeAction::CloseSettings | WorkspaceEscapeAction::DismissView => false,
        }
    }

    fn handle_escape_bubble(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let has_remaining_overlay = self.doc_info.is_some()
            || self.comments_page.is_some()
            || self.assets_page.is_some()
            || self.history.is_some()
            || self.row_menu.is_some()
            || self.create_menu.is_some()
            || self.cloud_pop.is_some()
            || self.folder_drag.space_editor.is_some()
            || self.doc_menu
            || self.mode_menu
            || self.crumb_menu.is_some()
            || self.tabs.menu.is_some()
            || self.folder_drag.fav_menu.is_some()
            || self.folder_drag.space_switcher.is_some()
            || self.folder_page.view_menu
            || self.trash_menu.is_some()
            || self.trash_days_menu
            || self.font_menu.is_some()
            || self.shortcuts
            || self.batch.is_some();
        if has_remaining_overlay {
            if self.doc_info.is_some() { self.doc_info = None; }
            if self.comments_page.is_some() { self.close_comments_page(cx); }
            if self.assets_page.is_some() { self.close_assets_page(cx); }
            if self.history.is_some() { self.close_history(cx); }
            self.row_menu = None;
            self.create_menu = None;
            self.cloud_pop = None;
            self.folder_drag.space_editor = None;
            self.close_unfocused_popovers(cx);
            self.shortcuts = false;
            self.batch = None;
            self.batch_top = None;
            cx.notify();
            return true;
        }
        let settings_filter_focused = self.settings_filter.read(cx).is_focused(window);
        let has_active_content = matches!(self.view, View::Doc | View::Folder)
            && (self.current.is_some() || self.folder_current.is_some() || self.opening.is_some() || self.downloading.is_some());
        match resolve_workspace_escape_bubble(WorkspaceEscapeBubble {
            view: self.view,
            settings_filter_focused,
            focus_mode: self.focus_mode.on(),
            has_active_content,
        }) {
            WorkspaceEscapeAction::CloseSettings => {
                self.close_settings(cx);
                true
            }
            WorkspaceEscapeAction::LeaveFocus => {
                self.leave_focus(window, cx);
                true
            }
            WorkspaceEscapeAction::DismissView => {
                if self.view == View::Doc
                    && self.editor.clone().is_some_and(|ed| ed.update(cx, |e, cx| e.dismiss_transient(window, cx)))
                {
                    return true;
                }
                if self.view == View::Folder && self.dismiss_folder_table_transient(window, cx) {
                    return true;
                }
                self.dismiss_active_view(window, cx)
            }
            _ => false,
        }
    }

    pub fn show_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording(cx);
        self.close_history(cx);
        if view != View::Doc { self.remember_scroll(cx) }
        if matches!(view, View::Settings | View::Trash) && !matches!(self.view, View::Settings | View::Trash) { self.settings_from = self.view; }
        if self.view == View::Settings && view != View::Settings { crate::editor::text::sync_emoji_style(); }
        if view == View::Trash {
            self.trash = self.store.list_trash();
        }
        self.view = view;
        self.row_menu = None;
        self.folder_drag.fav_menu = None;
        self.folder_drag.space_switcher = None;
        self.folder_drag.space_editor = None;
        self.trash_menu = None;
        self.trash_days_menu = false;
        self.theme_menu = None;
        self.lang_menu = None;
        self.pref_menu = None;
        self.close_font_menu(cx);
        cx.notify();
    }

    pub fn show_toast(&mut self, msg: &str, cx: &mut Context<Self>) {
        self.show_toast_kind(ToastKind::Success, msg, cx);
    }

    pub fn show_toast_kind(&mut self, kind: ToastKind, msg: &str, cx: &mut Context<Self>) {
        self.show_toast_with(crate::design::Toast::new(kind, msg.to_string()), cx);
    }

    pub fn dismiss_progress(&mut self, title: &str, cx: &mut Context<Self>) {
        crate::design::toast::dismiss_where(self.window, |tone, t| tone == ToastKind::Info && t == title, cx);
    }

    pub fn show_toast_with(&mut self, t: crate::design::Toast, cx: &mut Context<Self>) {
        crate::design::toast::show(self.window, t, cx);
    }

    pub fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if crate::shared_store::top_of_row(id).is_some_and(|k| !self.store.can_rename_folder_top(k)) { return; }
        if let Some(by) = self.store.lock_of(id) {
            self.show_locked_refused(id, &by, cx);
            return;
        }
        let Some(title) = self.entries.iter().find(|e| e.id == id).map(|e| e.title.trim().to_string()) else { return };
        let field = cx.new(|cx| {
            let mut f = TextField::new(crate::model::UNTITLED, cx);
            f.set_text(&title, cx);
            f.select_all_text(cx);
            f
        });
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        let subs = vec![
            cx.subscribe_in(&field, window, |w, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Submit => w.finish_rename(true, window, cx),
                TextFieldEvent::Cancel => w.finish_rename(false, window, cx),
                _ => {}
            }),
            cx.on_blur(&focus, window, |w, window, cx| w.finish_rename(true, window, cx)),
        ];
        self.rename = Some(Rename { id: id.to_string(), field, _subs: subs });
        self.sidebar_open = true;
        self.reveal_and_scroll_in_tree(id, window, cx);
        self.row_menu = None;
        cx.notify();
    }

    fn finish_rename(&mut self, commit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.rename.take() else { return };
        let refocus = r.field.read(cx).is_focused(window);
        let title = r.field.read(cx).text.trim().to_string();
        let old = self.entries.iter().find(|e| e.id == r.id).map(|e| e.title.trim().to_string());
        if let Some(key) = crate::shared_store::top_of_row(&r.id) {
            if commit && old.is_some_and(|o| o != title) { self.rename_folder_top(key, &title, window, cx); }
            cx.notify();
            return;
        }
        let row = r.id.clone();
        let r = Rename { id: self.note_or(&r.id), ..r };
        if commit && old.is_some_and(|o| o != title) {
            if let Some(peer) = self.document_peers(&r.id, window, cx).first() {
                peer.update(cx, |e, cx| e.set_title(&title, cx));
            } else {
                if self.current.as_deref() == Some(r.id.as_str()) && !self.flush(cx) { return; }
                self.rename_ahead(&row, &r.id, &title, cx);
            }
        }
        if refocus { window.focus(&self.focus, cx); }
        self.sync_sub_pages(cx);
        cx.notify();
    }

    fn board_drawer_peers(&self, id: &str, cx: &App) -> Vec<Entity<Editor>> {
        let mut out = vec![];
        if let Some(bv) = self.editor.as_ref().and_then(|e| e.read(cx).board_view())
            && let Some(ed) = bv.read(cx).drawer_editor_for(id, &self.store)
        {
            out.push(ed);
        }
        for st in self.tabs.panes.iter().flat_map(|p| &p.tabs).filter_map(|t| t.state.as_ref()) {
            if let Some(bv) = st.editor.as_ref().and_then(|e| e.read(cx).board_view())
                && let Some(ed) = bv.read(cx).drawer_editor_for(id, &self.store)
            {
                out.push(ed);
            }
        }
        out
    }

    pub(crate) fn document_peers(&self, id: &str, window: &Window, cx: &mut Context<Self>) -> Vec<Entity<Editor>> {
        let own_board = self.board_drawer_peers(id, cx);
        cx.windows().into_iter().filter(|w| w.window_id() != window.window_handle().window_id())
            .filter_map(|w| w.downcast::<Workspace>())
            .filter_map(|w| w.update(cx, |ws, _, cx| {
                let front = ws.current.as_deref().is_some_and(|c| ws.preview.is_none() && ws.store.same_file(c, id)).then(|| ws.editor.clone()).flatten();
                Some(front.into_iter().chain(ws.parked_editors(id)).chain(ws.board_drawer_peers(id, cx)).collect::<Vec<_>>())
            }).ok().flatten())
            .flatten()
            .chain(self.parked_editors(id))
            .chain(own_board)
            .chain(crate::table::note_editors(id, None)).collect()
    }

    pub(crate) fn showing(id: &str, cx: &mut App) -> Vec<(Entity<Self>, Entity<Editor>)> {
        cx.windows().into_iter().filter_map(|h| h.downcast::<Workspace>()).filter_map(|h| h.update(cx, |ws, _, cx| {
            let ed = ws.editor.clone().filter(|_| ws.preview.is_none() && ws.current.as_deref().is_some_and(|c| ws.store.same_file(c, id)))?;
            Some((cx.entity(), ed))
        }).ok().flatten()).collect()
    }

    pub(crate) fn open_editor_for(id: &str, cx: &mut App) -> Option<Entity<Editor>> {
        if let Some((_, ed)) = Self::showing(id, cx).into_iter().next() {
            return Some(ed);
        }
        for h in cx.windows().into_iter().filter_map(|h| h.downcast::<Workspace>()) {
            if let Ok(Some(ed)) = h.update(cx, |ws, _, _| ws.parked_editors(id).into_iter().next()) {
                return Some(ed);
            }
        }
        None
    }

    pub(crate) fn mark_note_saved(id: &str, modified: u64, cx: &mut App) {
        let id = id.to_string();
        cx.defer(move |cx| {
            for h in cx.windows().into_iter().filter_map(|h| h.downcast::<Workspace>()) {
                let _ = h.update(cx, |ws, _, cx| {
                    let twins = ws.store.twin_ids(&id);
                    if ws.current.as_deref().is_some_and(|c| ws.store.same_file(c, &id)) && ws.preview.is_none() {
                        ws.unsaved = false;
                        ws.dirty_since = None;
                        ws.save_task = None;
                        ws.status = SaveStatus::Saved;
                        if let Some(ed) = &ws.editor {
                            ed.update(cx, |e, cx| { e.modified = modified; cx.notify(); });
                        }
                    }
                    ws.parked_unsaved(&id, &twins, false);
                    cx.notify();
                });
            }
        });
    }

    pub(crate) fn mirror_note(id: &str, core: &crate::editor::core::Core, cx: &mut App) {
        let id = id.to_string();
        let core = core.clone();
        cx.defer(move |cx| {
            for h in cx.windows().into_iter().filter_map(|h| h.downcast::<Workspace>()) {
                let parked = h.update(cx, |ws, _, _| { ws.parked_unsaved(&id, &[], true); ws.parked_editors(&id) }).unwrap_or_default();
                for ed in parked { ed.update(cx, |e, cx| e.receive_document(&core, cx)); }
            }
            for (ws, ed) in Self::showing(&id, cx) {
                ed.update(cx, |e, cx| e.receive_document(&core, cx));
                ws.update(cx, |ws, cx| {
                    let doc = core.committed_doc();
                    for entry in ws.entries.edit().iter_mut().filter(|e| e.id == id) { entry.title = doc.title.text.clone(); entry.icon = doc.icon.clone(); }
                    ws.unsaved = true;
                    cx.notify();
                });
            }
        });
    }

    pub(crate) fn record_outline_pinned(&mut self, pinned: bool) {
        let id = self.current.clone();
        self.record_outline_pinned_for(id.as_deref(), pinned);
    }

    fn record_outline_pinned_for(&mut self, doc_id: Option<&str>, pinned: bool) {
        crate::settings::remember_outline_open(pinned);
        if let Some(id) = doc_id {
            if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
                e.meta.catalogue_closed = !pinned;
            }
            let _ = self.store.set_catalogue(id, pinned);
        }
    }

    pub(crate) fn remember_scroll(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(editor)) = (self.current.clone(), self.editor.clone()) else { return };
        let top = editor.read(cx).scroll_top();
        self.store.remember_scroll(&id, top);
        self.schedule_view_state(cx);
    }

    fn remember_scrolls(&mut self, cx: &mut Context<Self>) {
        for (id, ed) in self.parked_pages_open() { self.store.remember_scroll(&id, ed.read(cx).scroll_top()); }
        self.remember_scroll(cx);
    }

    pub(crate) fn schedule_view_state(&mut self, cx: &mut Context<Self>) {
        self.view_state_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let _ = this.update(cx, |w, _| w.flush_view_state());
        }));
    }

    pub(crate) fn flush_view_state(&mut self) {
        self.view_state_task = None;
        if let Err(e) = self.store.flush_view_state() { crate::logging::write(&format!("Could not save the reading position: {e:#}")); }
    }

    pub(crate) fn sync_document(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.preview.is_some() { return }
        let (Some(id), Some(editor)) = (self.current.clone(), self.editor.clone()) else { return };
        let peers = self.document_peers(&id, window, cx);
        if peers.is_empty() { return; }
        let core = editor.read(cx).core.clone();
        let twins = self.store.twin_ids(&id);
        for peer in peers { peer.update(cx, |e, cx| e.receive_document(&core, cx)); }
        for handle in cx.windows().into_iter().filter(|w| w.window_id() != window.window_handle().window_id()).filter_map(|w| w.downcast::<Workspace>()) {
            let _ = handle.update(cx, |ws, _, cx| {
                let doc = core.committed_doc();
                for entry in ws.entries.edit().iter_mut().filter(|e| e.id == id || twins.contains(&e.id)) {
                    entry.title = doc.title.text.clone();
                    entry.icon = doc.icon.clone();
                }
                if ws.current.as_ref().is_some_and(|c| *c == id || twins.contains(c)) { ws.unsaved = true; }
                ws.parked_unsaved(&id, &twins, true);
                cx.notify();
            });
        }
        self.parked_unsaved(&id, &twins, true);
    }

    pub(crate) fn schedule_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.is_some() { return }
        let was_saving = self.status == SaveStatus::Saving;
        self.status = SaveStatus::Saving;
        if !self.unsaved || self.dirty_since.is_none() {
            self.dirty_since = Some(Instant::now());
        }
        self.unsaved = true;
        let left = SAVE_MAX_DELAY.saturating_sub(self.dirty_since.map_or(Duration::ZERO, |t| t.elapsed()));
        let watched = self.current.as_ref().and_then(|id| self.store.file_path(id)).is_some_and(|p| crate::cloud::Cloud::watched(&p, cx));
        let delay = if watched { SAVE_DELAY_WATCHED } else { SAVE_DELAY }.min(left);
        let mut title_changed = false;
        if let (Some(id), Some(ed)) = (&self.current, &self.editor) {
            let title = ed.read(cx).core.committed_doc().title.text.clone();
            let same = self.entries.iter().find(|e| &e.id == id).is_some_and(|e| e.title == title);
            if !same && let Some(e) = self.entries.edit().iter_mut().find(|e| &e.id == id) {
                e.title = title;
                title_changed = true;
            }
        }
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            Self::tree_writes_landed(&this, cx).await;
            let _ = this.update(cx, |w, cx| w.autosave_in_use(false, cx));
        }));
        if !was_saving || title_changed {
            cx.notify();
        }
    }

    pub(crate) fn next_reminder(&self, from: i64, cx: &App) -> Option<i64> {
        let open = self.editor.as_ref().map(|e| e.read(cx).core.reminders());
        self.entries.iter().flat_map(|e| match &open {
            Some(rs) if self.current.as_deref() == Some(e.id.as_str()) => rs.iter().filter(|r| r.should_notify && r.notify > from).map(|r| r.notify).min(),
            _ => e.reminders.iter().filter(|r| r.should_notify && r.notify > from).map(|r| r.notify).min(),
        }).min()
    }

    pub(crate) fn due_reminders(&self, from: i64, to: i64, cx: &App) -> Vec<crate::reminders::Due> {
        let open = self.editor.as_ref().map(|e| e.read(cx).core.reminders());
        let mut due = vec![];
        for e in &self.entries {
            let rs = match &open {
                Some(rs) if self.current.as_deref() == Some(e.id.as_str()) => rs,
                _ => &e.reminders,
            };
            for r in rs.iter().filter(|r| r.should_notify && from < r.notify && r.notify <= to) {
                due.push((e.id.clone(), display_title(&e.title).to_string(), r.notify, crate::editor::reminder::notification(r)));
            }
        }
        due
    }

    pub(crate) fn other_workspaces(cx: &mut Context<Self>) -> Vec<Entity<Self>> {
        let me = cx.entity_id();
        cx.windows().into_iter().filter_map(|h| h.update(cx, |root, _, _| root.downcast::<Self>().ok()).ok().flatten())
            .filter(|peer| peer.entity_id() != me).collect()
    }

    pub(crate) fn refresh_external(&mut self, on_stack: Option<gpui::WindowId>, cx: &mut Context<Self>) -> bool {
        if self.preview.is_some() || self.store.file_task_busy() || self.tree_writes_pending() || matches!(self.confirm, Some(Confirm::SaveFailed)) { return false }
        self.finish_save_job(cx);
        self.land_markdown_rest(cx);
        let me = cx.entity_id();
        let peer_unsaved = |this: &Self, id: &str, cx: &App| {
            cx.windows().into_iter().filter(|h| Some(h.window_id()) != on_stack).filter_map(|h| h.downcast::<Workspace>()?.entity(cx).ok())
                .filter(|p| p.entity_id() != me)
                .any(|p| { let w = p.read(cx); w.unsaved && w.current.as_ref().is_some_and(|c| this.store.same_file(c, id)) })
        };
        let mut ok = true;
        if let Some(id) = self.current.clone()
            && self.locked_screen.is_none()
            && self.mdz.get(&id).is_none()
        {
            if !self.unsaved { self.follow_moved_links(cx); }
            if self.store.kind(&id) != crate::store::DocKind::Table {
                if self.unsaved {
                    self.flush_in_use(cx);
                } else if self.editor.as_ref().is_some_and(|e| e.read(cx).board_busy(cx)) {
                    ok = false;
                } else if !peer_unsaved(self, &id, cx) {
                    match self.store.with(Some(&id), |s| s.refresh_external(&id)) {
                        Ok(Some(doc)) => self.adopt_external(&id, doc, cx),
                        Ok(None) => {}
                        Err(_) => ok = false,
                    }
                }
            }
        }
        for pid in self.visible_parked_docs(cx) {
            if self.current.as_deref().is_some_and(|c| self.store.same_file(c, &pid)) { continue }
            if self.store.kind(&pid) == crate::store::DocKind::Table { continue }
            if peer_unsaved(self, &pid, cx) { continue }
            match self.store.with(Some(&pid), |s| s.refresh_external(&pid)) {
                Ok(Some(doc)) => self.adopt_external(&pid, doc, cx),
                Ok(None) => {}
                Err(_) => ok = false,
            }
        }
        ok
    }

    pub(crate) fn follow_moved_links(&mut self, cx: &mut Context<Self>) -> Option<HashMap<String, String>> {
        let id = self.current.clone().filter(|_| self.preview.is_none())?;
        let map = self.store.with(Some(&id), |s| Ok(s.follow_moved_links(&id))).ok().flatten()?;
        let relink = |w: &mut Self, cx: &mut Context<Self>| if let Some(ed) = &w.editor {
            ed.update(cx, |e, cx| if e.core.relink_files(&|l| map.get(l).cloned()) { cx.notify(); });
        };
        relink(self, cx);
        for peer in Self::other_workspaces(cx) {
            if peer.read(cx).current.as_deref() == Some(id.as_str()) { peer.update(cx, |w, cx| relink(w, cx)); }
        }
        Some(map)
    }

    fn drop_markdown_rest(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.markdown_rest.as_ref().is_some_and(|p| self.store.same_file(&p.id, id))
            && let Some(p) = self.markdown_rest.take()
        {
            p.editor.update(cx, |e, _| e.loading_more = false);
        }
    }

    fn adopt_external(&mut self, id: &str, doc: crate::model::Document, cx: &mut Context<Self>) {
        self.drop_markdown_rest(id, cx);
        let core = crate::editor::core::Core::new(doc);
        let install = |w: &mut Self, cx: &mut Context<Self>| {
            w.drop_markdown_rest(id, cx);
            if let Some(p) = &mut w.preview { p.core = core.clone(); }
            else if let Some(ed) = &w.editor { ed.update(cx, |e, cx| e.receive_markdown(&core, cx)); }
            w.save_task = None;
            w.unsaved = false;
            w.dirty_since = None;
            w.status = SaveStatus::Saved;
            if let Some(entry) = w.entries.edit().iter_mut().find(|e| e.id == id)
                && !w.store.is_encrypted(id)
            {
                entry.title = core.doc.title.text.clone();
                entry.icon = core.doc.icon.clone();
                entry.body = core.doc.plain_text().into();
                entry.reminders = core.doc.reminders();
                entry.links = core.doc.doc_links();
                entry.tags = core.doc.tags();
                entry.aliases = core.doc.aliases();
            }
            cx.notify();
        };
        if self.current.as_deref().is_some_and(|c| self.store.same_file(c, id)) {
            install(self, cx);
        } else {
            if let Some(entry) = self.entries.edit().iter_mut().find(|e| e.id == id)
                && !self.store.is_encrypted(id)
            {
                entry.title = core.doc.title.text.clone();
                entry.icon = core.doc.icon.clone();
                entry.body = core.doc.plain_text().into();
                entry.reminders = core.doc.reminders();
                entry.links = core.doc.doc_links();
                entry.tags = core.doc.tags();
                entry.aliases = core.doc.aliases();
            }
            cx.notify();
        }
        if !self.store.is_encrypted(id) && let Some(top) = self.store.top_of(id) {
            let _ = self.store.update_favorite_meta(&top, id, core.doc.title.text.clone(), core.doc.icon.clone());
        }
        for peer in Self::other_workspaces(cx) {
            if peer.read(cx).current.as_deref().is_some_and(|c| self.store.same_file(c, id)) {
                peer.update(cx, install);
            } else if peer.read(cx).markdown_rest.as_ref().is_some_and(|p| self.store.same_file(&p.id, id)) {
                peer.update(cx, |w, cx| w.drop_markdown_rest(id, cx));
            }
        }
        let mut parked = self.parked_editors(id);
        self.parked_unsaved(id, &[], false);
        for peer in Self::other_workspaces(cx) { parked.extend(peer.read(cx).parked_editors(id)); peer.update(cx, |w, _| w.parked_unsaved(id, &[], false)); }
        for ed in parked { ed.update(cx, |e, cx| e.receive_markdown(&core, cx)); }
        for ed in crate::table::note_editors(id, None) { ed.update(cx, |e, cx| e.receive_markdown(&core, cx)); }
    }

    pub fn flush(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(ed) = self.editor.clone() { ed.update(cx, |e, cx| e.commit_tables(cx)); }
        self.flush_in_use(cx)
    }

    pub(crate) fn flush_in_use(&mut self, cx: &mut Context<Self>) -> bool {
        self.save_task = None;
        self.finish_save_job(cx);
        self.land_markdown_rest(cx);
        if let Some(ed) = self.editor.clone() { ed.update(cx, |e, cx| { e.save_table_notes(cx); e.save_board_notes(cx); e.save_embeds(cx); }); }
        self.flush_folder_tables(cx);
        let tables_ok = crate::table::flush_all(cx);
        if self.preview.is_some() { return tables_ok }
        if !self.unsaved {
            return tables_ok;
        }
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            self.unsaved = false;
            return true;
        };
        self.settle_tree_writes(cx);
        self.follow_moved_links(cx);
        let ed_ref = ed.read(cx);
        let doc_cow = ed_ref.core.committed_doc();
        let doc = doc_cow.as_ref();
        let (title, icon, body, reminders, links, tags, aliases) = (doc.title.text.clone(), doc.icon.clone(), doc.plain_text(), doc.reminders(), doc.doc_links(), doc.tags(), doc.aliases());
        if self.mdz.get(&id).is_some() {
            let lib_dir = self.store.folder_dir(None);
            match self.mdz.save_doc(&id, doc, lib_dir.as_deref()) {
                Some(Ok(_)) => {
                    let now = crate::time::now();
                    if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
                        e.title = title;
                        e.icon = icon;
                        e.body = body.into();
                        e.reminders = reminders;
                        e.links = links;
                        e.tags = tags;
                        e.aliases = aliases;
                        e.meta.modified = now;
                    }
                    ed.update(cx, |e, cx| { e.modified = now; cx.notify(); });
                    self.status = SaveStatus::Saved;
                    self.unsaved = false;
                    self.dirty_since = None;
                    self.mdz_conflict = None;
                    self.parked_unsaved(&id, &[], false);
                    for peer in Self::other_workspaces(cx) {
                        let same = peer.read(cx).current.as_deref() == Some(id.as_str());
                        if same {
                            peer.update(cx, |w, cx| {
                                w.unsaved = false;
                                w.dirty_since = None;
                                w.status = SaveStatus::Saved;
                                w.mdz_conflict = None;
                                if let Some(ped) = &w.editor {
                                    ped.update(cx, |e, cx| { e.modified = now; cx.notify(); });
                                }
                                cx.notify();
                            });
                        }
                        peer.update(cx, |w, _| w.parked_unsaved(&id, &[], false));
                    }
                    self.sort();
                }
                Some(Err(e)) => {
                    if crate::export_formats::is_external_modification_error(&e) {
                        self.mdz_conflict = Some(id.clone());
                        self.show_toast_kind(ToastKind::Error, crate::settings::tr("MDZ 文件已被外部修改", "The .mdz file was modified externally"), cx);
                    }
                    self.status = SaveStatus::Failed(crate::localized_format!("保存失败：{}", "Could not save: {}", crate::settings::diagnostic(&e.to_string())));
                }
                None => {}
            }
            self.dirty_since = self.unsaved.then(Instant::now);
            cx.notify();
            return !self.unsaved;
        }
        let since = self.dirty_since.and_then(|t| web_time::SystemTime::now().checked_sub(t.elapsed()));
        match self.store.with(Some(&id), |s| s.save_editor_naming_later_since(&id, doc, since)) {
            Ok((meta, name_due)) => {
                if name_due { self.queue_tree_write(crate::tree_writes::TreeWrite::Rename(crate::tree_writes::PendingRename { id: id.clone(), title: title.trim().to_string(), gesture: None }), cx); }
                let enc = self.store.is_encrypted(&id);
                if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
                    if !enc {
                        e.title = title.clone();
                        e.icon = icon.clone();
                        e.body = body.into();
                        e.reminders = reminders;
                        e.links = links;
                        e.tags = tags;
                        e.aliases = aliases;
                    }
                    e.meta = self.store.as_row(&id, meta.clone());
                }
                if !enc && let Some(top) = self.store.top_of(&id) {
                    let _ = self.store.update_favorite_meta(&top, &id, title, icon);
                }
                self.store.saved(&id);
                if let Some(p) = self.store.file_path(&id) { crate::cloud::Cloud::saved(&p, cx); }
                if meta.markdown || self.store.nests() {
                    for peer in Self::other_workspaces(cx) {
                        let w = peer.read(cx);
                        if w.unsaved && w.current.as_ref().is_some_and(|c| self.store.same_file(c, &id)) && w.preview.is_none()
                            && w.editor.as_ref().is_some_and(|e| e.read(cx).core.committed_doc().as_ref() == ed.read(cx).core.committed_doc().as_ref()) {
                            peer.update(cx, |w, cx| {
                                w.unsaved = false;
                                w.dirty_since = None;
                                w.save_task = None;
                                w.status = SaveStatus::Saved;
                                cx.notify();
                            });
                        }
                    }
                }
                self.parked_unsaved(&id, &[], false);
                for peer in Self::other_workspaces(cx) { peer.update(cx, |w, _| w.parked_unsaved(&id, &[], false)); }
                self.sync_links(cx);
                if meta.local() {
                    let mut eds: Vec<_> = self.all_editors().into_iter().filter(|e| e != &ed).collect();
                    for peer in Self::other_workspaces(cx) { eds.extend(peer.read(cx).all_editors()); }
                    for e in eds { e.update(cx, |e, cx| e.files_changed(cx)); }
                }
                let moved = (meta.kind == crate::store::DocKind::Table).then(|| self.store.file_path(&id)).flatten();
                ed.update(cx, |e, cx| {
                    e.modified = meta.modified;
                    if let Some(p) = &moved { e.table_file_at(p, cx); }
                    cx.notify();
                });
                self.status = SaveStatus::Saved;
                self.unsaved = false;
                self.sort();
                self.take_outside_merge(&id, cx);
            }
            Err(e) => {
                if !self.handle_lock_error(&e, &id, false, cx) && !self.handle_crypto_error(&e, cx) {
                    self.status = SaveStatus::Failed(crate::localized_format!("保存失败：{}", "Could not save: {}", crate::settings::diagnostic(&e.to_string())));
                } else {
                    self.status = SaveStatus::Failed(crate::settings::diagnostic(&e.to_string()));
                }
            }
        }
        self.dirty_since = self.unsaved.then(Instant::now);
        cx.notify();
        !self.unsaved
    }

    pub(crate) fn migrate_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_before(cx, |w, window, cx| w.migrate_library(window, cx)) { return }
        let root = crate::store::Store::active_dir();
        let key = self.store.with(None, |s| Ok(s.key().to_string())).unwrap_or_else(|_| crate::store::library_key(&root));
        let moved = crate::store::Store::migrate(&root).and_then(|r| Ok((r, crate::store::Store::open_at_as(root.clone(), &key)?)));
        match moved {
            Err(e) => self.show_toast_with(crate::design::Toast::new(ToastKind::Error, crate::settings::tr("改为真实文件夹失败", "Moving to real folders failed"))
                .description(crate::localized_format!("文档库保持原样：{}", "The library stays as it was: {}", crate::settings::diagnostic(&e.to_string()))), cx),
            Ok((_, mut store)) => {
                store.set_key_cache(self.store.key_cache());
                let _ = self.store.with(None, |s| { *s = store; Ok(()) });
                crate::open_main_window(crate::devtools::scripted(), Some(window.bounds()), cx);
                window.remove_window();
            }
        }
    }

    pub fn save_before(&mut self, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> bool {
        if self.store.file_task_busy() { return false; }
        if self.flush(cx) {
            return true;
        }
        self.after_save = Some(Box::new(then));
        self.confirm = Some(Confirm::SaveFailed);
        cx.notify();
        false
    }

    pub(crate) fn resolve_save_failed(&mut self, retry: bool, window: &mut Window, cx: &mut Context<Self>) {
        if retry {
            if !self.flush(cx) {
                self.confirm = Some(Confirm::SaveFailed);
                return;
            }
        } else {
            let Some(id) = self.current.clone() else { return };
            if self.unsaved && let Some(ed) = &self.editor { let _ = self.store.with(Some(&id), |s| { let doc = ed.read(cx).core.committed_doc(); s.keep_unsaved(&id, doc.as_ref()); Ok(()) }); }
            match self.store.load_for_edit(&id, false) {
                Ok(doc) => {
                    if self.store.is_markdown(&id) { self.adopt_external(&id, doc, cx); }
                    else {
                        if let Some(ed) = &self.editor {
                            ed.update(cx, |e, cx| e.receive_document(&crate::editor::core::Core::new(doc), cx));
                        }
                        self.sync_document(window, cx);
                        let twins = self.store.twin_ids(&id);
                        self.parked_reloaded(&id, &twins);
                        for peer in Self::other_workspaces(cx) {
                            peer.update(cx, |ws, cx| {
                                if ws.current.as_ref().is_some_and(|c| self.store.same_file(c, &id)) {
                                    ws.unsaved = false;
                                    ws.dirty_since = None;
                                    ws.save_task = None;
                                    ws.status = SaveStatus::Idle;
                                }
                                ws.parked_reloaded(&id, &twins);
                                cx.notify();
                            });
                        }
                    }
                    self.save_task = None;
                    self.unsaved = false;
                    self.status = SaveStatus::Idle;
                    self.dirty_since = None;
                    self.entries.set(self.store.list());
                    self.sort();
                }
                Err(e) => {
                    self.status = SaveStatus::Failed(e.to_string());
                    self.confirm = Some(Confirm::SaveFailed);
                    return;
                }
            }
        }
        if let Some(then) = self.after_save.take() {
            then(self, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn save_failed_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &self.editor else { return };
        let mut doc = ed.read(cx).core.committed_doc().into_owned();
        doc.title = crate::model::RichText::plain(format!("{}{}", doc.title.text, crate::settings::tr("（恢复副本）", " (recovered copy)")));
        let cur_id = self.current.as_deref();
        let create_res = if let Some(id) = cur_id.filter(|id| self.store.is_encrypted(id)) {
            let in_unlocked_vault = self.store.enclosing_vault(id).is_some() && self.store.is_unlocked(id);
            let parent = self.entries.iter().find(|e| e.id == id).and_then(|e| e.meta.parent.clone());
            if in_unlocked_vault && parent.is_some() {
                self.store.create_from_in(&doc, parent.as_deref())
            } else {
                Err(anyhow::anyhow!(
                    "{}",
                    crate::settings::tr("请先输入密码解锁后再操作", "Unlock with your password first")
                ))
            }
        } else {
            self.store.create_from(&doc)
        };
        match create_res {
            Ok(_) => {
                self.entries.set(self.store.list());
                self.sort();
                self.confirm = None;
                self.resolve_save_failed(false, window, cx);
            }
            Err(e) => {
                self.status = SaveStatus::Failed(e.to_string());
                self.confirm = Some(Confirm::SaveFailed);
                cx.notify();
            }
        }
    }

    pub(crate) fn save_error(&self) -> String {
        match &self.status {
            SaveStatus::Failed(e) => e.clone(),
            _ => crate::settings::text("保存失败").to_string(),
        }
    }

    pub(crate) fn sync_links(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else { return };
        let twins = self.store.twins(&self.entries, &self.store.top_of(&id).unwrap_or_default());
        let docs = self
            .entries
            .iter()
            .zip(&twins)
            .filter(|(e, twin)| e.note.is_none() && !**twin)
            .map(|(e, _)| e)
            .map(|e| crate::editor::links::DocRef { id: e.id.clone(), title: e.title.clone(), icon: e.icon.clone(), folder: e.meta.folder.is_some(), glyph: e.meta.named_by_file().then(|| crate::search::file_glyph(&e.meta)), modified: e.meta.modified, opened: e.meta.opened, aliases: e.aliases.clone(), path: crate::entries::path_line(&self.entries.folder_path(&e.id)), top: crate::shared_store::top_of_row(&e.id).is_some() || (e.meta.parent.is_none() && e.meta.folder.is_some()) })
            .collect();
        let backlinks = self
            .entries
            .iter()
            .filter(|e| e.id != id)
            .filter_map(|e| {
                let lines: Vec<_> = e.links.iter().filter(|l| l.target == id).cloned().collect();
                (!lines.is_empty()).then(|| crate::editor::links::Backlink { id: e.id.clone(), lines })
            })
            .collect();
        let children = if self.entries.iter().any(|e| e.note.as_deref() == Some(id.as_str())) {
            crate::tree::Tree::with_overrides(&self.entries, Some(self.folder_page.order()), Some(self.folder_page.overrides())).doc_children(&id).iter().map(|e| crate::tree::child_ref(e)).collect()
        } else { vec![] };
        let hidden = self.entries.iter().find(|e| e.id == id).is_some_and(|e| e.meta.refs_hidden);
        ed.update(cx, |e, cx| e.set_links(id, docs, backlinks, children, hidden, cx));
    }

    fn open_at(&mut self, id: &str, ordinal: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open_in(id, crate::tabs::OpenIn::Here, window, cx) {
            return;
        }
        if self.markdown_rest.as_ref().is_some_and(|p| p.id == id) {
            self.pending_open_at = Some((id.to_string(), ordinal));
            self.land_markdown_rest_in(Some(window), cx);
            return;
        }
        self.scroll_open_editor_to_ordinal(id, ordinal, window, cx);
    }

    fn scroll_open_editor_to_ordinal(&mut self, id: &str, ordinal: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.clone() else { return };
        if self.entries.iter().any(|e| e.id == id && e.meta.kind == crate::store::DocKind::Table) { return ed.update(cx, |e, cx| e.reveal_record(ordinal, window, cx)); }
        ed.update(cx, |e, cx| {
            let mut n = 0;
            let mut target = None;
            e.core.doc.for_each_block(|b| {
                if n == ordinal {
                    target = Some(b.id);
                }
                n += 1;
            });
            if let Some(b) = target {
                e.scroll_to_block(b, cx);
            }
        });
    }

    pub(crate) fn ask_refs(&mut self, show: bool, cx: &mut Context<Self>) {
        if !show && self.store.settings().refs_hide_no_ask {
            return self.set_refs_hidden(true, cx);
        }
        self.confirm = Some(Confirm::Refs { show, no_ask: false });
        cx.notify();
    }

    pub(crate) fn set_refs_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        let Some(id) = self.current.clone() else { return };
        if self.store.update_meta(&id, |m| m.refs_hidden = hidden).is_ok()
            && let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id)
        {
            e.meta.refs_hidden = hidden;
        }
        self.sync_links(cx);
        cx.notify();
    }

    fn top_bar(&self, pane_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let mut title = self
            .editor
            .as_ref()
            .map(|e| display_title(&e.read(cx).core.doc.title.text))
            .or_else(|| self.locked_screen.as_ref().map(|s| s.target.display_name().to_string()))
            .unwrap_or_default();
        let board_block = self.editor.as_ref().is_some_and(|e| e.read(cx).board_block_open());
        let table_block = self.editor.as_ref().is_some_and(|e| e.read(cx).table_block_open());
        let table_file = self.editor.as_ref().is_some_and(|e| e.read(cx).table_file);
        let seg = crate::ui::header_icon;
        let divider = || crate::design::Separator::new().vertical().h(px(18.));
        let chain: Vec<(String, String, Option<String>)> = self
            .current
            .as_ref()
            .map(|id| self.ancestors(id).iter().filter(|e| crate::shared_store::top_of_row(&e.id).is_none()).map(|e| (e.id.clone(), display_title(&e.title), e.icon.clone())).collect())
            .unwrap_or_default();
        let mut crumbs: Vec<AnyElement> = vec![];
        let sep = || div().mx(px(3.)).flex_none().child(icon("chevron-right", 12., crate::ui::crumb_ink())).into_any_element();
        let cur_entry = self.current.as_ref().and_then(|id| self.entries.iter().find(|e| &e.id == id));
        let local = cur_entry.is_some_and(|e| e.meta.local());
        let read_only_file = cur_entry.is_some_and(|e| e.meta.read_only_file());
        let start = if local { self.current.as_deref().and_then(|id| self.store.local_path(id)).and_then(|p| p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned())).unwrap_or_default() } else {
            let root = cur_entry.map(|e| e.top.clone()).unwrap_or_default();
            self.folder_name(&root)
        };
        let top_key = cur_entry.map(|e| e.top.clone()).unwrap_or_default();
        let top_target = if local { None } else { self.top_crumb(&top_key) };
        let header_status = (self.current.is_some() && self.history.is_none() && self.preview.is_none() && (!read_only_file || matches!(self.status, SaveStatus::Failed(_))))
            .then(|| self.doc_header_status(&top_key, local, cx));
        if self.current.is_some() {
            let target = top_target.clone();
            crumbs.push(crate::design::focus::focusable(div().id("crumb-library").no_drag().flex_none().px(px(4.)).rounded(px(4.))
                .whitespace_nowrap().text_color(crate::ui::crumb_ink())
                .when(!local, |d| d.cursor_control().hover(|s| s.text_color(crate::ui::crumb_page())).on_click(cx.listener(move |w, _, window, cx| match &target {
                    Some(t) => w.open(t, window, cx),
                    None => w.show_view(View::Default, cx),
                })))
                .child(ui_text(start.to_string()).optical()), 4.).disabled(local)
                .into_any_element());
            crumbs.push(sep());
        }
        for (i, (id, name, em)) in chain.iter().enumerate() {
            if chain.len() > 2 && i > 0 && i < chain.len() - 1 {
                if i == 1 {
                    let hidden: Vec<crate::folders::Crumb> = chain[1..chain.len() - 1].iter().map(|c| (c.1.clone(), Some(c.0.clone()))).collect();
                    crumbs.push(self.crumb_more("crumb-more", hidden, cx).into_any_element());
                    crumbs.push(sep());
                }
                continue;
            }
            let id = id.clone();
            crumbs.push(
                crate::design::focus::focusable(div()
                    .id(SharedString::from(format!("crumb-{id}")))
                    .no_drag()
                    .min_w(px(28.))
                    .max_w(px(200.))
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .cursor_control()
                    .text_color(crate::ui::crumb_ink())
                    .hover(|s| s.text_color(crate::ui::crumb_page()))
                    .when_some(em.clone(), |d, em| {
                        d.child(div().size(px(20.)).mr(px(4.)).flex_none().flex().items_center().justify_center().text_size(px(16.)).child(em))
                    })
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(name.clone()).optical())), 4.)
                    .on_click(cx.listener(move |w, _, window, cx| w.open(&id, window, cx)))
                    .into_any_element(),
            );
            crumbs.push(sep());
        }
        if board_block {
            crumbs.push(
                crate::design::focus::focusable(div().id("crumb-board-doc").no_drag().min_w(px(28.)).max_w(px(200.)).px(px(4.)).flex().items_center().rounded(px(4.)).cursor_control()
                    .text_color(crate::ui::crumb_ink()).hover(|s| s.text_color(crate::ui::crumb_page()))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(title.clone()).optical())), 4.)
                    .on_click(cx.listener(|w, _, window, cx| if let Some(e) = w.editor.clone() { e.update(cx, |e, cx| e.close_open_board(window, cx)) }))
                    .into_any_element(),
            );
            crumbs.push(sep());
            title = crate::settings::tr("画板", "Board").to_string();
        }
        if table_block {
            crumbs.push(
                crate::design::focus::focusable(div().id("crumb-table-doc").no_drag().min_w(px(28.)).max_w(px(200.)).px(px(4.)).flex().items_center().rounded(px(4.)).cursor_control()
                    .text_color(crate::ui::crumb_ink()).hover(|s| s.text_color(crate::ui::crumb_page()))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(title.clone()).optical())), 4.)
                    .on_click(cx.listener(|w, _, window, cx| if let Some(e) = w.editor.clone() { e.update(cx, |e, cx| e.close_open_table(window, cx)) }))
                    .into_any_element(),
            );
            crumbs.push(sep());
            title = crate::settings::tr("数据库", "Database").to_string();
        }
        let pill = if !self.tabs.corner.get() { None } else { crate::settings::update_pill(cx) };
        let left = if !self.tabs.corner.get() { 18. } else { theme::traffic_lights_w() + 4. + 28. + 4. + 28. + 25. + if pill.is_some() { HEADER_ACTIONS_GAP + HEADER_ACTIONS_H } else { 0. } };
        let room = pane_w - left - crate::ui::header_right_inset() - 4. * HEADER_ACTIONS_H - 8. - 16.;
        if room < 360. && !crumbs.is_empty() {
            let path: Vec<crate::folders::Crumb> = [(start.clone(), top_target.clone())].into_iter()
                .chain(chain.iter().map(|c| (c.1.clone(), Some(c.0.clone())))).collect();
            crumbs = vec![self.crumb_more("crumb-more", path, cx).into_any_element(), sep()];
        }
        let record_more = self.more_btn_bounds.clone();
        let doc_open = self.doc_menu;
        let crumb_sz = theme::ui_font();
        let crumb_lh = if header_status.is_some() { (crumb_sz * 1.38).round().max(18.) } else { (crumb_sz * 1.46).round().max(20.) };
        let status_sz = (theme::ui_font_small() - 1.).max(11.);
        let status_lh = (status_sz + 4.).round();
        let cur_lock = self.current.as_deref().and_then(|id| self.store.lock_of(id).map(|by| (id.to_string(), by)));
        let lock_badge = cur_lock.map(|(lid, by)| {
            let folder_name = self.store.locked_folder_name(&lid, &by);
            let ws = cx.entity().downgrade();
            let by_click = by.clone();
            div().ml(px(4.)).no_drag().flex_none().child(
                crate::lock_ui::render_title_lock_badge(&by, &folder_name, move |_, _, cx| {
                    let _ = ws.update(cx, |w, cx| w.unlock_target(&lid, &by_click, cx));
                }),
            )
        });
        let crypto_badge = (self.is_current_encrypted() && self.current.is_some()).then(|| {
            let cid = self.current.clone().unwrap_or_default();
            let ctitle = title.clone();
            let target = self.resolve_crypto_target(crate::crypto_ui::CryptoTarget::Document { id: cid.clone(), title: ctitle });
            let unlocked = self.locked_screen.as_ref().is_none_or(|s| s.target.id() != cid);
            let ws = cx.entity().downgrade();
            let on_lock: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>> = unlocked.then(|| {
                Box::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = ws.update(cx, |w, cx| w.lock_crypto_target(target.clone(), window, cx));
                }) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>
            });
            div().ml(px(4.)).no_drag().flex_none().child(crate::crypto_ui::render_encrypted_badge(unlocked, on_lock))
        });
        div()
            .id("top-bar").relative()
            .h(px(HEADER_H))
            .flex_none()
            .flex()
            .items_center()
            .pr(px(crate::ui::header_right_inset()))
            .pl(if !self.tabs.corner.get() { px(HEADER_INSET_L) } else { px(theme::traffic_lights_w()) })
            .title_bar()
            .when(self.tabs.corner.get(), |d| {
                d.child(
                    crate::ui::sidebar_opener("open-sidebar")
                        .ml(px(4.))
                        .icon(crate::sidebar::toggle_glyph(false))
                        .tip(crate::settings::tr("展开侧栏", "Show sidebar"), Some(crate::shortcuts::hint("workspace::ToggleSidebar", "⌘ + ⌥ + B")))
                        .on_click(cx.listener(|w, _, _, cx| w.set_sidebar(true, cx))),
                )
                .when_some(pill, |d, p| d.child(div().ml(px(HEADER_ACTIONS_GAP)).flex().child(p)))
                .child(div().mx(px(12.)).child(divider()))
            })
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(1.))
                    .child(
                        div()
                            .h(px(crumb_lh + 2. * crate::design::focus::RING_W))
                            .m(px(-crate::design::focus::RING_W))
                            .p(px(crate::design::focus::RING_W))
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .text_size(px(crumb_sz))
                            .line_height(px(crumb_lh))
                            .children(crumbs)
                            .child(
                                div()
                                    .id("top-title")
                                    .min_w_0()
                                    .text_size(px(crumb_sz))
                                    .line_height(px(crumb_lh))
                                    .text_color(crate::ui::crumb_page())
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(ui_text(title).optical())
                                    .when(table_file, |d| d.no_drag().on_click(cx.listener(|w, ev: &ClickEvent, window, cx| if ev.click_count() >= 2 && let Some(id) = w.current.clone() { w.start_rename(&id, window, cx); }))),
                            )
                            .children(lock_badge)
                            .children(crypto_badge),
                    )
                    .when_some(header_status, |d, st| {
                        let hover_bg = crate::design::color::muted();
                        let fg = match st.tone {
                            HeaderStatusTone::Muted => crate::design::color::muted_foreground(),
                            HeaderStatusTone::Warning => crate::design::color::warning_foreground(),
                            HeaderStatusTone::Error => crate::design::color::destructive(),
                        };
                        let is_save_err = st.save_error;
                        let clickable = is_save_err || !read_only_file;
                        d.child(
                            div()
                                .id(if is_save_err { "save-status-error" } else { "doc-header-status" })
                                .no_drag()
                                .self_start()
                                .max_w_full()
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(px(crate::design::R - 6.))
                                .flex()
                                .items_center()
                                .text_size(px(status_sz))
                                .line_height(px(status_lh))
                                .text_color(fg)
                                .when(clickable, |d| {
                                    d.cursor_control()
                                        .hover(move |s| s.bg(hover_bg))
                                        .tip(&st.tip, None)
                                        .on_click(cx.listener(move |w, _, window, cx| {
                                            if is_save_err {
                                                w.confirm = Some(Confirm::SaveFailed);
                                                cx.notify();
                                            } else if let Some(id) = w.current.clone() {
                                                w.open_history(&id, window, cx);
                                            }
                                        }))
                                })
                                .children(crate::devtools::anchor_probe("doc-header-status"))
                                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(st.text))),
                        )
                    }),
            )
            .child(div().flex_1().min_w(px(16.)))
            .child(
                div().gap(px(HEADER_ACTIONS_GAP))
                    .h(px(HEADER_ACTIONS_H)).flex_none()
                    .flex()
                    .items_center()
                    .child({ let open = self.create_menu.as_ref().is_some_and(|m| m.2 == "doc-new");
                        seg("doc-new", "plus").relative().has_popup().selected(open).child(self.folder_page.track("doc-new"))
                            .tip(crate::settings::tr("新建", "New"), None)
                            .on_click(cx.listener(move |w, _, window, cx| {
                                let Some(b) = w.folder_page.anchor("doc-new") else { return };
                                let pos = crate::design::hang(b, crate::design::Align::End, None).0;
                                let parent = w.creation_parent();
                                w.set_create_menu(if open { None } else { Some((parent, pos, "doc-new".into())) }, window, cx);
                            }))
                    })
                    .child(
                        seg("doc-search", "search").has_popup()
                            .tip_label(crate::shortcuts::keys(crate::settings::text("搜索(⌘ + J)")).into(), TipSide::Below)
                            .on_click(cx.listener(|_, _, window, cx| window.dispatch_action(Box::new(FocusSearch), cx))),
                    )
                    .when(self.current.is_some(), |d| {
                        d.child(
                            seg("doc-more", "ellipsis").children(crate::devtools::anchor_probe("doc-more"))
                                .relative()
                                .has_popup().selected(self.doc_menu)
                                .when(!self.doc_menu, |d| d.tip(crate::settings::tr("更多", "More"), None))
                                .child(canvas(move |b, _, _| record_more.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                                .on_mouse_down(MouseButton::Left, cx.listener(move |w, _, _, cx| {
                                    cx.stop_propagation();
                                    w.doc_menu = !doc_open;
                                    w.doc_sub = None;
                                    cx.notify();
                                }))
                                .on_click(crate::design::focus::keyboard_click(cx.listener(move |w, _, _, cx| {
                                    w.doc_menu = !doc_open;
                                    w.doc_sub = None;
                                    cx.notify();
                                }))),
                        )
                    }).into_any_element()
            )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HeaderStatusTone {
    Muted,
    Warning,
    Error,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct HeaderStatus {
    pub text: String,
    pub tip: String,
    pub tone: HeaderStatusTone,
    pub save_error: bool,
}

pub(crate) fn resolve_header_status(
    save_status: &SaveStatus,
    unsaved: bool,
    show_sync_status: bool,
    storage_snap: Option<&crate::cloud::ui::storage::StorageStatusSnapshot>,
    cloud_state: Option<&fdl_core::remote::cloud::status::SyncState>,
    now_secs: u64,
) -> HeaderStatus {
    use crate::cloud::ui::storage::format_sync_time_at;
    use crate::settings::tr;
    use fdl_core::remote::cloud::status::SyncState;

    let history_tip = tr("查看历史记录", "View version history").to_string();
    if let SaveStatus::Failed(err) = save_status {
        return HeaderStatus {
            text: err.clone(),
            tip: if unsaved { err.clone() } else { history_tip },
            tone: HeaderStatusTone::Error,
            save_error: unsaved,
        };
    }
    if *save_status == SaveStatus::Saving {
        return HeaderStatus {
            text: tr("正在保存…", "Saving…").to_string(),
            tip: history_tip,
            tone: HeaderStatusTone::Muted,
            save_error: false,
        };
    }
    if unsaved {
        return HeaderStatus {
            text: tr("未保存", "Unsaved").to_string(),
            tip: history_tip,
            tone: HeaderStatusTone::Muted,
            save_error: false,
        };
    }

    let has_storage = storage_snap.is_some_and(|s| s.enabled_count > 0);
    let has_cloud = cloud_state.is_some_and(|s| !matches!(s, SyncState::Off));
    if show_sync_status && (has_storage || has_cloud) {
        let syncing = storage_snap.is_some_and(|s| s.any_syncing)
            || matches!(cloud_state, Some(SyncState::Syncing { .. }));
        let protect_aborted = storage_snap.is_some_and(|s| s.any_protect_aborted);
        let sync_error = storage_snap.is_some_and(|s| s.any_error)
            || matches!(cloud_state, Some(SyncState::Attention(_)));
        let cloud_ts = match cloud_state {
            Some(SyncState::Synced { at }) if *at > 0 => Some(*at / 1000),
            _ => None,
        };
        let latest_ts = match (storage_snap.and_then(|s| s.latest_success_at), cloud_ts) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        };
        if syncing {
            return HeaderStatus {
                text: tr("正在同步…", "Syncing…").to_string(),
                tip: history_tip,
                tone: HeaderStatusTone::Muted,
                save_error: false,
            };
        }
        if protect_aborted {
            let text = match latest_ts {
                Some(ts) => crate::localized_format!("同步已中止 · 上次 {}", "Sync aborted · last {}", format_sync_time_at(ts, now_secs)),
                None => tr("同步已中止", "Sync aborted").to_string(),
            };
            let tip = match storage_snap.and_then(|s| s.first_error.as_deref()) {
                Some(err) => format!("{history_tip}\n{err}"),
                None => history_tip,
            };
            return HeaderStatus { text, tip, tone: HeaderStatusTone::Warning, save_error: false };
        }
        if sync_error {
            let text = match latest_ts {
                Some(ts) => crate::localized_format!("同步失败 · 上次 {}", "Sync failed · last {}", format_sync_time_at(ts, now_secs)),
                None => tr("同步失败", "Sync failed").to_string(),
            };
            let tip = match storage_snap.and_then(|s| s.first_error.as_deref()) {
                Some(err) => format!("{history_tip}\n{err}"),
                None => history_tip,
            };
            return HeaderStatus { text, tip, tone: HeaderStatusTone::Error, save_error: false };
        }
        if let Some(ts) = latest_ts {
            return HeaderStatus {
                text: crate::localized_format!("已保存到云端 · {}", "Saved to cloud · {}", format_sync_time_at(ts, now_secs)),
                tip: history_tip,
                tone: HeaderStatusTone::Muted,
                save_error: false,
            };
        }
        return HeaderStatus {
            text: tr("已保存到本地", "Saved locally").to_string(),
            tip: history_tip,
            tone: HeaderStatusTone::Muted,
            save_error: false,
        };
    }

    HeaderStatus {
        text: tr("已保存", "Saved").to_string(),
        tip: history_tip,
        tone: HeaderStatusTone::Muted,
        save_error: false,
    }
}

impl Workspace {
    fn doc_header_status(&self, top_key: &str, local: bool, cx: &App) -> HeaderStatus {
        let show_sync = !local && crate::cloud::ui::storage::show_status_bar_enabled(cx);
        let storage_snap = if show_sync { crate::cloud::ui::storage::status_snapshot(cx) } else { None };
        let cloud_state = if show_sync && cx.has_global::<crate::cloud::Cloud>() {
            crate::cloud::Cloud::folder(top_key, cx).map(|f| &f.state)
        } else {
            None
        };
        resolve_header_status(
            &self.status,
            self.unsaved,
            show_sync,
            storage_snap.as_ref(),
            cloud_state,
            crate::time::now(),
        )
    }
}

fn widens(at: Bounds<Pixels>, by: f32, screen: Option<Bounds<Pixels>>) -> bool { screen.is_none_or(|s| at.right() + px(by) <= s.right() + px(1.)) }

pub const HEADER_H: f32 = 48.;
pub const DOC_MIN_W: f32 = 480.;
pub(crate) const HEADER_ACTIONS_H: f32 = 32.;
pub(crate) const HEADER_INSET_L: f32 = 18.;
pub(crate) const HEADER_ACTIONS_GAP: f32 = 2.;

impl Workspace {
    pub(crate) fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.view {
            View::Doc if self.is_doc_history() => self.render_doc_history_view(window, cx),
            View::Doc => {
                let lock_banner = self.editor.is_some()
                    .then(|| self.current.clone())
                    .flatten()
                    .and_then(|id| self.store.lock_of(&id).map(|by| (id, by)))
                    .map(|(lid, by)| {
                        let folder_name = self.store.locked_folder_name(&lid, &by);
                        let ws = cx.entity().downgrade();
                        let by_click = by.clone();
                        div()
                            .flex_none()
                            .px(px(24.))
                            .pt(px(8.))
                            .child(crate::lock_ui::render_readonly_banner(&by, &folder_name, move |_, _, cx| {
                                let _ = ws.update(cx, |w, cx| w.unlock_target(&lid, &by_click, cx));
                            }))
                    });
                let locked_screen = self.editor.is_none().then(|| self.render_locked_doc_screen(window, cx)).flatten();
                let parked_locked = (self.editor.is_none() && locked_screen.is_none())
                    .then_some(self.current.as_deref())
                    .flatten()
                    .filter(|id| self.store.is_encrypted(id) && !self.store.is_unlocked(id))
                    .map(|id| {
                        let title = self.entries.iter().find(|e| e.id == id).map(|e| display_title(&e.title)).unwrap_or_default();
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(10.))
                            .child(icon("lock", 28., crate::design::color::warning()))
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(ui_text(title)))
                            .child(div().text_size(px(crate::theme::ui_font())).text_color(Theme::text_caption()).child(ui_text(crate::settings::tr("已加密，点击此分屏输入密码解锁", "Encrypted — click this pane to unlock"))))
                            .into_any_element()
                    });
                let opening_ph = (self.editor.is_none() && locked_screen.is_none() && parked_locked.is_none()).then(|| self.opening_placeholder(cx)).flatten();
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(if self.focus_mode.on() { self.focus_bar(cx) } else { crate::regions::part(div().flex_none(), &self.parts.header, &self.focus).child(self.top_bar(self.pane_w(window), cx)).into_any_element() })
                    .children(lock_banner)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .children(self.editor.clone())
                                    .children(locked_screen)
                                    .children(parked_locked)
                                    .children(opening_ph),
                            )
                            .children(self.render_shortcuts(cx)),
                    )
                    .into_any_element()
            }
            View::Default => self.render_empty(cx),
            View::Folder => self.render_folder(window, cx),
            View::Trash => self.render_trash(cx),
            View::Settings => self.render_settings(window, cx),
        }
    }

    pub(crate) fn page_color(&self) -> Hsla {
        let base = match self.view {
            View::Doc => Theme::note_surface_with(crate::editor_theme::Theme::bg_body()),
            View::Settings => Theme::settings_surface(),
            _ => Theme::note_surface(),
        };
        let atmo = crate::themes::workbench_atmosphere();
        if atmo.is_active() {
            let is_gallery = matches!(self.view, View::Default | View::Folder);
            let custom_paper = self.view == View::Doc && crate::themes::paper_preset() != crate::themes::PaperPreset::Default;
            return atmo.page_surface(base, crate::theme::dark(), is_gallery, custom_paper, crate::theme::glass_opacity(), crate::theme::glass_whole_app());
        }
        base
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { crate::hotpatch::call(|| self.render_whole(window, cx)) }
}

impl Workspace {
    fn render_whole(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        crate::devtools::frame_begin();
        self.sync_crypto_tab_state(window, cx);
        self.note_shown(cx);
        self.note_place(cx);
        crate::design::menu::set_viewport(window);
        self.sync_note_rows();
        if window.is_window_active() {
            let markdown = self.view == View::Doc && self.editor.as_ref().is_some_and(|e| e.read(cx).markdown);
            let undo = self.undo_menu_names(window, cx);
            cx.defer(move |cx| menus_follow(markdown, undo, cx));
        }
        if self.view != View::Doc && self.editor.as_ref().is_some_and(|e| e.read(cx).focus.is_focused(window)) { window.focus(&self.focus, cx); }
        if window.focused(cx).is_none() { window.focus(&self.focus, cx); }
        self.sync_confirm_focus(window, cx);
        crate::editor::image::frame_drawn(window, cx);
        if let (Some(id), Some(ed)) = (&self.current, &self.editor) && let Some(p) = self.store.file_path(id) {
            let dir = p.parent().map(std::path::Path::to_path_buf);
            if ed.read(cx).doc_dir != dir { ed.update(cx, |e, _| e.doc_dir = dir); }
            if ed.read(cx).table_file { ed.update(cx, |e, cx| e.table_file_at(&p, cx)); }
        }
        let is_fs = window.is_fullscreen();
        if self.last_fullscreen != Some(is_fs) {
            self.last_fullscreen = Some(is_fs);
            window.set_background_appearance(crate::theme::window_background_for_fs(is_fs));
        }
        crate::theme::set_fullscreen(is_fs);
        let slide = self.slide_out(window);
        let vs = window.viewport_size();
        let vw = f32::from(vs.width);
        let insets = window.insets();
        let (inset_top, inset_bottom) = (f32::from(insets.safe_area.top), f32::from(insets.safe_area.bottom));
        let keyboard = f32::from(insets.ime.bottom);
        if keyboard > self.keyboard_inset + 0.5 && let Some(ed) = &self.editor { ed.update(cx, |e, cx| { e.autoscroll = true; cx.notify(); }); }
        self.keyboard_inset = keyboard;
        crate::design::set_keyboard(keyboard);
        if self.widen_from.is_some_and(|w| (w - vw).abs() > 0.5) { self.widen_from = None; }
        if self.sidebar_open { self.sidebar_auto_hidden = false; }
        if !window.is_fullscreen() {
            let need = DOC_MIN_W + self.sidebar_w(window);
            if self.sidebar_open && vw < need - 0.5 {
                if !self.sidebar_was_open {
                    let screen = window.display(cx).map(|d| d.visible_bounds());
                    if widens(window.bounds(), need - vw, screen) { window.resize(size(px(need), vs.height)); }
                    self.widen_from = Some(vw);
                }
                else if self.widen_from.is_none() { self.sidebar_open = false; self.sidebar_auto_hidden = true; }
            } else if self.sidebar_auto_hidden && vw >= need - 0.5 {
                self.sidebar_open = true;
                self.sidebar_auto_hidden = false;
            }
        }
        self.sidebar_was_open = self.sidebar_open;
        self.sync_focus(window, cx);
        if self.refocus_editor {
            self.refocus_editor = false;
            if self.view == View::Doc
                && let Some(ed) = &self.editor
            {
                let f = ed.read(cx).focus.clone();
                window.focus(&f, cx);
            }
        }
        let sidebar_visible = self.sidebar_open || slide.is_some();
        let sidebar_w = if sidebar_visible { self.sidebar_w(window) * slide.unwrap_or(1.) } else { 0. };
        let atmo = crate::themes::workbench_atmosphere();
        let atmo_active = atmo.is_active();
        let whole_app = crate::theme::glass_whole_app();
        let glass_opacity = crate::theme::glass_opacity();
        let (glass_w, hidden) = if atmo_active {
            (0., true)
        } else {
            crate::theme::native_glass_region(whole_app, vw, sidebar_w, sidebar_visible, false, is_fs, glass_opacity)
        };
        if self.sync_active_space_theme_atomics() {
            let me = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = me.update(cx, crate::settings::refresh_all);
            });
        }
        let space_tint = crate::theme::active_space_tint();
        let glass_dark = crate::theme::dark();
        self.native_sidebar.sync_glass(glass_opacity, glass_dark, space_tint, glass_w, hidden, window);
        let slide = slide.map(|out| crate::sidebar_slide::shift(self.sidebar_open, out, self.sidebar_w(window)));
        let sidebar = if self.sidebar_open || slide.is_some() {
            Some(if matches!(self.view, View::Settings | View::Trash) {
                div().flex_none().h_full().when_some(self.space_sidebar_bg(window), |d, bg| d.bg(bg)).child(self.render_settings_sidebar(window, cx)).into_any_element()
            } else {
                self.render_sidebar(window, cx)
            })
        } else { None };
        let sidebar = sidebar.map(|s| if inset_top + inset_bottom > 0. { div().flex_none().h_full().pt(px(inset_top)).pb(px(if keyboard > 0. { 0. } else { inset_bottom })).child(s).into_any_element() } else { s });
        let mut row_menu = self.render_row_menu(window, cx);
        row_menu.extend(self.render_cloud_pop(cx));
        if cx.has_global::<crate::cloud::Cloud>() { self.sync_conflicts(cx); }
        let resize = (self.sidebar_open && slide.is_none()).then(|| self.render_resize_handle(window, cx));
        let resize_overlay = self.render_resize_overlay(cx);
        let folder_drag_overlay = self.render_folder_drag_overlay(window, cx);
        let card_drag_overlay = self.render_card_drag_overlay(window, cx);
        let file_drop = self.render_file_drop(window, cx);
        let create_menu = self.render_create_menu(window, cx);
        let crumb_menu = self.render_crumb_menu(cx);
        let search = self.render_search(window, cx);
        let doc_menu = self.render_doc_menu(cx);
        let doc_info = self.render_doc_info(window, cx);
        let comments_page = self.render_comments_page(window, cx);
        let assets_page = self.render_assets_page(window, cx);
        let vault_switch = self.render_vault_switch(cx);
        let gdrive_browser = crate::cloud::ui::storage::render_folder_browser(&self.dialog_focus, cx);
        let app_import = self.render_app_import_dialog(cx);
        let local_backup_mgr = self.render_local_backup_manager(cx);
        let e2ee_recover = self.render_e2ee_recover(window, cx);
        let history = self.render_history(window, cx);
        let nav_mouse = canvas(|bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal), {
            let view = cx.entity().downgrade();
            move |_, hitbox: Hitbox, window, _| {
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && hitbox.is_hovered(window)
                        && let Some(dir) = crate::nav_history::dir_for(ev.button) {
                        let _ = view.update(cx, |w, cx| if !w.layer_open(window) { w.go(dir, window, cx); window.prevent_default(); cx.stop_propagation(); });
                    }
                });
            }
        }).absolute().inset_0();
        self.dialog_focus.sync(self.export_md.is_some() || self.doc_info.is_some() || self.import_apps.is_some() || self.web_clipper.is_some() || self.comments_page.is_some() || self.assets_page.is_some() || self.vault_switch.is_some() || self.app_import.is_some() || self.local_backup_mgr.is_some() || self.crypto_dialog.is_some() || self.mdz_conflict.is_some() || crate::cloud::ui::storage::folder_browser_open(cx), window, cx);
        let confirm = self.render_confirm(window, cx);
        let crypto_dialog = self.render_crypto_dialog(window, cx);
        let mdz_conflict = self.render_mdz_conflict(cx);
        let avatar_crop = self.render_avatar_crop(cx);
        let trash_menu = self.render_trash_menu(cx);
        let page_menus = self.render_page_menus(window, cx);
        let theme_menu = self.render_theme_menu(window, cx);
        let lang_menu = self.render_lang_menu(window, cx);
        let pref_menu = self.render_pref_menu(window, cx);
        let font_menu = self.render_font_menu(window, cx);
        let toast = crate::design::toast::toaster(window, cx);
        let forced_update = crate::update::prompt(window, cx);
        let mode_menu = self.render_mode_menu(cx);
        let tab_menu = self.render_tab_menu(cx);
        let divider_drag = self.render_divider_overlay(cx);
        let tiled = !self.focus_mode.on();
        let behind = self.begin_panes(tiled, window, cx);
        let main = self.render_main(window, cx);
        let main = self.end_panes(main, behind, window, cx);
        let move_dlg = self.render_move_dialog(cx);
        let export_md = self.render_export_md(cx);
        let import_apps = self.render_import_apps(cx);
        if !matches!(self.confirm, Some(Confirm::SaveFailed)) && self.after_save.is_none() {
            self.recover_clipper_after_save_cancel();
        }
        let web_clipper = self.render_web_clipper(window, cx);
        let whole_glass = crate::theme::note_glass_active();
        let paned = self.tabs.strip() || self.tabs.split();
        let page = self.page_color();
        let under_keyboard = (keyboard > 0.).then(|| div().absolute().bottom_0().right_0().left(px(self.sidebar_room(window))).h(px(keyboard)).bg(page));
        crate::loading::drawn(cx);
        let load = crate::loading::phase(cx);
        if load.moving() { window.request_animation_frame(); }
        let cover = crate::loading::cover(cx);
        let covers = cover > 0. && if load.loading() { matches!(self.view, View::Default | View::Folder) } else { self.load_cover && load.moving() };
        let load_layer = covers.then(|| {
            let (counts, line) = cx.try_global::<crate::loading::Load>().map(|l| (l.counts(), l.line())).unwrap_or_default();
            crate::loading::note_layer(load, cover, crate::loading::t(cx), counts, line)
                .on_drop(cx.listener(|w, paths: &ExternalPaths, window, cx| w.file_drop_paths(paths.paths().to_vec(), window, cx)))
        });
        let note = crate::regions::part(div().id("note"), &self.parts.page, &self.focus).relative().flex_1().min_w_0().h_full().pt(px(inset_top)).flex()
            .when(atmo_active || !(whole_glass && paned && inset_top <= 0.), |d| d.bg(page))
            .shadow(crate::design::shadow::plane())
            .child(main)
            .when((whole_glass || atmo_active) && sidebar_visible, |d| d.child(div().absolute().top_0().bottom_0().left_0().w(px(1.)).bg(Theme::note_glass_divider())))
            .when_some(slide, |d, x| d.left(px(x)))
            .on_mouse_down(MouseButton::Left, cx.listener(|w, _, window, cx| {
                if w.view == View::Doc && w.sidebar_keys(window, cx) && let Some(ed) = &w.editor { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); }
            }))
            .when(matches!(self.view, View::Default | View::Folder), |d| d
                .on_drag_move(cx.listener(|w, ev: &DragMoveEvent<ExternalPaths>, _, cx| w.file_drag_move(ev, cx)))
                .on_drop(cx.listener(|w, paths: &ExternalPaths, window, cx| w.file_dropped(paths, window, cx))))
            .children(file_drop)
            .children(load_layer)
            .children(history);
        let win_bg = crate::theme::window_surface(glass_opacity, glass_dark, crate::theme::glass(), crate::native_header::has_liquid_glass(), is_fs, space_tint);
        crate::design::focus::root(div()
            .id("workspace")
            .key_context("Workspace"))
            .on_action(cx.listener(|w, _: &crate::editor::keymap::SelectAll, window, cx| {
                if w.select_sidebar_all(window, cx) { cx.stop_propagation(); } else { cx.propagate(); }
            }))
            .capture_action(cx.listener(|w, _: &crate::editor::keymap::Undo, window, cx| w.capture_file_history(false, window, cx)))
            .capture_action(cx.listener(|w, _: &crate::editor::keymap::Redo, window, cx| w.capture_file_history(true, window, cx)))
            .track_focus(&self.focus)
            .on_mouse_down(MouseButton::Left, cx.listener(|w, _, window, cx| {
                if w.view == View::Doc && w.editor.as_ref().is_some_and(|e| e.read(cx).focus.is_focused(window)) { window.prevent_default(); }
            }))
            .relative()
            .size_full()
            .pb(px(keyboard))
            .flex()
            .when(atmo_active, |d| d.bg(rgb(atmo.backdrop_hex(glass_dark))))
            .when(!atmo_active && !whole_glass, |d| d.bg(win_bg))
            .when_some(atmo.image_path(), |d, path| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .child(img(path).size_full().object_fit(ObjectFit::Cover))
                        .children(atmo.scrim_color(glass_dark).map(|scrim| div().absolute().inset_0().bg(scrim))),
                )
            })
            .font_family(theme::ui_family())
            .text_color(Theme::text())
            .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, window, cx| w.track_sidebar_press(ev, window, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|w, _, window, cx| { if w.tabs.drop.take().is_some() { cx.notify(); } w.finish_sidebar_click(window, cx) }))
            .on_action(cx.listener(|w, _: &CloseWindow, window, cx| w.close_window(window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::CloseTab, window, cx| w.close_front_tab(window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::NewTab, window, cx| { w.new_tab(None, true, window, cx); }))
            .on_action(cx.listener(|w, _: &crate::tabs::ReopenClosedTab, window, cx| w.reopen_closed_tab(window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::NextTab, window, cx| w.step_tab(true, window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::PreviousTab, window, cx| w.step_tab(false, window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectTab1, window, cx| w.select_tab(Some(0), window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectTab2, window, cx| w.select_tab(Some(1), window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectTab3, window, cx| w.select_tab(Some(2), window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectTab4, window, cx| w.select_tab(Some(3), window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectTab5, window, cx| w.select_tab(Some(4), window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectTab6, window, cx| w.select_tab(Some(5), window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectTab7, window, cx| w.select_tab(Some(6), window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectTab8, window, cx| w.select_tab(Some(7), window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::SelectLastTab, window, cx| w.select_tab(None, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace1, window, cx| w.switch_space_slot(0, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace2, window, cx| w.switch_space_slot(1, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace3, window, cx| w.switch_space_slot(2, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace4, window, cx| w.switch_space_slot(3, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace5, window, cx| w.switch_space_slot(4, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace6, window, cx| w.switch_space_slot(5, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace7, window, cx| w.switch_space_slot(6, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace8, window, cx| w.switch_space_slot(7, window, cx)))
            .on_action(cx.listener(|w, _: &crate::shortcuts::SwitchSpace9, window, cx| w.switch_space_slot(8, window, cx)))
            .on_action(cx.listener(|w, _: &crate::tabs::CloseOtherTabs, window, cx| { let t = w.tabs.front(); w.close_tabs_but(t, false, window, cx) }))
            .on_action(cx.listener(|w, _: &crate::tabs::SplitRight, window, cx| { let p = w.tabs.focus; w.split_pane(p, crate::tabs::Zone::Right, None, window, cx) }))
            .on_action(cx.listener(|w, _: &crate::tabs::SplitDown, window, cx| { let p = w.tabs.focus; w.split_pane(p, crate::tabs::Zone::Bottom, None, window, cx) }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .on_action(cx.listener(|w, _: &OpenSettings, _, cx| w.show_view(View::Settings, cx)))
            .on_action(cx.listener(|w, _: &OpenAbout, _, cx| w.open_settings(crate::settings::Page::About, cx)))
            .on_action(cx.listener(|w, _: &CheckForUpdates, _, cx| { w.open_settings(crate::settings::Page::About, cx); crate::update::check(true, cx); }))
            .on_action(cx.listener(|w, _: &crate::nav_history::GoBack, window, cx| w.go(crate::nav_history::Dir::Back, window, cx)))
            .on_action(cx.listener(|w, _: &crate::nav_history::GoForward, window, cx| w.go(crate::nav_history::Dir::Forward, window, cx)))
            .on_action(cx.listener(|w, _: &crate::nav_history::GoUp, window, cx| w.go_up(window, cx)))
            .on_action(cx.listener(|w, _: &NewDoc, window, cx| w.new_doc(window, cx)))
            .on_action(cx.listener(|w, _: &ImportDoc, window, cx| w.open_import(window, cx)))
            .on_action(cx.listener(|w, _: &OpenFile, window, cx| w.open_file_dialog(window, cx)))
            .on_action(cx.listener(|w, _: &OpenFolder, window, cx| w.open_folder_dialog(window, cx)))
            .on_action(cx.listener(|w, _: &ImportFolder, window, cx| w.open_import_folder(window, cx)))
            .on_action(cx.listener(|w, _: &ImportFromApps, window, cx| w.open_import_apps(None, window, cx)))
            .on_action(cx.listener(|w, _: &ClipWebPage, window, cx| w.open_web_clipper(None, window, cx)))
            .on_action(cx.listener(|w, _: &crate::focus::ToggleFocus, window, cx| w.toggle_focus(window, cx)))
            .on_action(cx.listener(|w, _: &crate::regions::FocusNextPart, window, cx| w.focus_part(true, window, cx)))
            .on_action(cx.listener(|w, _: &crate::regions::FocusPrevPart, window, cx| w.focus_part(false, window, cx)))
            .on_action(cx.listener(|w, _: &ToggleSidebar, window, cx| {
                if w.focus_mode.on() { w.leave_focus(window, cx); w.set_sidebar(true, cx); return; }
                let open = !w.sidebar_open;
                w.set_sidebar(open, cx);
            }))
            .on_action(cx.listener(|w, _: &RevealInSidebar, window, cx| w.reveal_current(window, cx)))
            .on_action(cx.listener(|w, _: &crate::copy_path::CopyPath, _, cx| w.copy_current_path(false, cx)))
            .on_action(cx.listener(|w, _: &crate::copy_path::CopyRelativePath, _, cx| w.copy_current_path(true, cx)))
            .on_action(cx.listener(|w, _: &FindInDoc, window, cx| w.find_in_doc(false, window, cx)))
            .on_action(cx.listener(|w, _: &ReplaceInDoc, window, cx| {
                let replace = !w.reading();
                w.find_in_doc(replace, window, cx)
            }))
            .on_action(cx.listener(|w, _: &crate::modes::EditMode, window, cx| w.set_mode(false, window, cx)))
            .on_action(cx.listener(|w, _: &crate::modes::ReadMode, window, cx| w.set_mode(true, window, cx)))
            .on_action(cx.listener(|w, _: &crate::typewriter::ToggleTypewriter, _, cx| w.set_typewriter(!crate::settings::typewriter(), true, cx)))
            .on_action(cx.listener(|w, _: &crate::editor::vim::ToggleVim, _, cx| w.toggle_vim(cx)))
            .on_action(cx.listener(|w, _: &crate::zoom::ZoomInText, window, cx| w.zoom_text(Some(true), window, cx)))
            .on_action(cx.listener(|w, _: &crate::zoom::ZoomOutText, window, cx| w.zoom_text(Some(false), window, cx)))
            .on_action(cx.listener(|w, _: &crate::zoom::ResetTextZoom, window, cx| w.zoom_text(None, window, cx)))
            .on_action(cx.listener(|w, _: &crate::typewriter::ToggleParagraphFocus, _, cx| w.set_paragraph_focus(!crate::settings::paragraph_focus(), true, cx)))
            .on_action(cx.listener(|w, _: &crate::modes::ToggleShortcuts, _, cx| {
                w.shortcuts = !w.shortcuts;
                cx.notify();
            }))
            .on_action(cx.listener(|w, _: &crate::modes::ToggleOutline, _, cx| w.toggle_outline(cx)))
            .on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                if (w.theme_menu.is_some() && w.theme_menu_key(&ev.keystroke.key, cx)) || (w.lang_menu.is_some() && w.lang_menu_key(&ev.keystroke.key, cx))
                    || (w.pref_menu.is_some() && w.pref_menu_key(&ev.keystroke.key, cx)) {
                    crate::design::focus::eat_key_up();
                    cx.stop_propagation();
                    return;
                }
                if w.view != View::Settings && w.focus.is_focused(window) && w.tree_key(&ev.keystroke, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() && w.handle_escape_bubble(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|w, _: &crate::editor::keymap::Escape, window, cx| {
                if w.handle_escape_capture(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|w, _: &crate::board::keys::Escape, window, cx| {
                if w.handle_escape_capture(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                if crate::update::blocking(cx) {
                    if ev.keystroke.key == "enter" { crate::update::install(cx); }
                    cx.stop_propagation();
                    return;
                }
                let undo = ev.keystroke.modifiers.secondary(cx) && matches!(ev.keystroke.key.as_str(), "z" | "y");
                if w.store.file_task_busy() || (w.file_history.busy && !undo) { cx.stop_propagation(); return; }
                let plain_esc = ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified();
                if plain_esc && w.preview.is_some() {
                    w.exit_preview(cx); cx.stop_propagation(); return;
                }
                if plain_esc && w.version_rename.is_some() {
                    w.finish_version_rename(false, window, cx); cx.stop_propagation(); return;
                }
                if plain_esc && w.history.is_some() {
                    w.close_history(cx); cx.stop_propagation(); return;
                }
                if plain_esc && w.has_card_drag() {
                    w.cancel_card_drag(cx); cx.stop_propagation(); return;
                }
                if plain_esc && (w.folder_drag.active.is_some() || w.folder_drag.pins.active.is_some()) {
                    w.end_folder_drag(true, cx); cx.stop_propagation(); return;
                }
                if w.record_shortcut(ev, cx) { return; }
                if plain_esc && w.handle_escape_capture(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|w, _: &FocusSearch, window, cx| {
                if w.search_open { w.close_search(window, cx); } else { w.open_search(window, cx); }
                cx.stop_propagation();
            }))
            .children(under_keyboard)
            .children(sidebar.map(|s| crate::regions::part(div().flex_none().h_full(), &self.parts.sidebar, &self.focus)
                .when(atmo_active, |d| d.bg(atmo.sidebar_surface(glass_dark, glass_opacity)))
                .when(!atmo_active && whole_glass, |d| d.bg(Theme::window()))
                .when_some(slide, |d, x| if self.sidebar_open { d.relative().left(px(x)) } else { d.absolute().top_0().left(px(x - self.sidebar_w(window))) })
                .child(s)))
            .when_some(slide.filter(|x| *x < 0.), |d, x| d.child(div().absolute().top_0().right_0().h_full().w(px(-x)).bg(page)))
            .child(note)
            .child(nav_mouse)
            .children(resize)
            .children(crate::ui::window_controls(window).and_then(|c| if !self.focus_mode.on() { Some(c) } else { let o = self.focus_mode.opacity(); (o > 0.).then(|| c.opacity(o)) }))
            .children(row_menu)
            .children(doc_menu)
            .children(mode_menu)
            .children(tab_menu)
            .children(divider_drag)
            .child(self.tab_drag_watch())
            .children(doc_info)
            .children(comments_page)
            .children(assets_page)
            .children(vault_switch)
            .children(gdrive_browser)
            .children(app_import)
            .children(local_backup_mgr)
            .children(e2ee_recover)
            .children(trash_menu)
            .children(page_menus)
            .children(theme_menu)
            .children(lang_menu)
            .children(pref_menu)
            .children(font_menu)
            .children(confirm)
            .children(crypto_dialog)
            .children(mdz_conflict)
            .children(avatar_crop)
            .children(move_dlg)
            .children(export_md)
            .children(import_apps)
            .children(web_clipper)
            .children(search)
            .children(resize_overlay)
            .children(folder_drag_overlay)
            .when(self.file_history.busy || self.store.file_task_busy(), |d| d.child(deferred(div().id("file-history-pending").absolute().inset_0().occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())).with_priority(20)))
            .children(card_drag_overlay)
            .children(create_menu)
            .children(crumb_menu)
            .children(forced_update)
            .children(toast)
            .children(crate::devtools::frame_probe())
            .into_any_element()
    }
}

enum CryptoUnlockResult {
    Doc(String, String, fdl_core::doc_crypto::Zeroizing<[u8; 32]>),
    Folder(String, fdl_core::doc_crypto::Zeroizing<[u8; 32]>),
}

enum CryptoOpDone {
    EncryptedDoc(String, fdl_core::doc_crypto::Zeroizing<[u8; 32]>),
    EncryptedFolder(String, fdl_core::doc_crypto::Zeroizing<[u8; 32]>),
    UnlockedDoc(String, String, fdl_core::doc_crypto::Zeroizing<[u8; 32]>),
    UnlockedFolder(String, fdl_core::doc_crypto::Zeroizing<[u8; 32]>),
    ChangedDoc(String, String, fdl_core::doc_crypto::Zeroizing<[u8; 32]>),
    ChangedFolder(String, fdl_core::doc_crypto::Zeroizing<[u8; 32]>),
    RemovedDoc(String, String),
    RemovedFolder(String),
}

impl Workspace {
    pub(crate) fn autosave_in_use(&mut self, blur: bool, cx: &mut Context<Self>) {
        self.save_task = None;
        if self.preview.is_some() || !self.unsaved {
            return;
        }
        self.land_markdown_rest(cx);
        if self.autosave.busy() {
            self.finish_save_job(cx);
            if !self.unsaved {
                return;
            }
        }
        let eligible = crate::shared_store::autosave::can_autosave_off_thread(&self.store)
            && (!blur || crate::shared_store::autosave::blur_saves_off_thread())
            && !self.tree_writes_pending()
            && self.current.as_deref().is_some_and(|id| {
                self.mdz.get(id).is_none()
                    && !self.store.is_locked(id)
                    && !self.store.is_encrypted(id)
                    && self.store.kind(id) != crate::store::DocKind::Table
            });
        if !eligible {
            self.flush_in_use(cx);
            return;
        }
        self.start_off_thread_autosave(false, cx);
    }

    fn start_off_thread_autosave(&mut self, slowly: bool, cx: &mut Context<Self>) {
        if self.preview.is_some() || !self.unsaved {
            return;
        }
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            self.unsaved = false;
            return;
        };
        ed.update(cx, |e, cx| { e.save_table_notes(cx); e.save_board_notes(cx); e.save_embeds(cx); });
        self.flush_folder_tables(cx);
        crate::table::flush_all(cx);
        match self.autosave.copy(&ed, slowly, cx) {
            crate::shared_store::autosave::Copied::Later(delay) => {
                let wait = if delay.is_zero() { Duration::from_millis(1) } else { delay };
                self.autosave_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |w, cx| w.start_off_thread_autosave(true, cx));
                }));
            }
            crate::shared_store::autosave::Copied::Copy(copy, generation) => {
                let job = self.store.with(Some(&id), |s| Ok(s.save_job(&id, move || copy.make()))).ok().flatten();
                let Some(job) = job else {
                    self.flush_in_use(cx);
                    return;
                };
                let (ticket, prep) = self.autosave.start(id, ed, generation, job, cx);
                self.autosave_task = Some(cx.spawn(async move |this, cx| {
                    prep.await;
                    enum Step { Stale, Fallback, Write(Task<()>) }
                    let step = this.update(cx, |w, cx| {
                        if !w.autosave.is(&ticket) {
                            return Step::Stale;
                        }
                        match w.autosave.ready(&w.store, cx) {
                            Some(task) => Step::Write(task),
                            None => Step::Fallback,
                        }
                    });
                    match step {
                        Ok(Step::Write(write_task)) => {
                            write_task.await;
                            let _ = this.update(cx, |w, cx| {
                                if w.autosave.is(&ticket) {
                                    w.apply_landed_save(cx);
                                }
                            });
                        }
                        Ok(Step::Fallback) => {
                            let _ = this.update(cx, |w, cx| {
                                if w.unsaved {
                                    w.flush_in_use(cx);
                                }
                            });
                        }
                        Ok(Step::Stale) | Err(_) => {}
                    }
                }));
            }
        }
    }

    pub(crate) fn finish_save_job(&mut self, cx: &mut Context<Self>) {
        let _keep = self.autosave_task.take();
        self.apply_landed_save(cx);
    }

    fn apply_landed_save(&mut self, cx: &mut Context<Self>) {
        if let Some(landed) = self.autosave.finish_save_job(&self.store, self.current.as_deref(), self.editor.as_ref(), cx) {
            self.handle_landed_save(landed, cx);
        }
    }

    fn handle_landed_save(&mut self, landed: crate::shared_store::autosave::Landed, cx: &mut Context<Self>) {
        match landed.done {
            Some((row, Ok((meta, name_due)))) => {
                if name_due {
                    self.queue_tree_write(
                        crate::tree_writes::TreeWrite::Rename(crate::tree_writes::PendingRename {
                            id: landed.id.clone(),
                            title: row.title.trim().to_string(),
                            gesture: None,
                        }),
                        cx,
                    );
                }
                if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == landed.id) {
                    e.title = row.title.clone();
                    e.icon = row.icon.clone();
                    e.body = row.body.into();
                    e.reminders = row.reminders;
                    e.links = row.links;
                    e.tags = row.tags;
                    e.aliases = row.aliases;
                    e.meta = self.store.as_row(&landed.id, meta.clone());
                }
                if let Some(top) = self.store.top_of(&landed.id) {
                    let _ = self.store.update_favorite_meta(&top, &landed.id, row.title, row.icon);
                }
                self.store.saved(&landed.id);
                if let Some(p) = self.store.file_path(&landed.id) {
                    crate::cloud::Cloud::saved(&p, cx);
                }
                if meta.markdown || self.store.nests() {
                    for peer in Self::other_workspaces(cx) {
                        let w = peer.read(cx);
                        if w.unsaved
                            && w.current.as_ref().is_some_and(|c| self.store.same_file(c, &landed.id))
                            && w.preview.is_none()
                            && w.editor.as_ref().is_some_and(|e| e.read(cx).core.committed_doc().as_ref() == landed.ed.read(cx).core.committed_doc().as_ref())
                        {
                            peer.update(cx, |w, cx| {
                                w.unsaved = false;
                                w.dirty_since = None;
                                w.save_task = None;
                                w.status = SaveStatus::Saved;
                                cx.notify();
                            });
                        }
                    }
                }
                self.parked_unsaved(&landed.id, &[], false);
                for peer in Self::other_workspaces(cx) {
                    peer.update(cx, |w, _| w.parked_unsaved(&landed.id, &[], false));
                }
                if landed.here {
                    self.sync_links(cx);
                    if meta.local() {
                        let mut eds: Vec<_> = self.all_editors().into_iter().filter(|e| e != &landed.ed).collect();
                        for peer in Self::other_workspaces(cx) {
                            eds.extend(peer.read(cx).all_editors());
                        }
                        for e in eds {
                            e.update(cx, |e, cx| e.files_changed(cx));
                        }
                    }
                    landed.ed.update(cx, |e, cx| {
                        e.modified = meta.modified;
                        cx.notify();
                    });
                    if landed.clean {
                        self.status = SaveStatus::Saved;
                        self.unsaved = false;
                        self.dirty_since = None;
                    }
                }
                self.sort();
                self.take_outside_merge(&landed.id, cx);
                cx.notify();
            }
            Some((_, Err(e))) if landed.here => {
                if !self.handle_lock_error(&e, &landed.id, false, cx) && !self.handle_crypto_error(&e, cx) {
                    self.status = SaveStatus::Failed(crate::localized_format!("保存失败：{}", "Could not save: {}", crate::settings::diagnostic(&e.to_string())));
                } else {
                    self.status = SaveStatus::Failed(crate::settings::diagnostic(&e.to_string()));
                }
                cx.notify();
            }
            Some((_, Err(_))) | None => {
                if landed.retry && landed.here && self.unsaved {
                    self.flush_in_use(cx);
                }
            }
        }
    }

    fn start_markdown_rest(
        &mut self,
        id: String,
        editor: Entity<Editor>,
        first_blocks: usize,
        rest: crate::store::MarkdownRest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slot: MarkdownRestSlot = std::sync::Arc::new((std::sync::Mutex::new(None), std::sync::Condvar::new()));
        let bg_slot = slot.clone();
        let bg = cx.background_spawn(async move {
            let taken = rest.take(true);
            *bg_slot.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(taken);
            bg_slot.1.notify_all();
        });
        let fg = cx.spawn_in(window, async move |this, cx| {
            bg.await;
            let _ = this.update_in(cx, |w, window, cx| w.land_markdown_rest_in(Some(window), cx));
        });
        self.markdown_rest = Some(PendingMarkdownRest { id, editor, slot, first_blocks, _task: fg });
    }

    pub(crate) fn land_markdown_rest(&mut self, cx: &mut Context<Self>) {
        self.land_markdown_rest_in(None, cx);
    }

    fn land_markdown_rest_in(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(pending) = self.markdown_rest.take() else { return };
        let clear_loading = |ed: &Entity<Editor>, cx: &mut Context<Self>| {
            ed.update(cx, |e, cx| {
                if e.loading_more {
                    e.loading_more = false;
                    cx.notify();
                }
            });
        };
        let taken = {
            let (lock, cvar) = &*pending.slot;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            while guard.is_none() {
                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            guard.take().flatten()
        };
        let Some((whole_doc, whole_gaps)) = taken else { clear_loading(&pending.editor, cx); return };
        let Ok(whole_doc) = self.store.finish_markdown_rest(&pending.id, whole_doc) else { clear_loading(&pending.editor, cx); return };
        if self.current.as_deref() != Some(pending.id.as_str()) || self.editor.as_ref() != Some(&pending.editor) {
            clear_loading(&pending.editor, cx);
            return;
        }
        match plan_markdown_rest(whole_doc.blocks.len(), pending.first_blocks, self.unsaved) {
            MarkdownRestPlan::AppendTail => {
                let tail: Vec<_> = whole_doc.blocks.into_iter().skip(pending.first_blocks).collect();
                let tail_gaps: Vec<usize> = whole_gaps.into_iter().skip(pending.first_blocks).collect();
                pending.editor.update(cx, |e, cx| {
                    e.loading_more = false;
                    let prefix_len = e.core.doc.blocks.len();
                    e.append_loaded_blocks(tail);
                    if e.markdown {
                        e.tight_blocks.extend(crate::editor::tight_markdown_tail_blocks(
                            &e.core.doc.blocks,
                            prefix_len,
                            &tail_gaps,
                        ));
                    }
                    e.refresh_find(false, cx);
                    cx.notify();
                });
            }
            MarkdownRestPlan::ReplaceWhole => {
                let mut core = crate::editor::core::Core::new(whole_doc);
                core.markdown = true;
                pending.editor.update(cx, |e, cx| {
                    e.loading_more = false;
                    e.tight_blocks = crate::editor::tight_markdown_blocks(&core.doc.blocks, &whole_gaps);
                    e.receive_markdown(&core, cx);
                });
            }
            MarkdownRestPlan::KeepEdited => {
                pending.editor.update(cx, |e, cx| {
                    e.loading_more = false;
                    e.restore_top = None;
                    e.refresh_find(false, cx);
                    cx.notify();
                });
            }
        }
        let core = pending.editor.read(cx).core.clone();
        for ed in self.parked_editors(&pending.id) {
            ed.update(cx, |e, cx| e.receive_markdown(&core, cx));
        }
        for pw in Self::other_workspaces(cx) {
            let (cur_ed, parked) = pw.update(cx, |w, cx| {
                w.drop_markdown_rest(&pending.id, cx);
                let cur = w.editor.clone().filter(|_| w.preview.is_none() && w.current.as_deref().is_some_and(|c| w.store.same_file(c, &pending.id)));
                (cur, w.parked_editors(&pending.id))
            });
            if let Some(ed) = cur_ed {
                ed.update(cx, |e, cx| e.receive_markdown(&core, cx));
            }
            for ed in parked {
                ed.update(cx, |e, cx| e.receive_markdown(&core, cx));
            }
        }
        if let Some(window) = window {
            if let Some((hit_id, (term, line, nth))) = self.pending_search_hit.take() {
                if hit_id == pending.id {
                    pending.editor.update(cx, |e, cx| e.reveal_body_hit(&term, Some((&line, nth)), window, cx));
                } else {
                    self.pending_search_hit = Some((hit_id, (term, line, nth)));
                }
            }
            if let Some((open_id, ord)) = self.pending_open_at.take() {
                if open_id == pending.id {
                    self.scroll_open_editor_to_ordinal(&open_id, ord, window, cx);
                } else {
                    self.pending_open_at = Some((open_id, ord));
                }
            }
        }
        cx.notify();
    }

    fn render_mdz_conflict(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.mdz_conflict.clone()?;
        let id_ok = id.clone();
        let ws_esc = cx.entity().downgrade();
        let dialog = crate::design::Dialog::new("mdz-conflict-dialog")
            .keys(&self.dialog_focus, move |_, cx| { let _ = ws_esc.update(cx, |w, cx| { w.mdz_conflict = None; cx.notify(); }); }, None::<fn(&mut Window, &mut App)>)
            .w(px(440.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(cx.listener(|w, _, _, cx| { w.mdz_conflict = None; cx.notify(); }))
            .title(crate::settings::tr("MDZ 文件已被外部修改", "The .mdz file was modified externally"))
            .description(crate::settings::tr(
                "磁盘上的 .mdz 文件在打开后已被其他程序修改。是否覆盖保存你的修改？",
                "The .mdz file on disk was changed by another program since you opened it. Overwrite it with your changes?",
            ))
            .footer(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        crate::design::Button::outline("mdz-conflict-cancel")
                            .label(crate::settings::tr("取消", "Cancel"))
                            .on_click(cx.listener(|w, _, _, cx| { w.mdz_conflict = None; cx.notify(); })),
                    )
                    .child(
                        crate::design::Button::destructive("mdz-conflict-overwrite")
                            .label(crate::settings::tr("覆盖保存", "Overwrite"))
                            .on_click(cx.listener(move |w, _, _, cx| w.force_save_mdz(&id_ok, cx))),
                    ),
            );
        Some(deferred(crate::design::scrim().child(dialog)).with_priority(5).into_any_element())
    }

    fn force_save_mdz(&mut self, id: &str, cx: &mut Context<Self>) {
        self.mdz_conflict = None;
        let is_active = self.current.as_deref() == Some(id);
        let ed = if is_active {
            self.editor.clone()
        } else {
            self.parked_editors(id).into_iter().next()
        };
        let Some(ed) = ed else {
            cx.notify();
            return;
        };
        let doc = ed.read(cx).core.committed_doc().into_owned();
        let lib_dir = self.store.folder_dir(None);
        match self.mdz.save_doc_force(id, &doc, lib_dir.as_deref()) {
            Some(Ok(_)) => {
                let now = crate::time::now();
                if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
                    e.title = doc.title.text.clone();
                    e.icon = doc.icon.clone();
                    e.body = doc.plain_text().into();
                    e.meta.modified = now;
                }
                ed.update(cx, |e, cx| { e.modified = now; cx.notify(); });
                if is_active {
                    self.status = SaveStatus::Saved;
                    self.unsaved = false;
                    self.dirty_since = None;
                } else {
                    self.parked_unsaved(id, &[], false);
                }
                self.show_toast(crate::settings::tr("已保存", "Saved"), cx);
            }
            Some(Err(e)) => {
                let msg = crate::localized_format!("保存失败：{}", "Could not save: {}", crate::settings::diagnostic(&e.to_string()));
                if is_active { self.status = SaveStatus::Failed(msg.clone()); }
                self.show_toast_kind(ToastKind::Error, &msg, cx);
            }
            None => {}
        }
        cx.notify();
    }

    pub(crate) fn toggle_lock(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        if on {
            self.flush_all_unsaved(cx);
            for peer in Self::other_workspaces(cx) {
                peer.update(cx, |w, cx| { w.flush_all_unsaved(cx); });
            }
        }
        match self.store.set_locked(id, on) {
            Ok(()) => {
                let entries = self.store.list();
                self.sync_peers(cx, &entries, None);
                self.entries.set(entries);
                self.sort();
                crate::table::refresh_locks(cx);
                self.sync_active_editor_lock(cx);
                for peer in Self::other_workspaces(cx) {
                    peer.update(cx, |w, cx| w.sync_active_editor_lock(cx));
                }
                self.show_toast_with(crate::lock_ui::locked_status_toast(on), cx);
                cx.notify();
            }
            Err(e) => {
                if !self.handle_lock_error(&e, id, false, cx) {
                    self.show_toast_kind(ToastKind::Error, &crate::settings::diagnostic(&e.to_string()), cx);
                }
            }
        }
    }

    pub(crate) fn toggle_top_lock(&mut self, key: &str, on: bool, cx: &mut Context<Self>) {
        if on {
            self.flush_all_unsaved(cx);
            for peer in Self::other_workspaces(cx) {
                peer.update(cx, |w, cx| { w.flush_all_unsaved(cx); });
            }
        }
        match self.store.set_top_locked(key, on) {
            Ok(()) => {
                let entries = self.store.list();
                self.sync_peers(cx, &entries, None);
                self.entries.set(entries);
                self.sort();
                crate::table::refresh_locks(cx);
                self.sync_active_editor_lock(cx);
                for peer in Self::other_workspaces(cx) {
                    peer.update(cx, |w, cx| w.sync_active_editor_lock(cx));
                }
                self.show_toast_with(crate::lock_ui::locked_status_toast(on), cx);
                cx.notify();
            }
            Err(e) => {
                self.show_toast_kind(ToastKind::Error, &crate::settings::diagnostic(&e.to_string()), cx);
            }
        }
    }

    pub(crate) fn unlock_target(&mut self, id: &str, by: &fdl_core::lock::LockedBy, cx: &mut Context<Self>) {
        match by {
            fdl_core::lock::LockedBy::Own => self.toggle_lock(id, false, cx),
            fdl_core::lock::LockedBy::Folder(fid) => self.toggle_lock(fid, false, cx),
            fdl_core::lock::LockedBy::Top => {
                if let Some(key) = crate::shared_store::top_of_row(id).map(str::to_string).or_else(|| self.store.top_of(id)) {
                    self.toggle_top_lock(&key, false, cx);
                }
            }
        }
    }

    pub(crate) fn sync_active_editor_lock(&mut self, cx: &mut Context<Self>) {
        if let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) {
            let locked = self.store.is_locked(&id);
            let ro_meta = self.entries.iter().find(|e| e.id == id).is_some_and(|e| e.meta.reading || e.meta.html());
            ed.update(cx, |e, cx| {
                e.locked = locked;
                if e.board_file || e.table_file {
                    e.set_read_only(locked, cx);
                } else {
                    e.set_read_only(locked || ro_meta, cx);
                }
                e.sync_aux_locks(cx);
            });
        }
        for (pid, ped) in self.parked_pages_open() {
            let locked = self.store.is_locked(&pid);
            let ro_meta = self.entries.iter().find(|e| e.id == pid).is_some_and(|e| e.meta.reading || e.meta.html());
            ped.update(cx, |e, cx| {
                e.locked = locked;
                if e.board_file || e.table_file {
                    e.set_read_only(locked, cx);
                } else {
                    e.set_read_only(locked || ro_meta, cx);
                }
                e.sync_aux_locks(cx);
            });
        }
    }

    pub(crate) fn show_locked_refused(&mut self, id: &str, by: &fdl_core::lock::LockedBy, cx: &mut Context<Self>) {
        let folder_name = self.store.locked_folder_name(id, by);
        let ws = cx.entity().downgrade();
        let target_id = id.to_string();
        let by_click = by.clone();
        self.show_toast_with(
            crate::lock_ui::refused_locked_toast(by, &folder_name, move |_, cx| {
                let _ = ws.update(cx, |w, cx| w.unlock_target(&target_id, &by_click, cx));
            }),
            cx,
        );
    }

    pub(crate) fn handle_lock_error(&mut self, err: &anyhow::Error, id: &str, is_delete: bool, cx: &mut Context<Self>) -> bool {
        let Some(le) = fdl_core::lock::LockedError::from_anyhow(err) else { return false };
        let is_folder = self.entries.iter().any(|e| e.id == id && e.meta.folder.is_some());
        if is_delete && is_folder && le.by == fdl_core::lock::LockedBy::Own {
            self.show_toast_with(crate::lock_ui::locked_child_blocks_delete_toast(le), cx);
        } else {
            self.show_locked_refused(id, &le.by, cx);
        }
        true
    }

    pub(crate) fn open_move_checked(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        for id in &ids {
            let row = self.row_of(id);
            if let Some(by) = self.store.lock_of(&row) {
                self.show_locked_refused(&row, &by, cx);
                return;
            }
            if let Err(e) = self.store.ensure_none_locked_in(&row)
                && self.handle_lock_error(&e, &row, false, cx)
            {
                return;
            }
        }
        self.open_move(ids, window, cx);
    }

    pub(crate) fn new_child_checked(&mut self, parent: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(by) = self.store.lock_of(parent) {
            self.show_locked_refused(parent, &by, cx);
            return;
        }
        self.new_child(parent, window, cx);
    }

    pub(crate) fn handle_crypto_error(&mut self, err: &anyhow::Error, cx: &mut Context<Self>) -> bool {
        let Some(ce) = err.downcast_ref::<fdl_core::doc_crypto::CryptoError>() else { return false };
        self.show_toast_kind(ToastKind::Error, &crate::crypto_ui::crypto_error_message(ce), cx);
        true
    }

    pub(crate) fn resolve_crypto_target(&self, target: crate::crypto_ui::CryptoTarget) -> crate::crypto_ui::CryptoTarget {
        let crate::crypto_ui::CryptoTarget::Document { ref id, .. } = target else {
            return target;
        };
        if let Some(p) = self.store.file_path(id)
            && let Ok(Some(info)) = fdl_core::doc_crypto::inspect_file(&p)
            && info.mode == fdl_core::doc_crypto::EnvelopeMode::Standalone
        {
            return target;
        }
        let Some((vdir, _)) = self.store.enclosing_vault(id) else {
            return target;
        };
        if let Some(entry) = self.entries.iter().find(|e| {
            e.meta.folder.is_some() && self.store.dir_of_folder_row(&e.id).as_deref() == Some(vdir.as_path())
        }) {
            return crate::crypto_ui::CryptoTarget::Folder {
                id: entry.id.clone(),
                name: display_title(&entry.title),
            };
        }
        if let Some((key, name, _, _)) = self.store.top_folders().into_iter().find(|(_, _, p, _)| p.as_path() == vdir.as_path()) {
            return crate::crypto_ui::CryptoTarget::Folder {
                id: crate::shared_store::top_row(&key),
                name,
            };
        }
        target
    }

    pub(crate) fn crypto_menu_items(&self, target: crate::crypto_ui::CryptoTarget, cx: &Context<Self>) -> Vec<crate::design::MenuItem> {
        let target = self.resolve_crypto_target(target);
        let id = target.id();
        let encrypted = self.store.is_encrypted(id);
        let unlocked = self.store.is_unlocked(id);
        let is_folder = target.is_folder();
        let ws1 = cx.entity().downgrade();
        let ws2 = ws1.clone();
        let ws3 = ws1.clone();
        let ws4 = ws1.clone();
        let ws5 = ws1.clone();
        let t1 = target.clone();
        let t2 = target.clone();
        let t3 = target.clone();
        let t4 = target.clone();
        let t5 = target;
        crate::crypto_ui::build_encrypt_menu_items(
            is_folder,
            encrypted,
            unlocked,
            move |window, cx| {
                let _ = ws1.update(cx, |w, cx| {
                    w.doc_menu = false;
                    w.doc_sub = None;
                    w.row_menu = None;
                    w.open_crypto_dialog(crate::crypto_ui::CryptoDialogKind::SetPassword, t1.clone(), window, cx);
                });
            },
            move |window, cx| {
                let _ = ws2.update(cx, |w, cx| {
                    w.doc_menu = false;
                    w.doc_sub = None;
                    w.row_menu = None;
                    w.open_crypto_dialog(crate::crypto_ui::CryptoDialogKind::Unlock, t2.clone(), window, cx);
                });
            },
            move |window, cx| {
                let _ = ws3.update(cx, |w, cx| {
                    w.doc_menu = false;
                    w.doc_sub = None;
                    w.row_menu = None;
                    w.lock_crypto_target(t3.clone(), window, cx);
                });
            },
            move |window, cx| {
                let _ = ws4.update(cx, |w, cx| {
                    w.doc_menu = false;
                    w.doc_sub = None;
                    w.row_menu = None;
                    w.open_crypto_dialog(crate::crypto_ui::CryptoDialogKind::ChangePassword, t4.clone(), window, cx);
                });
            },
            move |window, cx| {
                let _ = ws5.update(cx, |w, cx| {
                    w.doc_menu = false;
                    w.doc_sub = None;
                    w.row_menu = None;
                    w.open_crypto_dialog(crate::crypto_ui::CryptoDialogKind::RemovePassword, t5.clone(), window, cx);
                });
            },
        )
    }

    fn show_locked_doc_screen(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_save_job(cx);
        self.land_markdown_rest(cx);
        if let Some(ed) = self.editor.as_ref() {
            ed.update(cx, |e, cx| e.close_locked_crypto_aux(cx));
        }
        if let Some(previous) = self.current.take()
            && self.document_peers(&previous, window, cx).is_empty()
        {
            self.store.forget_loaded(&previous);
        }
        self.editor = None;
        self.editor_sub = None;
        self.opening = None;
        self.downloading = None;
        self.preloaded = None;
        self.unsaved = false;
        self.save_task = None;
        self.dirty_since = None;
        self.current = Some(id.to_string());
        self.current_encrypted = Some((id.to_string(), true));
        self.view = View::Doc;
        self.status = SaveStatus::Idle;
        let title = self.entries.iter().find(|e| e.id == id).map(|e| display_title(&e.title)).unwrap_or_default();
        let vault = self.store.enclosing_vault(id);
        let in_folder = vault.is_some();
        let folder_name = vault.as_ref().and_then(|(d, _)| d.file_name().and_then(|n| n.to_str()).map(str::to_string));
        let target = crate::crypto_ui::CryptoTarget::Document { id: id.to_string(), title };
        let screen = crate::crypto_ui::LockedDocScreen::new(target, in_folder, folder_name, window, cx);
        let sub = cx.subscribe_in(&screen.password_field, window, |this, _, ev: &TextFieldEvent, window, cx| match ev {
            TextFieldEvent::Submit => this.submit_locked_screen(window, cx),
            TextFieldEvent::Changed => {
                if let Some(s) = this.locked_screen.as_mut() { s.set_error(None); }
                cx.notify();
            }
            _ => {}
        });
        self.locked_screen = Some(screen);
        self.locked_screen_subs = vec![sub];
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        self.mode_menu = false;
        cx.notify();
    }

    fn render_locked_doc_screen(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let screen = self.locked_screen.as_ref().filter(|s| self.current.as_deref() == Some(s.target.id()))?;
        let ws_sub = cx.entity().downgrade();
        let ws_rev = ws_sub.clone();
        Some(screen.render(
            window,
            cx,
            move |window, cx| {
                let _ = ws_sub.update(cx, |w, cx| w.submit_locked_screen(window, cx));
            },
            move |_, cx| {
                let _ = ws_rev.update(cx, |w, cx| {
                    if let Some(s) = w.locked_screen.as_mut() { s.toggle_reveal(cx); }
                    cx.notify();
                });
            },
        ))
    }

    fn submit_locked_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = self.locked_screen.as_mut() else { return };
        if screen.busy { return; }
        let password = match screen.take_password(cx) {
            Ok(p) => p,
            Err(_) => { cx.notify(); return; }
        };
        let id = screen.target.id().to_string();
        let Some(path) = self.store.file_path(&id) else {
            screen.set_error(Some(crate::crypto_ui::crypto_error_message(&fdl_core::doc_crypto::CryptoError::InvalidPath(id))));
            cx.notify();
            return;
        };
        let doc_ctx = self.store.doc_context(&id);
        let vault = self.store.enclosing_vault(&id);
        screen.set_busy(true);
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let info = fdl_core::doc_crypto::inspect_file(&path)?.ok_or(fdl_core::doc_crypto::CryptoError::NotEncrypted)?;
            match info.mode {
                fdl_core::doc_crypto::EnvelopeMode::Standalone => {
                    let expected = doc_ctx.filter(|_| info.doc_id == id);
                    let (_plain, key) = fdl_core::doc_crypto::decrypt_file_to_memory(&path, password.as_str(), expected.as_ref())?;
                    Ok::<CryptoUnlockResult, fdl_core::doc_crypto::CryptoError>(CryptoUnlockResult::Doc(id, info.doc_id, key))
                }
                fdl_core::doc_crypto::EnvelopeMode::Folder => {
                    let (vdir, _) = vault.ok_or_else(|| fdl_core::doc_crypto::CryptoError::FolderManifestMissing(path.clone()))?;
                    let (manifest, fmk) = fdl_core::doc_crypto::unlock_folder_vault(&vdir, password.as_str())?;
                    Ok(CryptoUnlockResult::Folder(manifest.folder_id, fmk))
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |w, window, cx| match res {
                Ok(unlocked) => {
                    let target_id = match unlocked {
                        CryptoUnlockResult::Doc(id, info_id, key) => {
                            let key2 = fdl_core::doc_crypto::Zeroizing::new(*key);
                            w.store.key_cache().with(|c| {
                                c.unlock_document(id.clone(), key);
                                if info_id != id { c.unlock_document(info_id, key2); }
                            });
                            id
                        }
                        CryptoUnlockResult::Folder(fid, fmk) => {
                            w.store.key_cache().with(|c| c.unlock_folder(fid, fmk));
                            w.locked_screen.as_ref().map(|s| s.target.id().to_string()).unwrap_or_default()
                        }
                    };
                    let still_on_target = !target_id.is_empty()
                        && w.current.as_deref() == Some(target_id.as_str())
                        && w.locked_screen.as_ref().is_some_and(|s| s.target.id() == target_id);
                    if still_on_target {
                        if let Some(s) = w.locked_screen.as_mut() {
                            s.clear_password(cx);
                            s.set_busy(false);
                        }
                        w.locked_screen = None;
                        w.locked_screen_subs.clear();
                        w.try_open_in_place(&target_id, window, cx);
                    }
                    w.show_toast(crate::settings::tr("已解锁", "Unlocked"), cx);
                    cx.notify();
                }
                Err(err) => {
                    if let Some(s) = w.locked_screen.as_mut() {
                        s.set_busy(false);
                        s.set_error(Some(crate::crypto_ui::crypto_error_message(&err)));
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_crypto_dialog(
        &mut self,
        kind: crate::crypto_ui::CryptoDialogKind,
        target: crate::crypto_ui::CryptoTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.resolve_crypto_target(target);
        if kind != crate::crypto_ui::CryptoDialogKind::Unlock {
            let id = target.id().to_string();
            if let Some(by) = self.store.lock_of(&id) {
                self.show_locked_refused(&id, &by, cx);
                return;
            }
            if target.is_folder()
                && let Err(e) = self.store.ensure_none_locked_in(&id)
                && self.handle_lock_error(&e, &id, false, cx)
            {
                return;
            }
            self.flush_all_unsaved(cx);
        }
        let dlg = crate::crypto_ui::CryptoDialog::open(kind, target, window, cx);
        let fields = dlg.active_fields();
        let mut subs = vec![];
        for (idx, f) in fields.iter().enumerate() {
            let fields_tab = fields.clone();
            subs.push(cx.subscribe_in(f, window, move |this, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Submit => this.submit_crypto_dialog(window, cx),
                TextFieldEvent::Cancel => this.close_crypto_dialog(window, cx),
                TextFieldEvent::Tab if fields_tab.len() > 1 => {
                    let next = &fields_tab[(idx + 1) % fields_tab.len()];
                    window.focus(&next.focus_handle(cx), cx);
                    cx.notify();
                }
                TextFieldEvent::ShiftTab if fields_tab.len() > 1 => {
                    let prev = &fields_tab[(idx + fields_tab.len() - 1) % fields_tab.len()];
                    window.focus(&prev.focus_handle(cx), cx);
                    cx.notify();
                }
                TextFieldEvent::Changed => {
                    if let Some(d) = this.crypto_dialog.as_mut() { d.set_error(None); }
                    cx.notify();
                }
                _ => {}
            }));
        }
        self.crypto_dialog = Some(dlg);
        self.crypto_dialog_subs = subs;
        cx.notify();
    }

    fn close_crypto_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.crypto_dialog.as_ref().is_some_and(|d| d.busy) {
            return;
        }
        if let Some(mut d) = self.crypto_dialog.take() {
            d.clear_fields(cx);
        }
        self.crypto_dialog_subs.clear();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn render_crypto_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dlg = self.crypto_dialog.as_ref()?;
        let ws_sub = cx.entity().downgrade();
        let ws_can = ws_sub.clone();
        let ws_rev = ws_sub.clone();
        let callbacks = crate::crypto_ui::CryptoDialogCallbacks {
            on_submit: Rc::new(move |window, cx| {
                let _ = ws_sub.update(cx, |w, cx| w.submit_crypto_dialog(window, cx));
            }),
            on_cancel: Rc::new(move |window, cx| {
                let _ = ws_can.update(cx, |w, cx| w.close_crypto_dialog(window, cx));
            }),
            on_toggle_reveal: Rc::new(move |_, cx| {
                let _ = ws_rev.update(cx, |w, cx| {
                    if let Some(d) = w.crypto_dialog.as_mut() { d.toggle_reveal(cx); }
                    cx.notify();
                });
            }),
        };
        Some(deferred(dlg.render(window, cx, &self.dialog_focus, callbacks)).with_priority(5).into_any_element())
    }

    fn submit_crypto_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dlg) = self.crypto_dialog.as_mut() else { return };
        if dlg.busy { return; }
        let submit = match dlg.validate_and_extract(cx) {
            Ok(s) => s,
            Err(_) => { cx.notify(); return; }
        };
        let target_id = match &submit {
            crate::crypto_ui::CryptoSubmit::SetPassword { target, .. }
            | crate::crypto_ui::CryptoSubmit::Unlock { target, .. }
            | crate::crypto_ui::CryptoSubmit::ChangePassword { target, .. }
            | crate::crypto_ui::CryptoSubmit::RemovePassword { target, .. } => target.id().to_string(),
        };
        let is_folder = match &submit {
            crate::crypto_ui::CryptoSubmit::SetPassword { target, .. }
            | crate::crypto_ui::CryptoSubmit::Unlock { target, .. }
            | crate::crypto_ui::CryptoSubmit::ChangePassword { target, .. }
            | crate::crypto_ui::CryptoSubmit::RemovePassword { target, .. } => target.is_folder(),
        };
        let is_mutating = !matches!(submit, crate::crypto_ui::CryptoSubmit::Unlock { .. });
        let mut guard = None;
        if is_mutating {
            if let Some(by) = self.store.lock_of(&target_id) {
                self.show_locked_refused(&target_id, &by, cx);
                return;
            }
            if is_folder
                && let Err(e) = self.store.ensure_none_locked_in(&target_id)
                && self.handle_lock_error(&e, &target_id, false, cx)
            {
                return;
            }
            let mut ok = self.flush_all_unsaved(cx);
            for peer in Self::other_workspaces(cx) {
                ok &= peer.update(cx, |w, cx| w.flush_all_unsaved(cx));
            }
            if !ok {
                if let Some(d) = self.crypto_dialog.as_mut() {
                    d.set_error(Some(crate::settings::text("保存失败").to_string()));
                }
                cx.notify();
                return;
            }
            let Some(g) = self.store.begin_file_task() else { return };
            guard = Some(g);
        }
        let file_path = (!is_folder).then(|| self.store.file_path(&target_id)).flatten();
        let doc_ctx = (!is_folder).then(|| self.store.doc_context(&target_id)).flatten();
        let vault = (!is_folder).then(|| self.store.enclosing_vault(&target_id)).flatten();
        let folder_dir = is_folder.then(|| self.store.dir_of_folder_row(&target_id)).flatten();
        let folder_id_hint = crate::shared_store::top_of_row(&target_id).unwrap_or(&target_id).to_string();
        if let Some(d) = self.crypto_dialog.as_mut() {
            d.set_busy(true);
        }
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            use fdl_core::doc_crypto::*;
            let params = KdfParams::default();
            match submit {
                crate::crypto_ui::CryptoSubmit::SetPassword { target, password } => match target {
                    crate::crypto_ui::CryptoTarget::Document { id, .. } => {
                        let path = file_path.ok_or_else(|| CryptoError::InvalidPath(id.clone()))?;
                        let ctx = doc_ctx.ok_or_else(|| CryptoError::InvalidPath(id.clone()))?;
                        let key = encrypt_file_atomic(&path, password.as_str(), &ctx, params)?;
                        Ok::<CryptoOpDone, CryptoError>(CryptoOpDone::EncryptedDoc(id, key))
                    }
                    crate::crypto_ui::CryptoTarget::Folder { id, .. } => {
                        let dir = folder_dir.ok_or(CryptoError::InvalidPath(id))?;
                        let (_rep, fmk) = encrypt_folder_recursive(&dir, &folder_id_hint, password.as_str(), params)?;
                        let manifest = read_folder_manifest(&dir)?;
                        Ok(CryptoOpDone::EncryptedFolder(manifest.folder_id, fmk))
                    }
                },
                crate::crypto_ui::CryptoSubmit::Unlock { target, password } => match target {
                    crate::crypto_ui::CryptoTarget::Document { id, .. } => {
                        let path = file_path.ok_or_else(|| CryptoError::InvalidPath(id.clone()))?;
                        let info = inspect_file(&path)?.ok_or(CryptoError::NotEncrypted)?;
                        match info.mode {
                            EnvelopeMode::Standalone => {
                                let expected = doc_ctx.filter(|_| info.doc_id == id);
                                let (_plain, key) = decrypt_file_to_memory(&path, password.as_str(), expected.as_ref())?;
                                Ok(CryptoOpDone::UnlockedDoc(id, info.doc_id, key))
                            }
                            EnvelopeMode::Folder => {
                                let (vdir, _) = vault.ok_or_else(|| CryptoError::FolderManifestMissing(path.clone()))?;
                                let (manifest, fmk) = unlock_folder_vault(&vdir, password.as_str())?;
                                Ok(CryptoOpDone::UnlockedFolder(manifest.folder_id, fmk))
                            }
                        }
                    }
                    crate::crypto_ui::CryptoTarget::Folder { id, .. } => {
                        let dir = folder_dir.ok_or(CryptoError::InvalidPath(id))?;
                        let (manifest, fmk) = unlock_folder_vault(&dir, password.as_str())?;
                        Ok(CryptoOpDone::UnlockedFolder(manifest.folder_id, fmk))
                    }
                },
                crate::crypto_ui::CryptoSubmit::ChangePassword { target, old_password, new_password } => match target {
                    crate::crypto_ui::CryptoTarget::Document { id, .. } => {
                        let path = file_path.ok_or_else(|| CryptoError::InvalidPath(id.clone()))?;
                        let info = inspect_file(&path)?.ok_or(CryptoError::NotEncrypted)?;
                        match info.mode {
                            EnvelopeMode::Standalone => {
                                let expected = doc_ctx.filter(|_| info.doc_id == id);
                                let key = change_file_password_atomic(&path, old_password.as_str(), new_password.as_str(), expected.as_ref(), params)?;
                                Ok(CryptoOpDone::ChangedDoc(id, info.doc_id, key))
                            }
                            EnvelopeMode::Folder => {
                                Err(CryptoError::CryptoFailure("Manage folder vault password from the encrypted folder".into()))
                            }
                        }
                    }
                    crate::crypto_ui::CryptoTarget::Folder { id, .. } => {
                        let dir = folder_dir.ok_or(CryptoError::InvalidPath(id))?;
                        let fmk = change_folder_password(&dir, old_password.as_str(), new_password.as_str(), params)?;
                        let manifest = read_folder_manifest(&dir)?;
                        Ok(CryptoOpDone::ChangedFolder(manifest.folder_id, fmk))
                    }
                },
                crate::crypto_ui::CryptoSubmit::RemovePassword { target, password } => match target {
                    crate::crypto_ui::CryptoTarget::Document { id, .. } => {
                        let path = file_path.ok_or_else(|| CryptoError::InvalidPath(id.clone()))?;
                        let info = inspect_file(&path)?.ok_or(CryptoError::NotEncrypted)?;
                        match info.mode {
                            EnvelopeMode::Standalone => {
                                let expected = doc_ctx.filter(|_| info.doc_id == id);
                                decrypt_file_permanently_atomic(&path, password.as_str(), expected.as_ref())?;
                                Ok(CryptoOpDone::RemovedDoc(id, info.doc_id))
                            }
                            EnvelopeMode::Folder => {
                                Err(CryptoError::CryptoFailure("Remove folder vault encryption from the encrypted folder".into()))
                            }
                        }
                    }
                    crate::crypto_ui::CryptoTarget::Folder { id, .. } => {
                        let dir = folder_dir.ok_or(CryptoError::InvalidPath(id))?;
                        let manifest = read_folder_manifest(&dir)?;
                        decrypt_folder_recursive_permanently(&dir, password.as_str())?;
                        Ok(CryptoOpDone::RemovedFolder(manifest.folder_id))
                    }
                },
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            drop(guard);
            let _ = this.update_in(cx, |w, window, cx| match res {
                Ok(done) => {
                    let msg = match done {
                        CryptoOpDone::EncryptedDoc(id, key) => {
                            w.store.key_cache().with(|c| c.unlock_document(id.clone(), key));
                            w.store.invalidate_parsed(Some(&id));
                            crate::settings::tr("已设置密码加密", "Encryption enabled")
                        }
                        CryptoOpDone::EncryptedFolder(fid, fmk) => {
                            w.store.key_cache().with(|c| c.unlock_folder(fid, fmk));
                            w.store.invalidate_parsed(None);
                            crate::settings::tr("已设置密码加密", "Encryption enabled")
                        }
                        CryptoOpDone::UnlockedDoc(id, info_id, key) => {
                            let key2 = fdl_core::doc_crypto::Zeroizing::new(*key);
                            w.store.key_cache().with(|c| {
                                c.unlock_document(id.clone(), key);
                                if info_id != id { c.unlock_document(info_id, key2); }
                            });
                            crate::settings::tr("已解锁", "Unlocked")
                        }
                        CryptoOpDone::UnlockedFolder(fid, fmk) => {
                            w.store.key_cache().with(|c| c.unlock_folder(fid, fmk));
                            crate::settings::tr("已解锁", "Unlocked")
                        }
                        CryptoOpDone::ChangedDoc(id, info_id, key) => {
                            let key2 = fdl_core::doc_crypto::Zeroizing::new(*key);
                            w.store.key_cache().with(|c| {
                                c.unlock_document(id.clone(), key);
                                if info_id != id { c.unlock_document(info_id, key2); }
                            });
                            crate::settings::tr("加密密码已更新", "Encryption password updated")
                        }
                        CryptoOpDone::ChangedFolder(fid, fmk) => {
                            w.store.key_cache().with(|c| c.unlock_folder(fid, fmk));
                            crate::settings::tr("加密密码已更新", "Encryption password updated")
                        }
                        CryptoOpDone::RemovedDoc(id, info_id) => {
                            w.store.key_cache().with(|c| {
                                c.lock(&fdl_core::doc_crypto::KeyScope::Document(id.clone()));
                                c.lock(&fdl_core::doc_crypto::KeyScope::Document(info_id));
                            });
                            w.store.invalidate_parsed(Some(&id));
                            crate::settings::tr("已取消密码加密", "Encryption removed")
                        }
                        CryptoOpDone::RemovedFolder(fid) => {
                            w.store.key_cache().with(|c| {
                                c.lock(&fdl_core::doc_crypto::KeyScope::Folder(fid));
                            });
                            w.store.invalidate_parsed(None);
                            crate::settings::tr("已取消密码加密", "Encryption removed")
                        }
                    };
                    if let Some(mut d) = w.crypto_dialog.take() {
                        d.clear_fields(cx);
                    }
                    w.crypto_dialog_subs.clear();
                    let entries = w.store.list();
                    w.sync_peers(cx, &entries, None);
                    w.entries.set(entries);
                    w.folder_page.clear_thumbs();
                    w.search_cache.borrow_mut().clear();
                    for ed in w.all_editors() {
                        ed.update(cx, |e, cx| e.invalidate_embeds_cache(cx));
                    }
                    w.sort();
                    for peer in Self::other_workspaces(cx) {
                        peer.update(cx, |pw, cx| {
                            pw.folder_page.clear_thumbs();
                            pw.search_cache.borrow_mut().clear();
                            for ed in pw.all_editors() {
                                ed.update(cx, |e, cx| e.invalidate_embeds_cache(cx));
                            }
                            if let Some(pcur) = pw.current.clone() {
                                let enc = pw.store.is_encrypted(&pcur);
                                pw.current_encrypted = Some((pcur, enc));
                            }
                            cx.notify();
                        });
                    }
                    if let Some(cur) = w.current.clone() {
                        let enc = w.store.is_encrypted(&cur);
                        w.current_encrypted = Some((cur.clone(), enc));
                        if w.locked_screen.is_some() && w.store.is_unlocked(&cur) {
                            w.locked_screen = None;
                            w.locked_screen_subs.clear();
                            w.try_open_in_place(&cur, window, cx);
                        }
                    }
                    w.show_toast(msg, cx);
                    cx.notify();
                }
                Err(err) => {
                    if let Some(d) = w.crypto_dialog.as_mut() {
                        d.set_busy(false);
                        d.set_error(Some(crate::crypto_ui::crypto_error_message(&err)));
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn lock_crypto_target(&mut self, target: crate::crypto_ui::CryptoTarget, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.resolve_crypto_target(target);
        if !self.flush_all_unsaved(cx) {
            return;
        }
        for peer in Self::other_workspaces(cx) {
            if !peer.update(cx, |w, cx| w.flush_all_unsaved(cx)) {
                return;
            }
        }
        match &target {
            crate::crypto_ui::CryptoTarget::Document { id, .. } => {
                self.store.lock_doc_crypto(id);
                self.store.invalidate_parsed(Some(id));
            }
            crate::crypto_ui::CryptoTarget::Folder { id, .. } => {
                self.store.lock_folder_crypto(id);
                self.store.invalidate_parsed(None);
            }
        }
        self.reconcile_locked_crypto(window, cx);
        let me = window.window_handle().window_id();
        for h in cx.windows().into_iter().filter(|w| w.window_id() != me).filter_map(|w| w.downcast::<Workspace>()) {
            let _ = h.update(cx, |w, win, cx| w.reconcile_locked_crypto(win, cx));
        }
        self.show_toast(crate::settings::tr("已锁定", "Locked"), cx);
        cx.notify();
    }

    fn has_any_unsaved(&self, cx: &App) -> bool {
        self.unsaved
            || self.editor.as_ref().is_some_and(|e| e.read(cx).has_aux_unsaved(cx))
            || self.has_unsaved_folder_tables(cx)
            || self.tabs.panes.iter().any(|p| {
                p.tabs.iter().any(|t| {
                    t.state.as_ref().is_some_and(|s| {
                        s.unsaved || s.editor.as_ref().is_some_and(|e| e.read(cx).has_aux_unsaved(cx))
                    })
                })
            })
    }

    fn has_stale_unlocked_view(&self, cx: &App) -> bool {
        if let Some(cur) = self.current.as_deref()
            && self.editor.is_some()
            && self.store.is_encrypted(cur)
            && !self.store.is_unlocked(cur)
        {
            return true;
        }
        if self.editor.as_ref().is_some_and(|e| e.read(cx).has_locked_encrypted_aux(&self.store, cx)) {
            return true;
        }
        for pane in &self.tabs.panes {
            for tab in &pane.tabs {
                let Some(st) = tab.state.as_ref() else { continue };
                if let Some(pid) = st.current.as_deref()
                    && st.editor.is_some()
                    && self.store.is_encrypted(pid)
                    && !self.store.is_unlocked(pid)
                {
                    return true;
                }
                if st.editor.as_ref().is_some_and(|e| e.read(cx).has_locked_encrypted_aux(&self.store, cx)) {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn is_current_encrypted(&self) -> bool {
        self.current.as_deref().is_some_and(|id| self.current_encrypted.as_ref().is_some_and(|(cid, enc)| cid == id && *enc))
    }

    fn sync_crypto_tab_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_screen.as_ref().is_some_and(|s| self.view != View::Doc || self.current.as_deref() != Some(s.target.id()) || self.editor.is_some()) {
            self.locked_screen = None;
            self.locked_screen_subs.clear();
        }
        let Some(id) = self.current.clone() else {
            self.current_encrypted = None;
            return;
        };
        if self.current_encrypted.as_ref().is_none_or(|(cid, _)| cid != &id) {
            let enc = self.store.is_encrypted(&id);
            self.current_encrypted = Some((id.clone(), enc));
        }
        if self.view == View::Doc
            && self.editor.is_none()
            && self.opening.is_none()
            && self.downloading.is_none()
            && self.is_current_encrypted()
        {
            if !self.store.is_unlocked(&id) {
                if self.locked_screen.is_none() {
                    self.show_locked_doc_screen(&id, window, cx);
                }
            } else if !self.try_open_in_place(&id, window, cx) {
                self.current = None;
                self.current_encrypted = None;
                self.view = View::Default;
            }
        }
    }

    pub(crate) fn reconcile_locked_crypto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_page.clear_thumbs();
        self.search_cache.borrow_mut().clear();
        self.preloaded = None;
        self.close_locked_crypto_folder_tables(cx);
        if let Some(ed) = self.editor.clone() {
            ed.update(cx, |e, cx| e.close_locked_crypto_aux(cx));
        }
        let fresh = self.store.list();
        self.entries.set(fresh);
        self.sort();
        for pane in &mut self.tabs.panes {
            for tab in &mut pane.tabs {
                if let Some(st) = tab.state.as_mut() {
                    if let Some(ed) = st.editor.clone() {
                        ed.update(cx, |e, cx| e.close_locked_crypto_aux(cx));
                    }
                    if !st.unsaved
                        && let Some(pid) = &st.current
                        && self.store.is_encrypted(pid)
                        && !self.store.is_unlocked(pid)
                    {
                        self.store.forget_loaded(pid);
                        st.editor = None;
                        st.editor_sub = None;
                    }
                }
            }
        }
        if let Some(cur) = self.current.clone() {
            let enc = self.store.is_encrypted(&cur);
            self.current_encrypted = Some((cur.clone(), enc));
            if enc && !self.store.is_unlocked(&cur) && !self.unsaved {
                if self.view == View::Doc {
                    if self.locked_screen.is_none() {
                        self.show_locked_doc_screen(&cur, window, cx);
                    }
                } else {
                    if self.document_peers(&cur, window, cx).is_empty() {
                        self.store.forget_loaded(&cur);
                    }
                    self.editor = None;
                    self.editor_sub = None;
                    self.save_task = None;
                    self.dirty_since = None;
                    self.locked_screen = None;
                    self.locked_screen_subs.clear();
                }
            }
        } else {
            self.current_encrypted = None;
        }
        cx.notify();
    }
}

#[cfg(feature = "devtools")]
#[derive(Clone)]
struct SaveSafetyQa(Vec<(WindowHandle<Workspace>, String)>);
#[cfg(feature = "devtools")]
impl Global for SaveSafetyQa {}

#[cfg(feature = "devtools")]
pub(crate) async fn check_save_safety(phase: &str, cx: &mut AsyncApp) {
    use crate::model::{Document, RichText};
    let doc = |title: &str| Document { title: RichText::plain(title), ..Default::default() };
    if phase == "setup" {
        let mut store = cx.update(|cx| cx.global::<SharedStore>().clone());
        let mut windows = vec![];
        for name in ["A", "B", "C"] {
            let id = store.create_from(&doc(name)).unwrap();
            let open_id = id.clone();
            let handle = cx.update(|cx| cx.open_window(crate::devtools::parked(WindowOptions { focus: false, ..Default::default() }, cx), |window, cx| {
                cx.new(|cx| Workspace::new_document_window(Some(open_id), None, window, cx))
            })).await.unwrap();
            handle.update(cx, |ws, _, cx| {
                ws.editor.as_ref().unwrap().update(cx, |e, cx| e.receive_document(&crate::editor::core::Core::new(doc(&format!("local-{name}"))), cx));
                ws.unsaved = true;
            }).unwrap();
            if name != "C" {
                fdl_core::vfs::write(store.file_path(&id).unwrap(), crate::docxml::serialize(&doc(&format!("disk-{name}")))).unwrap();
            }
            windows.push((handle, id));
        }
        cx.update(|cx| check_save_safety_setup(windows, store, cx));
    } else {
        cx.update(check_save_safety_after);
    }
}

#[cfg(feature = "devtools")]
fn check_save_safety_setup(windows: Vec<(WindowHandle<Workspace>, String)>, store: SharedStore, cx: &mut App) {
    quit(cx);
    for (handle, _) in &windows[..2] {
        handle.update(cx, |ws, _, _| assert!(ws.unsaved && matches!(ws.confirm, Some(Confirm::SaveFailed)))).unwrap();
    }
    assert_eq!(store.load(&windows[2].1).unwrap().title.text, "local-C");
    windows[0].0.update(cx, |ws, window, cx| {
        ws.resolve_save_failed(true, window, cx);
        assert!(ws.unsaved);
        ws.confirm = None;
        ws.resolve_save_failed(false, window, cx);
        assert!(!ws.unsaved);
        assert_eq!(ws.editor.as_ref().unwrap().read(cx).core.doc.title.text, "disk-A");
    }).unwrap();
    cx.set_global(SaveSafetyQa(windows));
    eprintln!("save-safety: all windows checked; successful sibling saved; retry and reload checked");
}

#[cfg(feature = "devtools")]
fn check_save_safety_after(cx: &mut App) {
    use crate::model::{Document, RichText};
    let doc = |title: &str| Document { title: RichText::plain(title), ..Default::default() };
    let windows = cx.global::<SaveSafetyQa>().0.clone();
    windows[1].0.update(cx, |ws, window, cx| {
        assert!(ws.unsaved && matches!(ws.confirm, Some(Confirm::SaveFailed)));
        ws.after_save = None;
        ws.save_failed_copy(window, cx);
        assert!(!ws.unsaved);
        assert_eq!(ws.editor.as_ref().unwrap().read(cx).core.doc.title.text, "disk-B");
        assert!(ws.store.list().iter().any(|e| e.title.starts_with("local-B")));
    }).unwrap();
    windows[0].0.update(cx, |ws, _, cx| {
        ws.editor.as_ref().unwrap().update(cx, |e, cx| e.receive_document(&crate::editor::core::Core::new(doc("after-reload")), cx));
        ws.unsaved = true;
        assert!(ws.flush(cx));
        assert_eq!(ws.store.load(ws.current.as_ref().unwrap()).unwrap().title.text, "after-reload");
    }).unwrap();
    eprintln!("save-safety: PASS; remaining conflict blocked quit; copy preserved; edit after reload saved cleanly");
    for (handle, _) in windows { handle.update(cx, |_, window, _| window.remove_window()).unwrap(); }
}

#[cfg(test)]
mod widen_tests {
    use super::widens;
    use gpui::{point, px, size, Bounds};

    #[test]
    fn a_window_by_the_screens_right_edge_is_not_widened() {
        let b = |x: f32, w: f32| Bounds::new(point(px(x), px(0.)), size(px(w), px(800.)));
        let screen = Some(b(0., 1920.));
        assert!(widens(b(0., 500.), 260., screen), "snapped to the left: there is room");
        assert!(widens(b(1160., 500.), 260., screen), "up to the edge");
        assert!(!widens(b(1420., 500.), 260., screen), "snapped to the right");
        assert!(!widens(b(1300., 500.), 260., screen), "near it");
        assert!(widens(b(2420., 500.), 260., Some(b(1920., 1920.))), "a second screen's own edge");
        assert!(widens(b(1420., 500.), 260., None));
    }

    #[test]
    fn widening_minds_odd_screens() {
        let b = |x: f32, w: f32| Bounds::new(point(px(x), px(0.)), size(px(w), px(800.)));
        let left = Some(b(-1920., 1920.));
        assert!(widens(b(-1920., 500.), 260., left));
        assert!(!widens(b(-500., 500.), 260., left), "its right edge is the main screen's left");
        let screen = Some(b(0., 1920.));
        assert!(widens(b(1160.5, 500.), 260., screen), "half a point over is rounding");
        assert!(!widens(b(1162., 500.), 260., screen));
        assert!(!widens(b(1700., 500.), 0., screen), "past the edge already");
        assert!(!widens(b(0., 2400.), 1., screen));
    }
}

#[cfg(test)]
mod menu_tests {
    use super::{Menu, MenuItem, menu_bar};
    use crate::settings::tr;

    fn names(menus: &[Menu]) -> Vec<String> {
        fn walk(items: &[MenuItem], out: &mut Vec<String>) {
            for i in items {
                match i {
                    MenuItem::Action { name, .. } => out.push(name.to_string()),
                    MenuItem::Submenu(m) => { out.push(m.name.to_string()); walk(&m.items, out); }
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        for m in menus { out.push(m.name.to_string()); walk(&m.items, &mut out); }
        out
    }

    #[test]
    fn the_file_menu_imports_from_other_apps() {
        let file = names(&menu_bar(false));
        let at = |n: &str| file.iter().position(|d| d == n).unwrap_or_else(|| panic!("{n}"));
        assert_eq!(at(tr("从其他应用导入…", "Import from Another App…")), at(tr("导入文件夹…", "Import Folder…")) + 1);
        assert!(!file.iter().any(|d| d == "导入思源笔记…" || d == "Import from SiYuan…"), "思源笔记 is one of the apps now");
        assert_eq!(at(tr("导入文件夹…", "Import Folder…")), at(tr("导入为文档…", "Import as Document…")) + 1);
    }

    #[test]
    fn markdown_menus_leave_out_what_markdown_cannot_keep() {
        let (doc, md) = (names(&menu_bar(false)), names(&menu_bar(true)));
        let gone = [tr("提醒", "Reminder"), tr("下划线", "Underline"), tr("对齐", "Align"), tr("左对齐", "Align left"), tr("居中对齐", "Align center"), tr("右对齐", "Align right")];
        for n in gone { assert!(doc.iter().any(|d| d == n) && !md.iter().any(|d| d == n), "{n}"); }
        assert_eq!(doc.into_iter().filter(|d| !gone.contains(&d.as_str())).collect::<Vec<_>>(), md);
    }
}

#[cfg(test)]
mod header_status_tests {
    use super::{HeaderStatusTone, SaveStatus, resolve_header_status};
    use crate::cloud::ui::storage::StorageStatusSnapshot;
    use fdl_core::remote::cloud::status::SyncState;

    #[test]
    fn header_status_covers_local_cloud_storage_and_show_toggle() {
        let now = fdl_core::time::local_to_unix(2026, 12, 17, 15, 30) as u64;
        let today = fdl_core::time::local_to_unix(2026, 12, 17, 14, 5) as u64;
        let yesterday = fdl_core::time::local_to_unix(2026, 12, 16, 9, 7) as u64;

        let local = resolve_header_status(&SaveStatus::Saved, false, true, None, None, now);
        assert_eq!(local.text, "Saved");
        assert_eq!(local.tip, "View version history");
        assert_eq!(local.tone, HeaderStatusTone::Muted);

        let saving = resolve_header_status(&SaveStatus::Saving, true, true, None, None, now);
        assert_eq!(saving.text, "Saving…");

        let unsaved = resolve_header_status(&SaveStatus::Idle, true, true, None, None, now);
        assert_eq!(unsaved.text, "Unsaved");

        let err = resolve_header_status(&SaveStatus::Failed("Disk full".into()), true, true, None, None, now);
        assert_eq!(err.text, "Disk full");
        assert_eq!(err.tone, HeaderStatusTone::Error);
        assert!(err.save_error);

        let snap = StorageStatusSnapshot {
            any_syncing: false,
            any_error: false,
            any_protect_aborted: false,
            latest_success_at: Some(today),
            enabled_count: 1,
            first_error: None,
        };
        let synced = resolve_header_status(&SaveStatus::Saved, false, true, Some(&snap), None, now);
        assert_eq!(synced.text, "Saved to cloud · 14:05");
        assert_eq!(synced.tip, "View version history");

        let hidden = resolve_header_status(&SaveStatus::Saved, false, false, Some(&snap), None, now);
        assert_eq!(hidden.text, "Saved");

        let cf_prev = SyncState::Synced { at: yesterday * 1000 };
        let cf_synced = resolve_header_status(&SaveStatus::Saved, false, true, None, Some(&cf_prev), now);
        assert_eq!(cf_synced.text, "Saved to cloud · 12-16 09:07");

        let failed_snap = StorageStatusSnapshot {
            any_syncing: false,
            any_error: true,
            any_protect_aborted: false,
            latest_success_at: Some(today),
            enabled_count: 1,
            first_error: Some("S3 · network timeout".into()),
        };
        let failed = resolve_header_status(&SaveStatus::Saved, false, true, Some(&failed_snap), None, now);
        assert_eq!(failed.text, "Sync failed · last 14:05");
        assert_eq!(failed.tone, HeaderStatusTone::Error);
        assert!(failed.tip.contains("View version history") && failed.tip.contains("S3 · network timeout"));

        let waiting_snap = StorageStatusSnapshot {
            any_syncing: false,
            any_error: false,
            any_protect_aborted: false,
            latest_success_at: None,
            enabled_count: 1,
            first_error: None,
        };
        let waiting = resolve_header_status(&SaveStatus::Saved, false, true, Some(&waiting_snap), None, now);
        assert_eq!(waiting.text, "Saved locally");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartAction {
    OpenSpaceFolder,
    KeepRestored,
    ShowEmpty,
}

pub(crate) fn resolve_start_action(start_folder: bool, has_active_folder: bool, restored_tabs: bool) -> StartAction {
    if start_folder {
        if has_active_folder { StartAction::OpenSpaceFolder } else { StartAction::ShowEmpty }
    } else if restored_tabs {
        StartAction::KeepRestored
    } else {
        StartAction::ShowEmpty
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkspaceEscapeCapture {
    pub preview: bool,
    pub version_rename: bool,
    pub history: bool,
    pub card_drag: bool,
    pub folder_drag: bool,
    pub confirm: bool,
    pub web_clipper: bool,
    pub modal_dialog: bool,
    pub e2ee_recover: bool,
    pub move_dlg: bool,
    pub search_open: bool,
    pub rename: bool,
    pub unfocused_dialog: bool,
    pub space_editor: bool,
    pub cloud_pop: bool,
    pub list_menu: bool,
    pub unfocused_popover: bool,
    pub shortcuts: bool,
    pub batch: bool,
    pub focus_mode_outside_page: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkspaceEscapeBubble {
    pub view: View,
    pub settings_filter_focused: bool,
    pub focus_mode: bool,
    pub has_active_content: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceEscapeAction {
    None,
    ExitPreview,
    CancelVersionRename,
    CloseHistory,
    CancelCardDrag,
    CancelFolderDrag,
    CancelConfirm,
    WebClipper,
    CloseModal,
    CloseE2eeRecover,
    CloseMoveDialog,
    CloseSearch,
    CancelRename,
    CloseUnfocusedDialog,
    CloseSpaceEditor,
    CloseCloudPop,
    CloseListMenus,
    ClosePopovers,
    CloseShortcuts,
    ClearBatch,
    LeaveFocus,
    CloseSettings,
    DismissView,
}

pub(crate) fn resolve_workspace_escape_capture(s: WorkspaceEscapeCapture) -> WorkspaceEscapeAction {
    if s.preview {
        WorkspaceEscapeAction::ExitPreview
    } else if s.version_rename {
        WorkspaceEscapeAction::CancelVersionRename
    } else if s.history {
        WorkspaceEscapeAction::CloseHistory
    } else if s.card_drag {
        WorkspaceEscapeAction::CancelCardDrag
    } else if s.folder_drag {
        WorkspaceEscapeAction::CancelFolderDrag
    } else if s.confirm {
        WorkspaceEscapeAction::CancelConfirm
    } else if s.web_clipper {
        WorkspaceEscapeAction::WebClipper
    } else if s.modal_dialog {
        WorkspaceEscapeAction::CloseModal
    } else if s.e2ee_recover {
        WorkspaceEscapeAction::CloseE2eeRecover
    } else if s.move_dlg {
        WorkspaceEscapeAction::CloseMoveDialog
    } else if s.search_open {
        WorkspaceEscapeAction::CloseSearch
    } else if s.rename {
        WorkspaceEscapeAction::CancelRename
    } else if s.unfocused_dialog {
        WorkspaceEscapeAction::CloseUnfocusedDialog
    } else if s.space_editor {
        WorkspaceEscapeAction::CloseSpaceEditor
    } else if s.cloud_pop {
        WorkspaceEscapeAction::CloseCloudPop
    } else if s.list_menu {
        WorkspaceEscapeAction::CloseListMenus
    } else if s.unfocused_popover {
        WorkspaceEscapeAction::ClosePopovers
    } else if s.shortcuts {
        WorkspaceEscapeAction::CloseShortcuts
    } else if s.batch {
        WorkspaceEscapeAction::ClearBatch
    } else if s.focus_mode_outside_page {
        WorkspaceEscapeAction::LeaveFocus
    } else {
        WorkspaceEscapeAction::None
    }
}

pub(crate) fn page_view_holds_escape(editor_holds_focus: bool, board_open: bool, table_block_open: bool) -> bool {
    editor_holds_focus || board_open || table_block_open
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsFilterCancelAction {
    ClearQuery,
    BlurToWorkspace,
}

pub(crate) fn resolve_settings_filter_cancel(has_query: bool) -> SettingsFilterCancelAction {
    if has_query { SettingsFilterCancelAction::ClearQuery } else { SettingsFilterCancelAction::BlurToWorkspace }
}

pub(crate) fn resolve_workspace_escape_bubble(s: WorkspaceEscapeBubble) -> WorkspaceEscapeAction {
    if (s.view == View::Settings && !s.settings_filter_focused) || s.view == View::Trash {
        WorkspaceEscapeAction::CloseSettings
    } else if s.focus_mode {
        WorkspaceEscapeAction::LeaveFocus
    } else if s.has_active_content && matches!(s.view, View::Doc | View::Folder) {
        WorkspaceEscapeAction::DismissView
    } else {
        WorkspaceEscapeAction::None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkdownRestPlan {
    AppendTail,
    ReplaceWhole,
    KeepEdited,
}

fn plan_markdown_rest(whole_blocks: usize, first_blocks: usize, unsaved: bool) -> MarkdownRestPlan {
    if whole_blocks >= first_blocks {
        MarkdownRestPlan::AppendTail
    } else if unsaved {
        MarkdownRestPlan::KeepEdited
    } else {
        MarkdownRestPlan::ReplaceWhole
    }
}

#[cfg(test)]
mod empty_pane_and_escape_tests {
    use super::{
        StartAction, View, WorkspaceEscapeAction as A, WorkspaceEscapeBubble as B, WorkspaceEscapeCapture as C,
        resolve_start_action, resolve_workspace_escape_bubble, resolve_workspace_escape_capture,
    };

    #[test]
    fn default_launch_shows_empty_pane_without_forcing_first_doc_or_folder() {
        assert_eq!(resolve_start_action(false, true, false), StartAction::ShowEmpty);
        assert_eq!(resolve_start_action(false, false, false), StartAction::ShowEmpty);
        assert_eq!(resolve_start_action(false, true, true), StartAction::KeepRestored);
        assert_eq!(resolve_start_action(true, true, false), StartAction::OpenSpaceFolder);
        assert_eq!(resolve_start_action(true, false, false), StartAction::ShowEmpty);
    }

    #[test]
    fn workspace_escape_capture_prioritizes_transient_ui_and_modals() {
        let clean = C::default();
        assert_eq!(resolve_workspace_escape_capture(clean), A::None);
        assert_eq!(resolve_workspace_escape_capture(C { focus_mode_outside_page: true, ..clean }), A::LeaveFocus);
        assert_eq!(resolve_workspace_escape_capture(C { batch: true, focus_mode_outside_page: true, ..clean }), A::ClearBatch);
        assert_eq!(resolve_workspace_escape_capture(C { shortcuts: true, batch: true, ..clean }), A::CloseShortcuts);
        assert_eq!(resolve_workspace_escape_capture(C { unfocused_popover: true, shortcuts: true, ..clean }), A::ClosePopovers);
        assert_eq!(resolve_workspace_escape_capture(C { list_menu: true, unfocused_popover: true, ..clean }), A::CloseListMenus);
        assert_eq!(resolve_workspace_escape_capture(C { cloud_pop: true, list_menu: true, ..clean }), A::CloseCloudPop);
        assert_eq!(resolve_workspace_escape_capture(C { space_editor: true, cloud_pop: true, ..clean }), A::CloseSpaceEditor);
        assert_eq!(resolve_workspace_escape_capture(C { unfocused_dialog: true, space_editor: true, ..clean }), A::CloseUnfocusedDialog);
        assert_eq!(resolve_workspace_escape_capture(C { rename: true, unfocused_dialog: true, ..clean }), A::CancelRename);
        assert_eq!(resolve_workspace_escape_capture(C { search_open: true, rename: true, ..clean }), A::CloseSearch);
        assert_eq!(resolve_workspace_escape_capture(C { move_dlg: true, search_open: true, ..clean }), A::CloseMoveDialog);
        assert_eq!(resolve_workspace_escape_capture(C { e2ee_recover: true, move_dlg: true, ..clean }), A::CloseE2eeRecover);
        assert_eq!(resolve_workspace_escape_capture(C { modal_dialog: true, e2ee_recover: true, ..clean }), A::CloseModal);
        assert_eq!(resolve_workspace_escape_capture(C { web_clipper: true, modal_dialog: true, ..clean }), A::WebClipper);
        assert_eq!(resolve_workspace_escape_capture(C { confirm: true, web_clipper: true, ..clean }), A::CancelConfirm);
        assert_eq!(resolve_workspace_escape_capture(C { folder_drag: true, confirm: true, ..clean }), A::CancelFolderDrag);
        assert_eq!(resolve_workspace_escape_capture(C { card_drag: true, folder_drag: true, ..clean }), A::CancelCardDrag);
        assert_eq!(resolve_workspace_escape_capture(C { history: true, card_drag: true, ..clean }), A::CloseHistory);
        assert_eq!(resolve_workspace_escape_capture(C { version_rename: true, history: true, ..clean }), A::CancelVersionRename);
        assert_eq!(resolve_workspace_escape_capture(C { preview: true, version_rename: true, ..clean }), A::ExitPreview);
    }

    #[test]
    fn workspace_escape_bubble_dismisses_active_doc_or_folder_only_when_clean() {
        assert_eq!(
            resolve_workspace_escape_bubble(B { view: View::Doc, settings_filter_focused: false, focus_mode: false, has_active_content: true }),
            A::DismissView
        );
        assert_eq!(
            resolve_workspace_escape_bubble(B { view: View::Folder, settings_filter_focused: false, focus_mode: false, has_active_content: true }),
            A::DismissView
        );
        assert_eq!(
            resolve_workspace_escape_bubble(B { view: View::Default, settings_filter_focused: false, focus_mode: false, has_active_content: false }),
            A::None
        );
        assert_eq!(
            resolve_workspace_escape_bubble(B { view: View::Doc, settings_filter_focused: false, focus_mode: true, has_active_content: true }),
            A::LeaveFocus
        );
        assert_eq!(
            resolve_workspace_escape_bubble(B { view: View::Settings, settings_filter_focused: false, focus_mode: false, has_active_content: false }),
            A::CloseSettings
        );
        assert_eq!(
            resolve_workspace_escape_bubble(B { view: View::Settings, settings_filter_focused: true, focus_mode: false, has_active_content: false }),
            A::None
        );
        assert_eq!(
            resolve_workspace_escape_bubble(B { view: View::Trash, settings_filter_focused: false, focus_mode: false, has_active_content: false }),
            A::CloseSettings
        );

        let (mut focused, mut query) = (true, true);
        let mut closed = false;
        for _ in 0..4 {
            if focused {
                match super::resolve_settings_filter_cancel(query) {
                    super::SettingsFilterCancelAction::ClearQuery => query = false,
                    super::SettingsFilterCancelAction::BlurToWorkspace => focused = false,
                }
            } else if resolve_workspace_escape_bubble(B { view: View::Settings, settings_filter_focused: focused, focus_mode: false, has_active_content: false }) == A::CloseSettings {
                closed = true;
                break;
            }
        }
        assert!(closed && !focused && !query);
    }

    #[test]
    fn inline_table_or_child_focus_inside_page_prevents_premature_focus_mode_capture() {
        assert!(super::page_view_holds_escape(true, false, false));
        assert!(super::page_view_holds_escape(false, true, false));
        assert!(super::page_view_holds_escape(false, false, true));
        assert!(!super::page_view_holds_escape(false, false, false));

        let clean = C::default();
        assert_eq!(
            resolve_workspace_escape_capture(C {
                focus_mode_outside_page: !super::page_view_holds_escape(true, false, false),
                ..clean
            }),
            A::None
        );
        assert_eq!(
            resolve_workspace_escape_capture(C {
                focus_mode_outside_page: !super::page_view_holds_escape(false, false, false),
                ..clean
            }),
            A::LeaveFocus
        );
    }

    #[test]
    fn markdown_rest_plan_preserves_unsaved_edits_when_whole_doc_shrinks() {
        use super::{MarkdownRestPlan as P, plan_markdown_rest};
        assert_eq!(plan_markdown_rest(120, 50, false), P::AppendTail);
        assert_eq!(plan_markdown_rest(120, 50, true), P::AppendTail);
        assert_eq!(plan_markdown_rest(50, 50, true), P::AppendTail);
        assert_eq!(plan_markdown_rest(40, 50, false), P::ReplaceWhole);
        assert_eq!(plan_markdown_rest(40, 50, true), P::KeepEdited);
    }
}
