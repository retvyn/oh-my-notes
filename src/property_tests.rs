use crate::app::{
    StartAction, View, WorkspaceEscapeAction, WorkspaceEscapeBubble, WorkspaceEscapeCapture,
    page_view_holds_escape, resolve_start_action, resolve_workspace_escape_bubble,
    resolve_workspace_escape_capture,
};
use crate::editor::view::{
    EditorEscapeAction, EditorEscapeState, EditorEscapeStep, ScrollIntent,
    escape_step_scroll_intent, md_preview_escape_target_in, resolve_editor_escape,
    resolve_editor_escape_with_pro,
};
use crate::editor::{code_name, equation_numbers, tight_markdown_blocks};
use crate::highlight::{spans, styled_spans};
use crate::local_backup::{
    INTERVAL_HOURS, MAX_COUNTS, interval_index, is_auto_backup_due, max_count_index,
    max_count_option,
};
use crate::sidebar::space_editor::{
    apply_space_emoji, apply_space_symbol, clear_space_icon, has_custom_space_icon,
    palette_page_for_spec,
};
use crate::tree_keys::tree_step;
use crate::web_clipper::{ClipFormState, ClipId, DestOption, extract_clipboard_url, resolve_folder_hint};
use fdl_core::docxml;
use fdl_core::editor::core::{Core, Pos, Selection};
use fdl_core::editor::vim::{Operator, PendingPrefix, VimKey, VimMode, VimState};
use fdl_core::lang;
use fdl_core::top_folders::SpaceMeta;
use std::collections::HashSet;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }

    fn gen_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    fn pick<'a, T>(&mut self, slice: &'a [T]) -> &'a T {
        &slice[self.gen_range(slice.len())]
    }
}

fn capture_popcount(c: WorkspaceEscapeCapture) -> usize {
    [
        c.preview,
        c.version_rename,
        c.history,
        c.card_drag,
        c.folder_drag,
        c.confirm,
        c.web_clipper,
        c.modal_dialog,
        c.e2ee_recover,
        c.move_dlg,
        c.search_open,
        c.rename,
        c.unfocused_dialog,
        c.space_editor,
        c.cloud_pop,
        c.list_menu,
        c.unfocused_popover,
        c.shortcuts,
        c.batch,
        c.focus_mode_outside_page,
    ]
    .into_iter()
    .filter(|&b| b)
    .count()
}

fn apply_capture_action(c: &mut WorkspaceEscapeCapture, a: WorkspaceEscapeAction) {
    match a {
        WorkspaceEscapeAction::ExitPreview => c.preview = false,
        WorkspaceEscapeAction::CancelVersionRename => c.version_rename = false,
        WorkspaceEscapeAction::CloseHistory => c.history = false,
        WorkspaceEscapeAction::CancelCardDrag => c.card_drag = false,
        WorkspaceEscapeAction::CancelFolderDrag => c.folder_drag = false,
        WorkspaceEscapeAction::CancelConfirm => c.confirm = false,
        WorkspaceEscapeAction::WebClipper => c.web_clipper = false,
        WorkspaceEscapeAction::CloseModal => c.modal_dialog = false,
        WorkspaceEscapeAction::CloseE2eeRecover => c.e2ee_recover = false,
        WorkspaceEscapeAction::CloseMoveDialog => c.move_dlg = false,
        WorkspaceEscapeAction::CloseSearch => c.search_open = false,
        WorkspaceEscapeAction::CancelRename => c.rename = false,
        WorkspaceEscapeAction::CloseUnfocusedDialog => c.unfocused_dialog = false,
        WorkspaceEscapeAction::CloseSpaceEditor => c.space_editor = false,
        WorkspaceEscapeAction::CloseCloudPop => c.cloud_pop = false,
        WorkspaceEscapeAction::CloseListMenus => c.list_menu = false,
        WorkspaceEscapeAction::ClosePopovers => c.unfocused_popover = false,
        WorkspaceEscapeAction::CloseShortcuts => c.shortcuts = false,
        WorkspaceEscapeAction::ClearBatch => c.batch = false,
        WorkspaceEscapeAction::LeaveFocus => c.focus_mode_outside_page = false,
        WorkspaceEscapeAction::None
        | WorkspaceEscapeAction::CloseSettings
        | WorkspaceEscapeAction::DismissView => {}
    }
}

#[test]
fn prop_workspace_escape_priority_lattice_empty_pane_and_convergence() {
    let mut rng = Rng::new(0x8D6E_6268_C341_0001);

    for start_folder in [false, true] {
        for has_active_folder in [false, true] {
            for restored_tabs in [false, true] {
                let act = resolve_start_action(start_folder, has_active_folder, restored_tabs);
                let expected = if start_folder {
                    if has_active_folder {
                        StartAction::OpenSpaceFolder
                    } else {
                        StartAction::ShowEmpty
                    }
                } else if restored_tabs {
                    StartAction::KeepRestored
                } else {
                    StartAction::ShowEmpty
                };
                assert_eq!(act, expected);
            }
        }
    }

    for editor_holds in [false, true] {
        for board_open in [false, true] {
            for table_open in [false, true] {
                assert_eq!(
                    page_view_holds_escape(editor_holds, board_open, table_open),
                    editor_holds || board_open || table_open
                );
            }
        }
    }

    for trial in 0..400 {
        let mut cap = WorkspaceEscapeCapture {
            preview: rng.gen_bool(),
            version_rename: rng.gen_bool(),
            history: rng.gen_bool(),
            card_drag: rng.gen_bool(),
            folder_drag: rng.gen_bool(),
            confirm: rng.gen_bool(),
            web_clipper: rng.gen_bool(),
            modal_dialog: rng.gen_bool(),
            e2ee_recover: rng.gen_bool(),
            move_dlg: rng.gen_bool(),
            search_open: rng.gen_bool(),
            rename: rng.gen_bool(),
            unfocused_dialog: rng.gen_bool(),
            space_editor: rng.gen_bool(),
            cloud_pop: rng.gen_bool(),
            list_menu: rng.gen_bool(),
            unfocused_popover: rng.gen_bool(),
            shortcuts: rng.gen_bool(),
            batch: rng.gen_bool(),
            focus_mode_outside_page: rng.gen_bool(),
        };

        let init_bits = capture_popcount(cap);
        let mut steps = 0usize;
        let mut seen_actions = HashSet::new();
        loop {
            let before = capture_popcount(cap);
            let act = resolve_workspace_escape_capture(cap);
            if before == 0 {
                assert_eq!(act, WorkspaceEscapeAction::None, "trial {trial}: clean capture must return None");
                break;
            }
            assert_ne!(act, WorkspaceEscapeAction::None, "trial {trial}: active capture returned None");
            assert_ne!(act, WorkspaceEscapeAction::DismissView, "trial {trial}: capture must never dismiss view directly");
            let key = format!("{act:?}");
            assert!(seen_actions.insert(key), "trial {trial}: capture repeated action {act:?}");
            apply_capture_action(&mut cap, act);
            assert_eq!(capture_popcount(cap), before - 1, "trial {trial}: capture step did not clear exactly 1 layer");
            steps += 1;
            assert!(steps <= 20, "trial {trial}: capture failed to converge");
        }
        assert_eq!(steps, init_bits);
    }

    let views = [View::Default, View::Doc, View::Folder, View::Settings, View::Trash];
    let back_views = [View::Default, View::Doc, View::Folder];
    for trial in 0..300 {
        let mut view = *rng.pick(&views);
        let mut sync_sub = view == View::Settings && rng.gen_bool();
        let settings_from = *rng.pick(&back_views);
        let mut focus_mode = rng.gen_bool();
        let mut has_active_content = matches!(view, View::Doc | View::Folder);

        let mut steps = 0usize;
        while view != View::Default || focus_mode || has_active_content {
            let act = resolve_workspace_escape_bubble(WorkspaceEscapeBubble {
                view,
                settings_filter_focused: false,
                focus_mode,
                has_active_content,
            });
            match act {
                WorkspaceEscapeAction::CloseSettings => {
                    assert!(matches!(view, View::Settings | View::Trash));
                    if sync_sub {
                        sync_sub = false;
                    } else {
                        view = settings_from;
                        has_active_content = matches!(view, View::Doc | View::Folder);
                    }
                }
                WorkspaceEscapeAction::LeaveFocus => {
                    assert!(focus_mode);
                    focus_mode = false;
                }
                WorkspaceEscapeAction::DismissView => {
                    assert!(!focus_mode && matches!(view, View::Doc | View::Folder) && has_active_content);
                    view = View::Default;
                    has_active_content = false;
                }
                other => panic!("trial {trial}: unexpected bubble action {other:?} at view={view:?}"),
            }
            steps += 1;
            assert!(steps <= 5, "trial {trial}: workspace bubble did not converge to View::Default");
        }
        assert_eq!(
            resolve_workspace_escape_bubble(WorkspaceEscapeBubble {
                view,
                settings_filter_focused: false,
                focus_mode,
                has_active_content,
            }),
            WorkspaceEscapeAction::None
        );
    }
}

#[test]
fn prop_editor_escape_priority_lattice_and_bounded_convergence() {
    let mut rng = Rng::new(0x8C34_1069_57C8_0002);

    for trial in 0..500 {
        let vim_enabled = rng.gen_bool();
        let mut s = EditorEscapeState {
            menu_holds_keys: rng.gen_bool(),
            history_or_preview: rng.gen_bool(),
            lightbox: rng.gen_bool(),
            board_block_open: rng.gen_bool(),
            table_block_open: rng.gen_bool(),
            cropping: rng.gen_bool(),
            inline_popup: rng.gen_bool(),
            mention: rng.gen_bool(),
            slash_or_menu: rng.gen_bool(),
            find: rng.gen_bool(),
            comment_overlay: rng.gen_bool(),
            cell_sel: rng.gen_bool(),
            block_mode: rng.gen_bool(),
            vim_enabled,
            vim_transient: vim_enabled && rng.gen_bool(),
            composing: rng.gen_bool(),
            has_selection: rng.gen_bool(),
            focus_mode: rng.gen_bool(),
            md_code_previewable: rng.gen_bool(),
        };

        let mut steps = 0usize;
        let mut seen = HashSet::new();
        loop {
            let any_transient = s.menu_holds_keys
                || s.history_or_preview
                || s.lightbox
                || s.board_block_open
                || s.table_block_open
                || s.cropping
                || s.inline_popup
                || s.mention
                || s.slash_or_menu
                || s.find
                || s.comment_overlay
                || s.cell_sel
                || s.block_mode
                || (s.vim_enabled && s.vim_transient)
                || (!s.vim_enabled && s.composing)
                || (!s.vim_enabled && s.has_selection)
                || s.focus_mode
                || s.md_code_previewable;

            let act = resolve_editor_escape(s);
            if s.vim_enabled {
                assert_ne!(act, EditorEscapeAction::CancelComposing);
                assert_ne!(act, EditorEscapeAction::CollapseSelection);
            }
            if any_transient {
                assert_ne!(act, EditorEscapeAction::DismissDoc, "trial {trial}: DismissDoc preempted transient layer {s:?}");
            } else {
                assert_eq!(act, EditorEscapeAction::DismissDoc, "trial {trial}: clean editor did not DismissDoc");
                break;
            }

            let tag = format!("{act:?}");
            assert!(seen.insert(tag), "trial {trial}: editor escape cycle on {act:?}");

            match act {
                EditorEscapeAction::CloseMenu => s.menu_holds_keys = false,
                EditorEscapeAction::HistoryEscape => s.history_or_preview = false,
                EditorEscapeAction::CloseLightbox => s.lightbox = false,
                EditorEscapeAction::CloseBoardBlock => s.board_block_open = false,
                EditorEscapeAction::CloseTableBlock => s.table_block_open = false,
                EditorEscapeAction::CancelCrop => s.cropping = false,
                EditorEscapeAction::CloseInlinePopup => s.inline_popup = false,
                EditorEscapeAction::CloseMention => s.mention = false,
                EditorEscapeAction::CloseSlashOrMenu => s.slash_or_menu = false,
                EditorEscapeAction::CloseFind => s.find = false,
                EditorEscapeAction::CloseCommentOverlay => s.comment_overlay = false,
                EditorEscapeAction::ClearCellSel => s.cell_sel = false,
                EditorEscapeAction::ClearBlockSel => s.block_mode = false,
                EditorEscapeAction::VimNormal => {
                    s.vim_transient = false;
                    s.composing = false;
                    s.has_selection = false;
                }
                EditorEscapeAction::CancelComposing => s.composing = false,
                EditorEscapeAction::CollapseSelection => s.has_selection = false,
                EditorEscapeAction::LeaveFocus => s.focus_mode = false,
                EditorEscapeAction::HoldMarkdownPreview => s.md_code_previewable = false,
                EditorEscapeAction::DismissDoc => break,
            }
            steps += 1;
            assert!(steps <= 19, "trial {trial}: editor escape exceeded bounded steps");
        }
    }
}

fn canonical_escape_21(
    s: EditorEscapeState,
    ai_rewrite: bool,
    format_painter: bool,
    extra_cursors: bool,
) -> EditorEscapeStep {
    if s.menu_holds_keys {
        EditorEscapeStep::Base(EditorEscapeAction::CloseMenu)
    } else if s.history_or_preview {
        EditorEscapeStep::Base(EditorEscapeAction::HistoryEscape)
    } else if s.lightbox {
        EditorEscapeStep::Base(EditorEscapeAction::CloseLightbox)
    } else if s.board_block_open {
        EditorEscapeStep::Base(EditorEscapeAction::CloseBoardBlock)
    } else if s.table_block_open {
        EditorEscapeStep::Base(EditorEscapeAction::CloseTableBlock)
    } else if s.cropping {
        EditorEscapeStep::Base(EditorEscapeAction::CancelCrop)
    } else if s.inline_popup {
        EditorEscapeStep::Base(EditorEscapeAction::CloseInlinePopup)
    } else if ai_rewrite {
        EditorEscapeStep::CloseAiRewrite
    } else if s.mention {
        EditorEscapeStep::Base(EditorEscapeAction::CloseMention)
    } else if s.slash_or_menu {
        EditorEscapeStep::Base(EditorEscapeAction::CloseSlashOrMenu)
    } else if format_painter {
        EditorEscapeStep::CancelFormatPainter
    } else if s.find {
        EditorEscapeStep::Base(EditorEscapeAction::CloseFind)
    } else if s.comment_overlay {
        EditorEscapeStep::Base(EditorEscapeAction::CloseCommentOverlay)
    } else if s.cell_sel {
        EditorEscapeStep::Base(EditorEscapeAction::ClearCellSel)
    } else if s.block_mode {
        EditorEscapeStep::Base(EditorEscapeAction::ClearBlockSel)
    } else if extra_cursors {
        EditorEscapeStep::ClearExtraCursors
    } else if s.vim_enabled && s.vim_transient {
        EditorEscapeStep::Base(EditorEscapeAction::VimNormal)
    } else if !s.vim_enabled && s.composing {
        EditorEscapeStep::Base(EditorEscapeAction::CancelComposing)
    } else if !s.vim_enabled && s.has_selection {
        EditorEscapeStep::Base(EditorEscapeAction::CollapseSelection)
    } else if s.focus_mode {
        EditorEscapeStep::Base(EditorEscapeAction::LeaveFocus)
    } else if s.md_code_previewable {
        EditorEscapeStep::Base(EditorEscapeAction::HoldMarkdownPreview)
    } else {
        EditorEscapeStep::Base(EditorEscapeAction::DismissDoc)
    }
}

#[test]
fn prop_editor_escape_21_layer_pro_total_order_and_keep_md_preview() {
    let mut rng = Rng::new(0xCE03_E5CA_0000_0009);
    let clean = EditorEscapeState::default();

    for mask in 0u16..(1 << 11) {
        let bit = |k: u16| ((mask >> k) & 1) == 1;
        let s = EditorEscapeState {
            inline_popup: bit(0),
            mention: bit(1),
            slash_or_menu: bit(2),
            find: bit(3),
            block_mode: bit(4),
            vim_enabled: bit(5),
            vim_transient: bit(6),
            has_selection: bit(7),
            md_code_previewable: bit(8),
            ..clean
        };
        let ai_rewrite = bit(9);
        let format_painter = bit(10);
        for extra_cursors in [false, true] {
            let got = resolve_editor_escape_with_pro(s, ai_rewrite, format_painter, extra_cursors);
            let want = canonical_escape_21(s, ai_rewrite, format_painter, extra_cursors);
            assert_eq!(
                got, want,
                "mask={mask:#x} extra={extra_cursors}: pro escape deviated from 21-layer total order"
            );
        }
    }

    for trial in 0..1_000 {
        let vim_enabled = rng.gen_bool();
        let md_block_elig = rng.gen_bool();
        let mut md_held = md_block_elig && rng.gen_bool();
        let mut s = EditorEscapeState {
            menu_holds_keys: rng.gen_bool(),
            history_or_preview: rng.gen_bool(),
            lightbox: rng.gen_bool(),
            board_block_open: rng.gen_bool(),
            table_block_open: rng.gen_bool(),
            cropping: rng.gen_bool(),
            inline_popup: rng.gen_bool(),
            mention: rng.gen_bool(),
            slash_or_menu: rng.gen_bool(),
            find: rng.gen_bool(),
            comment_overlay: rng.gen_bool(),
            cell_sel: rng.gen_bool(),
            block_mode: rng.gen_bool(),
            vim_enabled,
            vim_transient: vim_enabled && rng.gen_bool(),
            composing: rng.gen_bool(),
            has_selection: rng.gen_bool(),
            focus_mode: rng.gen_bool(),
            md_code_previewable: md_block_elig && !md_held,
        };
        let mut ai_rewrite = rng.gen_bool();
        let mut format_painter = rng.gen_bool();
        let mut extra_cursors = rng.gen_bool();

        let mut steps = 0usize;
        let mut seen = HashSet::new();
        loop {
            s.md_code_previewable = md_block_elig && !md_held;
            let got = resolve_editor_escape_with_pro(s, ai_rewrite, format_painter, extra_cursors);
            let want = canonical_escape_21(s, ai_rewrite, format_painter, extra_cursors);
            assert_eq!(got, want, "trial {trial} step {steps}: total order mismatch");

            let key = format!("{got:?}");
            assert!(seen.insert(key), "trial {trial}: pro escape cycle on {got:?}");

            if got == EditorEscapeStep::Base(EditorEscapeAction::DismissDoc) {
                assert!(!ai_rewrite && !format_painter && !extra_cursors);
                break;
            }

            let keep_md_preview = md_held;
            let intent = escape_step_scroll_intent(got, keep_md_preview, md_held);
            if md_held {
                assert_eq!(
                    intent,
                    ScrollIntent::PreserveViewport,
                    "trial {trial}: step {got:?} dropped held Markdown preview via RevealCaret"
                );
            }

            match got {
                EditorEscapeStep::CloseAiRewrite => ai_rewrite = false,
                EditorEscapeStep::CancelFormatPainter => format_painter = false,
                EditorEscapeStep::ClearExtraCursors => extra_cursors = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseMenu) => s.menu_holds_keys = false,
                EditorEscapeStep::Base(EditorEscapeAction::HistoryEscape) => s.history_or_preview = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseLightbox) => s.lightbox = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseBoardBlock) => s.board_block_open = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseTableBlock) => s.table_block_open = false,
                EditorEscapeStep::Base(EditorEscapeAction::CancelCrop) => s.cropping = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseInlinePopup) => s.inline_popup = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseMention) => s.mention = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseSlashOrMenu) => s.slash_or_menu = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseFind) => s.find = false,
                EditorEscapeStep::Base(EditorEscapeAction::CloseCommentOverlay) => s.comment_overlay = false,
                EditorEscapeStep::Base(EditorEscapeAction::ClearCellSel) => s.cell_sel = false,
                EditorEscapeStep::Base(EditorEscapeAction::ClearBlockSel) => s.block_mode = false,
                EditorEscapeStep::Base(EditorEscapeAction::VimNormal) => {
                    s.vim_transient = false;
                    s.composing = false;
                    s.has_selection = false;
                }
                EditorEscapeStep::Base(EditorEscapeAction::CancelComposing) => s.composing = false,
                EditorEscapeStep::Base(EditorEscapeAction::CollapseSelection) => s.has_selection = false,
                EditorEscapeStep::Base(EditorEscapeAction::LeaveFocus) => s.focus_mode = false,
                EditorEscapeStep::Base(EditorEscapeAction::HoldMarkdownPreview) => md_held = true,
                EditorEscapeStep::Base(EditorEscapeAction::DismissDoc) => break,
            }
            steps += 1;
            assert!(steps <= 22, "trial {trial}: 21-layer escape exceeded bounded convergence");
        }
    }

    let doc = docxml::parse(
        "<title>CE3</title><pre lang=\"markdown\"><code># Heading\n\nBody</code></pre><p>tail one</p><p>tail two</p>",
    )
    .unwrap();
    let mut core = Core::new(doc);
    let md_id = core.doc.blocks[0].id;
    let p1 = core.doc.blocks[1].id;
    let p2 = core.doc.blocks[2].id;
    core.sel = Selection::caret(Pos::new(md_id, 0));
    assert!(core.add_cursor(Pos::new(p1, 2)));
    assert!(core.add_cursor(Pos::new(p2, 1)));
    assert!(core.has_extra_cursors());

    let held = Some(md_id);
    assert_eq!(md_preview_escape_target_in(&core, false, held), None);
    let step = resolve_editor_escape_with_pro(
        EditorEscapeState {
            md_code_previewable: md_preview_escape_target_in(&core, false, held).is_some(),
            ..clean
        },
        false,
        false,
        core.has_extra_cursors(),
    );
    assert_eq!(step, EditorEscapeStep::ClearExtraCursors);
    assert_eq!(
        escape_step_scroll_intent(step, true, held.is_some()),
        ScrollIntent::PreserveViewport
    );
    assert_eq!(
        escape_step_scroll_intent(step, false, held.is_some()),
        ScrollIntent::RevealCaret
    );
    assert_eq!(
        escape_step_scroll_intent(step, true, false),
        ScrollIntent::RevealCaret
    );
    assert!(core.clear_extra_cursors());
    assert!(!core.has_extra_cursors());
    assert_eq!(md_preview_escape_target_in(&core, false, held), None);
    assert_eq!(md_preview_escape_target_in(&core, false, None), Some(md_id));
}

#[test]
fn prop_vim_state_machine_prefix_isolation_and_escape_normal_invariants() {
    let mut rng = Rng::new(0x0000_0008_C341_0603);
    let safe_prefixes = [
        PendingPrefix::G,
        PendingPrefix::Bracket { next: false },
        PendingPrefix::Bracket { next: true },
        PendingPrefix::Space,
    ];
    let follow_chars = [
        'a', 'b', 'c', 'd', 'e', 'g', 'h', 'i', 'j', 'k', 'l', 'o', 'p', 'r', 's', 'u', 'v', 'w', 'x', 'y',
        'A', 'C', 'D', 'G', 'I', 'J', 'O', 'P', 'V', 'X', '?', '[', ']', ' ', '<', '>', '.', '~',
    ];

    let doc = docxml::parse(
        "<title>T</title><h1>Head 1</h1><p>alpha beta gamma</p><pre lang=\"markdown\"><code># MD\n\nbody</code></pre><h2>Head 2</h2><p>delta epsilon</p>",
    )
    .unwrap();

    for trial in 0..250 {
        let mut core = Core::new(doc.clone());
        let mut vim = VimState::default();
        let md_id = core.doc.blocks[2].id;
        core.sel = Selection::caret(Pos::new(md_id, 0));
        let plain_before = core.doc.plain_text();
        let gen_before = core.generation;

        vim.pending_prefix = Some(*rng.pick(&safe_prefixes));
        let ch = *rng.pick(&follow_chars);
        let key = VimKey::char(ch);
        let _ = vim.handle_key(&mut core, key);

        assert_eq!(
            core.doc.plain_text(),
            plain_before,
            "trial {trial}: read-only prefix {:?} + {ch:?} mutated document text!",
            vim.pending_prefix
        );
        assert_eq!(core.generation, gen_before, "trial {trial}: read-only prefix mutated generation");
    }

    let modes = [VimMode::Normal, VimMode::Insert, VimMode::VisualChar, VimMode::VisualLine];
    let ops = [None, Some(Operator::Delete), Some(Operator::Change), Some(Operator::Yank), Some(Operator::Indent), Some(Operator::Outdent)];
    let prefixes = [
        None,
        Some(PendingPrefix::G),
        Some(PendingPrefix::Replace),
        Some(PendingPrefix::Space),
        Some(PendingPrefix::Bracket { next: true }),
    ];

    for trial in 0..200 {
        let mut core = Core::new(doc.clone());
        let mut vim = VimState::default();
        let b = core.doc.blocks[1].id;
        let len = core.len_of(b);
        let a = rng.gen_range(len);
        let h = rng.gen_range(len);
        core.sel = Selection { anchor: Pos::new(b, a), head: Pos::new(b, h) };
        vim.mode = *rng.pick(&modes);
        vim.pending_op = *rng.pick(&ops);
        vim.pending_prefix = *rng.pick(&prefixes);
        vim.count = rng.gen_bool().then(|| 1 + rng.gen_range(9));
        vim.flash.active = rng.gen_bool();

        vim.enter_normal(&mut core);
        assert_eq!(vim.mode, VimMode::Normal, "trial {trial}: enter_normal did not reset mode");
        assert!(vim.pending_op.is_none());
        assert!(vim.pending_prefix.is_none());
        assert!(vim.count.is_none());
        assert!(!vim.flash.active);
        assert!(core.sel.is_collapsed(), "trial {trial}: enter_normal left non-collapsed selection");
        assert!(core.block_sel.is_none() && core.cell_sel.is_none());
    }
}

#[test]
fn prop_highlight_all_72_languages_and_markdown_no_quadratic_blowup() {
    let mut rng = Rng::new(0xA774_7D32_D7E5_0004);
    let atoms = [
        "fn ", "let ", "const ", "if ", "return ", "\"str\" ", "'c' ", "/* blk */ ", "# h\n",
        "**bold** ", "*it* ", "~~st~~ ", "`code` ", "[link](https://example.com) ", "123.45 ",
        "中文注释 ", "🚀 ", "\n", "SELECT * FROM t WHERE x = 1;\n",
    ];

    for &(lang_name, _, _) in lang::LANGS {
        let mut sample = String::new();
        for _ in 0..(4 + rng.gen_range(12)) {
            sample.push_str(rng.pick(&atoms));
        }
        let plain = spans(lang_name, &sample);
        for (r, _, _) in &plain {
            assert!(r.start < r.end && r.end <= sample.len(), "{lang_name}: invalid span {r:?}");
            assert!(sample.is_char_boundary(r.start) && sample.is_char_boundary(r.end), "{lang_name}: non-UTF8 span");
        }
        let styled = styled_spans(lang_name, &sample);
        for (r, _, _) in &styled {
            assert!(r.start < r.end && r.end <= sample.len(), "{lang_name}: invalid styled span {r:?}");
            assert!(sample.is_char_boundary(r.start) && sample.is_char_boundary(r.end), "{lang_name}: non-UTF8 styled span");
        }
    }

    let pathological_patterns = ["*", "_", "~", "[", "`", "**", "~~", "$$", "![a](", "*a_", "<", "<!--"];
    for (idx, pat) in pathological_patterns.iter().enumerate() {
        let small = pat.repeat(500);
        let large = pat.repeat(4_000);
        let out_small = styled_spans("Markdown", &small);
        let out_large = styled_spans("Markdown", &large);
        assert_eq!(
            out_small,
            styled_spans("Markdown", &small),
            "pattern {idx} ({pat:?}) Markdown highlight must be deterministic"
        );
        assert!(
            out_large.len() <= large.len(),
            "pattern {idx} ({pat:?}) emitted super-linear span count {} > {}",
            out_large.len(),
            large.len()
        );
        assert!(
            out_large.len() <= out_small.len().saturating_mul(10) + 16,
            "pattern {idx} ({pat:?}) showed super-linear span scaling: n=500 -> {}, n=4000 -> {}",
            out_small.len(),
            out_large.len()
        );
        if matches!(*pat, "[" | "<" | "![a](") {
            assert!(
                out_large.is_empty(),
                "pattern {idx} ({pat:?}) emitted spurious spans on unpaired openers: {}",
                out_large.len()
            );
        }
        let mut prev_end = 0usize;
        let mut covered = 0usize;
        for (r, _, _) in &out_large {
            assert!(r.start < r.end && r.end <= large.len(), "pattern {idx}: invalid range {r:?}");
            assert!(
                large.is_char_boundary(r.start) && large.is_char_boundary(r.end),
                "pattern {idx}: non-UTF8 range {r:?}"
            );
            assert!(
                r.start >= prev_end,
                "pattern {idx}: overlapping or unsorted span {r:?} after {prev_end}"
            );
            covered += r.end - r.start;
            prev_end = r.end;
        }
        assert!(
            covered <= large.len(),
            "pattern {idx} ({pat:?}) covered bytes {covered} exceeded input len {}",
            large.len()
        );
    }
}

#[test]
fn prop_space_editor_icon_exclusivity_and_palette_bounds() {
    let mut rng = Rng::new(0x77A4_B8E0_0000_0005);
    let symbols = ["", "  ", "folder", "book", "code", "star", "rocket", "  globe  "];
    let emojis = ["", "  ", "📚", "🚀", "🧪", "  ✨  ", "🗂️"];
    let specs = [
        None,
        Some(""),
        Some("brand-blue"),
        Some("pair-1"),
        Some("pairs-2"),
        Some("pastel-mint"),
        Some("drab-olive"),
        Some("muted-sage"),
        Some("grey-500"),
        Some("gray-300"),
        Some("greyscale-2"),
        Some("neutral-4"),
        Some("unknown-xyz"),
        Some("nodash"),
    ];

    for trial in 0..300 {
        let mut meta = SpaceMeta::default();
        for _ in 0..10 {
            match rng.gen_range(3) {
                0 => apply_space_symbol(&mut meta, rng.pick(&symbols)),
                1 => apply_space_emoji(&mut meta, rng.pick(&emojis)),
                _ => clear_space_icon(&mut meta),
            }
            assert!(
                !(meta.space_icon.is_some() && meta.space_symbol.is_some()),
                "trial {trial}: space_icon and space_symbol must be mutually exclusive: {meta:?}"
            );
            if meta.space_icon.is_none()
                && meta.space_symbol.as_deref().is_none_or(|s| s.trim().is_empty() || s.trim() == "folder")
            {
                assert!(!has_custom_space_icon(&meta), "trial {trial}: default icon reported as custom");
            } else {
                assert!(has_custom_space_icon(&meta), "trial {trial}: custom icon not detected: {meta:?}");
            }
        }
        clear_space_icon(&mut meta);
        assert!(!has_custom_space_icon(&meta));
        assert!(meta.space_icon.is_none() && meta.space_symbol.is_none());

        let page = palette_page_for_spec(*rng.pick(&specs));
        assert!(page < 5, "trial {trial}: palette_page_for_spec out of range: {page}");
    }
}

#[test]
fn prop_web_clipper_dialog_race_isolation_and_url_hints() {
    let mut rng = Rng::new(0xABFD_7041_0000_0006);

    for trial in 0..250 {
        let mut state = ClipFormState::manual(Some("sp/inbox".into()), Some("https://example.com/a".into()));
        let mut old_ids: Vec<ClipId> = Vec::new();

        for _ in 0..12 {
            match rng.gen_range(5) {
                0 => {
                    let prev_cancel = state.cancel.clone();
                    let (seq, flag) = state.begin_clip();
                    if let Some(prev) = prev_cancel {
                        assert!(prev.load(std::sync::atomic::Ordering::SeqCst), "trial {trial}: previous clip not cancelled");
                    }
                    assert!(state.busy && !flag.load(std::sync::atomic::Ordering::SeqCst));
                    assert_eq!(state.active_id().seq, seq);
                    old_ids.push(state.active_id());
                }
                1 => {
                    if old_ids.len() >= 2 {
                        let stale = old_ids[rng.gen_range(old_ids.len() - 1)];
                        if stale != state.active_id() {
                            let busy_before = state.busy;
                            let err_before = state.error.clone();
                            assert!(
                                !state.finish_error_id(stale, "stale error".into()),
                                "trial {trial}: stale clip {stale:?} overwrote active {:?}",
                                state.active_id()
                            );
                            assert_eq!(state.busy, busy_before);
                            assert_eq!(state.error, err_before);
                        }
                    }
                }
                2 => {
                    let cur = state.active_id();
                    if state.busy {
                        assert!(state.finish_error_id(cur, "live error".into()));
                        assert!(!state.busy && state.error.as_deref() == Some("live error"));
                    }
                }
                3 => {
                    let flag = state.cancel.clone();
                    state.abort();
                    assert!(!state.busy && !state.waiting_save);
                    if let Some(f) = flag {
                        assert!(f.load(std::sync::atomic::Ordering::SeqCst));
                    }
                }
                _ => {
                    state.on_url_edited("https://other.example.com/b");
                    assert!(state.error.is_none());
                    assert!(!state.source_clipboard);
                    assert!(state.title_override.is_none());
                }
            }
        }
    }

    assert_eq!(extract_clipboard_url("https://example.com/p").as_deref(), Some("https://example.com/p"));
    assert_eq!(extract_clipboard_url("file:///etc/passwd"), None);
    assert_eq!(extract_clipboard_url("javascript:alert(1)"), None);
    assert_eq!(extract_clipboard_url("not a url"), None);

    let options = vec![
        DestOption {
            id: "sp1".into(),
            name: "Notes".into(),
            rel_path: String::new(),
            full_path: "Notes".into(),
            depth: 0,
            is_space: true,
            is_note_folder: false,
        },
        DestOption {
            id: "sp1/reading".into(),
            name: "Reading".into(),
            rel_path: "reading".into(),
            full_path: "Notes/reading".into(),
            depth: 1,
            is_space: false,
            is_note_folder: true,
        },
    ];
    for hint in ["Reading", "reading", "Notes/reading", "sp1/reading"] {
        assert_eq!(resolve_folder_hint(hint, &options).as_deref(), Some("sp1/reading"));
    }
    assert_eq!(resolve_folder_hint("nonexistent/folder", &options), None);
}

#[test]
fn prop_local_backup_schedule_and_tree_navigation_bounds() {
    let mut rng = Rng::new(0x34E2_68D8_D6E6_0007);

    for trial in 0..300 {
        let dir = if rng.gen_bool() { "/tmp/backups" } else { "   " };
        let hours = *rng.pick(&[0u32, 1, 6, 12, 24, 72, 168, 999]);
        let last_at = rng.next_u64() % 2_000_000_000;
        let delta = rng.next_u64() % (200 * 3600);
        let now = if rng.gen_bool() {
            last_at.saturating_add(delta)
        } else {
            last_at.saturating_sub(delta)
        };
        let due = is_auto_backup_due(dir, hours, last_at, now);
        if dir.trim().is_empty() || hours == 0 {
            assert!(!due, "trial {trial}: disabled auto-backup must never be due");
        } else {
            assert_eq!(due, now.saturating_sub(last_at) >= u64::from(hours) * 3600);
        }
        assert!(interval_index(hours) < INTERVAL_HOURS.len());
        if INTERVAL_HOURS.contains(&hours) {
            assert_eq!(INTERVAL_HOURS[interval_index(hours)], hours);
        }
        let cnt = *rng.pick(&[0u32, 3, 5, 10, 20, 30, 50, 100, 77]);
        assert!(max_count_index(cnt) < MAX_COUNTS.len());
        if MAX_COUNTS.contains(&cnt) {
            assert_eq!(MAX_COUNTS[max_count_index(cnt)], cnt);
        }
        assert_eq!(max_count_option(cnt), (cnt > 0).then_some(cnt as usize));
    }

    let keys = ["up", "down", "left", "right", "home", "end"];
    for trial in 0..300 {
        let n = rng.gen_range(16);
        let mut depths = Vec::with_capacity(n);
        let mut cur_d = 0usize;
        for _ in 0..n {
            depths.push(cur_d);
            match rng.gen_range(3) {
                0 => cur_d = (cur_d + 1).min(4),
                1 => cur_d = cur_d.saturating_sub(1),
                _ => {}
            }
        }
        let opens_mask = rng.next_u64();
        let open_mask = rng.next_u64();
        let at = if n == 0 || rng.gen_range(5) == 0 { None } else { Some(rng.gen_range(n)) };
        let key = *rng.pick(&keys);
        if let Some(Ok(next_idx)) = tree_step(
            &depths,
            at,
            key,
            |i| ((opens_mask >> (i % 64)) & 1) == 1,
            |i| ((open_mask >> (i % 64)) & 1) == 1,
        ) {
            assert!(next_idx < n, "trial {trial}: tree_step returned out-of-bounds index {next_idx} >= {n}");
        }
    }
}

#[test]
fn prop_code_block_caption_tight_markdown_and_equation_numbering() {
    let mut rng = Rng::new(0x2D7E_5844_158F_0008);
    let default_caption = code_name(None, "Rust");
    assert!(!default_caption.trim().is_empty());

    for &(lang_name, _, _) in lang::LANGS {
        assert_eq!(code_name(None, lang_name), default_caption);
        assert_eq!(code_name(Some(""), lang_name), default_caption);
        assert_eq!(code_name(Some("   \t  "), lang_name), default_caption);
        let custom = format!("snippet-{lang_name}");
        assert_eq!(code_name(Some(&custom), lang_name), custom);
    }

    for trial in 0..100 {
        let count = 1 + rng.gen_range(8);
        let mut xml = String::from("<title>Doc</title>");
        let mut eq_positions: Vec<usize> = Vec::new();
        for i in 0..count {
            match rng.gen_range(4) {
                0 => {
                    xml.push_str(&format!("<p><latex>\\begin{{equation}}x_{i} = {i}\\end{{equation}}</latex></p>"));
                    eq_positions.push(i);
                }
                1 => xml.push_str(&format!("<p>para {i}</p>")),
                2 => xml.push_str(&format!("<pre lang=\"Markdown\"><code># H{i}\n\nbody</code></pre>")),
                _ => xml.push_str(&format!("<ul><li>item {i}</li></ul>")),
            }
        }
        let doc = docxml::parse(&xml).unwrap();
        let nums = equation_numbers(&doc);
        assert_eq!(nums.len(), eq_positions.len(), "trial {trial}: equation map size mismatch");
        for (ord, &blk_idx) in eq_positions.iter().enumerate() {
            let bid = doc.blocks[blk_idx].id;
            assert_eq!(nums.get(&bid).copied(), Some(ord as u32), "trial {trial}: equation offset mismatch at {blk_idx}");
        }

        let mut gaps = Vec::with_capacity(doc.blocks.len());
        for _ in 0..doc.blocks.len() {
            gaps.push(rng.gen_range(3));
        }
        let tight = tight_markdown_blocks(&doc.blocks, &gaps);
        for id in &tight {
            assert!(
                doc.blocks.iter().any(|b| b.id == *id),
                "trial {trial}: tight_markdown_blocks returned unknown block id"
            );
        }
    }
}
