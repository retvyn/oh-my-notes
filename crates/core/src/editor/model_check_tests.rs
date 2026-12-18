use super::core::{Core, Pos, Selection, TITLE, block_index};
use crate::docxml::{parse, serialize};
use crate::model::{BlockId, Document, RichText};
use rustc_hash::FxHashSet as HashSet;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
enum Action {
    Insert,
    Backspace,
    PreviewComp,
    PreviewCompCross,
    FinishComp,
    CancelComp,
    CommentDel,
    Undo,
    Redo,
    StructEdit,
    Restore,
}

const ALL_ACTIONS: [Action; 11] = [
    Action::Insert,
    Action::Backspace,
    Action::PreviewComp,
    Action::PreviewCompCross,
    Action::FinishComp,
    Action::CancelComp,
    Action::CommentDel,
    Action::Undo,
    Action::Redo,
    Action::StructEdit,
    Action::Restore,
];

#[derive(Hash, PartialEq, Eq)]
struct StateKey {
    doc_xml: String,
    committed_xml: String,
    comp: Option<(usize, usize, usize, usize, usize)>,
    sel: (usize, usize, usize, usize),
    dirty: bool,
    undo_hint: u8,
    redo_hint: u8,
}

fn state_key(c: &Core, undo_hint: u8, redo_hint: u8) -> StateKey {
    let us = c.units();
    let idx_of = |id: BlockId| us.iter().position(|u| u.id == id).unwrap_or(usize::MAX);
    let comp = c.composition_range().map(|(b, r)| {
        let orig = c.composition_orig().map(|(_, o)| o).unwrap_or(0..0);
        (idx_of(b), r.start, r.end, orig.start, orig.end)
    });
    StateKey {
        doc_xml: serialize(&c.doc),
        committed_xml: serialize(c.committed_doc().as_ref()),
        comp,
        sel: (idx_of(c.sel.anchor.block), c.sel.anchor.offset, idx_of(c.sel.head.block), c.sel.head.offset),
        dirty: c.dirty,
        undo_hint: undo_hint.min(4),
        redo_hint: redo_hint.min(4),
    }
}

fn unfolded_xml(doc: &Document) -> String {
    fn clear(blocks: &mut [crate::model::Block]) {
        for b in blocks {
            b.folded = false;
            clear(&mut b.children);
            if let crate::model::BlockKind::Table(t) = &mut b.kind {
                t.rows.iter_mut().flatten().for_each(|cell| clear(&mut cell.blocks));
            }
        }
    }
    let mut d = doc.clone();
    clear(&mut d.blocks);
    serialize(&d)
}

fn changed_blocks(before: &Document, after: &Document) -> Vec<BlockId> {
    let mut out = vec![];
    if before.title != after.title {
        out.push(TITLE);
    }
    let idx = block_index(before);
    after.for_each_block(|b| {
        if idx.get(&b.id).is_none_or(|prev| prev.text != b.text) {
            out.push(b.id);
        }
    });
    out
}

fn seed_core() -> (Core, Document, String) {
    let mut c = Core::new(parse("<title>T</title><h1>H</h1><p>ab</p><p>x <latex>y</latex></p>").unwrap());
    let p1 = c.doc.blocks[1].id;
    c.sel = Selection { anchor: Pos::new(p1, 0), head: Pos::new(p1, 2) };
    let cid = c.add_comment("mc", RichText::plain("note")).unwrap();
    c.sel = Selection::caret(Pos::new(p1, 2));
    c.dirty = false;
    let restore_snap = c.doc.clone();
    c.check_invariants();
    (c, restore_snap, cid)
}

fn apply_action(c: &mut Core, action: Action, restore_snap: &Document, cid: &str) -> bool {
    let us = c.units();
    let h1 = c.doc.blocks[0].id;
    let p1 = us.iter().skip(2).find(|u| u.text).map(|u| u.id).unwrap_or(h1);
    let p2 = us.iter().rev().find(|u| u.text).map(|u| u.id).unwrap_or(p1);
    match action {
        Action::Insert => {
            c.break_coalescing();
            c.sel = Selection::caret(Pos::new(p1, c.len_of(p1)));
            c.insert_text("z");
            true
        }
        Action::Backspace => {
            c.break_coalescing();
            if c.len_of(p2) > 0 {
                c.sel = Selection::caret(Pos::new(p2, c.len_of(p2)));
            } else {
                c.sel = Selection::caret(Pos::new(p1, c.len_of(p1)));
            }
            c.backspace();
            true
        }
        Action::PreviewComp => {
            let range = match c.composition_range() {
                Some((b, r)) if b == p1 => r,
                _ => {
                    let len = c.len_of(p1);
                    len..len
                }
            };
            let pre = if c.is_composing() { "你好" } else { "ni" };
            c.preview_composition(p1, range, pre, Some(0..pre.len()))
        }
        Action::PreviewCompCross => {
            let len = c.len_of(h1);
            c.preview_composition(h1, len..len, "中", None)
        }
        Action::FinishComp => c.finish_composition(),
        Action::CancelComp => c.cancel_composition(),
        Action::CommentDel => c.delete_comment(cid),
        Action::Undo => c.undo(),
        Action::Redo => c.redo(),
        Action::StructEdit => {
            if c.doc.blocks.len() < 5 {
                c.sel = Selection::caret(Pos::new(p1, c.len_of(p1)));
                c.enter();
            } else {
                c.toggle_fold(h1);
            }
            true
        }
        Action::Restore => {
            c.restore(restore_snap.clone());
            true
        }
    }
}

#[test]
fn bounded_bfs_core_state_space_model_check() {
    const MAX_DEPTH: usize = 5;
    const MAX_STATES: usize = 3500;

    let (init, restore_snap, cid) = seed_core();
    let mut visited: HashSet<StateKey> = HashSet::default();
    let mut queue: VecDeque<(Core, u8, u8, usize, Vec<Action>)> = VecDeque::new();
    visited.insert(state_key(&init, 0, 0));
    queue.push_back((init, 0, 0, 0, vec![]));

    let mut transitions = 0usize;
    let mut undo_checked = 0usize;
    let mut comp_comment_del_checked = 0usize;
    let mut restore_checked = 0usize;

    while let Some((cur, u_hint, r_hint, depth, trace)) = queue.pop_front() {
        if depth >= MAX_DEPTH {
            continue;
        }
        for action in ALL_ACTIONS {
            let mut next = cur.clone();
            let before_doc = cur.doc.clone();
            let before_committed = cur.committed_doc().into_owned();
            let before_composing = cur.is_composing();
            let before_comp_block = cur.composition_range().map(|(b, _)| b);
            let before_units = cur.units();
            let before_gens = (cur.generation, cur.display_gen, cur.struct_gen, cur.eq_gen, cur.toc_gen, cur.comment_gen);
            let before_dirty = cur.dirty;

            let fired = apply_action(&mut next, action, &restore_snap, &cid);
            transitions += 1;

            let mut next_trace = trace.clone();
            next_trace.push(action);

            next.check_invariants();

            let after_committed = next.committed_doc().into_owned();
            if next.doc != before_doc {
                assert_ne!(next.display_gen, before_gens.1, "display_gen stale after {next_trace:?}");
            }
            if after_committed != before_committed {
                assert_ne!(next.generation, before_gens.0, "generation stale after {next_trace:?}");
            }
            if next.units() != before_units {
                assert_ne!(next.struct_gen, before_gens.2, "struct_gen stale after {next_trace:?}");
            }
            if next.struct_gen == before_gens.2
                && let Some(dirty) = next.dirty_text_log_since(before_gens.1)
            {
                for bid in changed_blocks(&before_doc, &next.doc) {
                    assert!(dirty.iter().any(|&(_, id)| id == bid), "missing {bid:?} in dirty_text_log after {next_trace:?}");
                }
            }

            match action {
                Action::PreviewComp => {
                    let same_block = !before_composing || before_comp_block == next.composition_range().map(|(b, _)| b);
                    if fired && same_block {
                        assert_eq!(after_committed, before_committed, "preview mutated committed_doc after {next_trace:?}");
                        assert_eq!(next.generation, before_gens.0, "preview bumped generation after {next_trace:?}");
                        assert_eq!(next.dirty, before_dirty, "preview mutated dirty after {next_trace:?}");
                    }
                }
                Action::CancelComp if fired => {
                    assert!(!next.is_composing());
                    assert_eq!(next.doc, before_committed, "cancel did not restore committed_doc after {next_trace:?}");
                    assert_eq!(next.generation, before_gens.0, "cancel bumped generation after {next_trace:?}");
                }
                Action::FinishComp if fired => {
                    assert!(!next.is_composing());
                    assert_eq!(next.committed_doc().as_ref(), &next.doc);
                }
                Action::CommentDel if fired => {
                    assert!(!crate::comments::anchored(&next.doc).contains(&cid));
                    assert!(!crate::comments::anchored(&after_committed).contains(&cid));
                    if before_composing {
                        comp_comment_del_checked += 1;
                        let mut cancelled = next.clone();
                        assert!(cancelled.cancel_composition());
                        assert!(!crate::comments::anchored(&cancelled.doc).contains(&cid), "cancelled composition resurrected deleted comment after {next_trace:?}");
                        cancelled.check_invariants();
                    }
                }
                Action::Undo if fired => {
                    undo_checked += 1;
                    let mut redone = next.clone();
                    assert!(redone.redo(), "redo failed immediately after undo in {next_trace:?}");
                    redone.check_invariants();
                    assert_eq!(unfolded_xml(&redone.doc), unfolded_xml(&before_committed), "undo+redo mismatch after {next_trace:?}");
                }
                Action::Redo if fired => {
                    undo_checked += 1;
                    let mut undone = next.clone();
                    assert!(undone.undo(), "undo failed immediately after redo in {next_trace:?}");
                    undone.check_invariants();
                    assert_eq!(unfolded_xml(&undone.doc), unfolded_xml(&before_committed), "redo+undo mismatch after {next_trace:?}");
                }
                Action::Restore => {
                    restore_checked += 1;
                    assert!(!next.is_composing());
                    assert!(!next.dirty);
                    let mut probe = next.clone();
                    assert!(!probe.undo(), "undo succeeded after restore in {next_trace:?}");
                    assert!(!probe.redo(), "redo succeeded after restore in {next_trace:?}");
                }
                _ => {}
            }

            let (nu, nr) = match action {
                Action::Insert | Action::Backspace | Action::StructEdit => (u_hint.saturating_add(1), 0),
                Action::FinishComp if fired => (u_hint.saturating_add(1), 0),
                Action::PreviewCompCross if fired && before_composing => (u_hint.saturating_add(1), 0),
                Action::Undo if fired => (u_hint.saturating_sub(1), r_hint.saturating_add(1)),
                Action::Redo if fired => (u_hint.saturating_add(1), r_hint.saturating_sub(1)),
                Action::Restore => (0, 0),
                _ => (u_hint, r_hint),
            };

            if visited.len() < MAX_STATES {
                let key = state_key(&next, nu, nr);
                if visited.insert(key) {
                    queue.push_back((next, nu, nr, depth + 1, next_trace));
                }
            }
        }
    }

    assert!(visited.len() >= 500, "model checker explored too few states: {}", visited.len());
    assert!(transitions >= 5000, "model checker explored too few transitions: {transitions}");
    assert!(undo_checked >= 200, "model checker checked too few undo/redo pairs: {undo_checked}");
    assert!(comp_comment_del_checked >= 10, "model checker missed comment-delete during composition: {comp_comment_del_checked}");
    assert!(restore_checked >= 100, "model checker checked too few restores: {restore_checked}");
}
