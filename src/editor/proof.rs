use super::core::{EditKind, Pos, TITLE};
use super::view::{CtxKind, Editor, Menu};
use crate::model::{BlockId, BlockKind, RichText};
use crate::spelling::{self, Issue, Kind};
use fdl_core::proofing;
use gpui::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Duration;
use web_time::Instant;

const PAUSE: Duration = Duration::from_millis(350);
const BATCH_JOBS: usize = 48;
const BATCH_BYTES: usize = 48 * 1024;

#[derive(Default)]
pub struct SpellState {
    found: RefCell<HashMap<BlockId, Found>>,
    want: RefCell<Vec<Job>>,
    busy: Cell<bool>,
    typing: Cell<Option<(BlockId, usize, Instant)>>,
    ignored: RefCell<HashSet<String>>,
    pub(super) menu: Option<SpellMenu>,
}

struct Found {
    text: String,
    epoch: u64,
    issues: Vec<Issue>,
    sig: u64,
    fresh: bool,
    asked: bool,
}

struct Job { id: BlockId, text: RichText }

fn marks_sig(t: &RichText) -> u64 {
    t.runs.iter().fold(0xcbf29ce484222325u64, |h, r| {
        let m = &r.marks;
        let v = (r.len as u64) << 3 | (m.code as u64) << 2 | (m.link.is_some() as u64) << 1 | m.inline.is_some() as u64;
        (h ^ v).wrapping_mul(0x100000001b3)
    })
}

#[derive(Clone, Debug)]
pub struct SpellMenu {
    pub block: BlockId,
    pub range: Range<usize>,
    pub word: String,
    pub kind: Kind,
    pub detail: String,
    pub guesses: Vec<String>,
}

fn ignore_key(kind: Kind, word: &str) -> String { if kind == Kind::Grammar { format!("g:{word}") } else { word.to_string() } }

impl Editor {
    fn proofed(&self, id: BlockId) -> bool {
        id == TITLE || self.core.block(id).is_none_or(|b| b.kind.has_text() && !matches!(b.kind, BlockKind::Code { .. }))
    }

    pub(super) fn spell_marks(&self, id: BlockId, text: &RichText) -> Vec<(Range<usize>, bool)> {
        if self.read_only || text.text.is_empty() || !spelling::enabled() || !self.proofed(id) { return vec![] }
        let epoch = spelling::epoch();
        let caret = (self.core.sel.head.block == id && self.core.sel.is_collapsed()).then_some(self.core.sel.head.offset);
        let composing = self.marked.as_ref().filter(|(b, _)| *b == id).map(|(_, r)| r.clone());
        let sig = marks_sig(text);
        let mut found = self.spell.found.borrow_mut();
        let f = found.entry(id).or_insert_with(|| Found { text: text.text.clone(), epoch, issues: vec![], sig, fresh: false, asked: false });
        if f.text != text.text {
            f.issues = proofing::carry(&f.text, &text.text, &f.issues);
            f.text = text.text.clone();
            (f.fresh, f.asked) = (false, false);
            if let Some(c) = caret { self.spell.typing.set(Some((id, c, Instant::now()))) }
        }
        if f.epoch != epoch || f.sig != sig { (f.epoch, f.sig, f.fresh, f.asked) = (epoch, sig, false, false); }
        if !f.fresh && !f.asked && composing.is_none() {
            let mut want = self.spell.want.borrow_mut();
            want.retain(|j| j.id != id);
            want.push(Job { id, text: text.clone() });
        }
        self.shown_issues(id, f, caret, composing).map(|i| (i.range.clone(), i.kind == Kind::Grammar)).collect()
    }

    fn shown_issues<'a>(&'a self, id: BlockId, f: &'a Found, caret: Option<usize>, composing: Option<Range<usize>>) -> impl Iterator<Item = &'a Issue> + 'a {
        let grammar = spelling::grammar_on();
        let typing = self.spell.typing.get().filter(|(b, at, _)| *b == id && Some(*at) == caret).map(|(_, at, _)| at);
        let ignored = self.spell.ignored.borrow();
        let ok: Vec<bool> = f.issues.iter().map(|i| {
            let Some(w) = f.text.get(i.range.clone()) else { return false };
            let kind_on = match i.kind { Kind::Grammar => grammar, Kind::Spelling => !spelling::knows(w) };
            kind_on && !ignored.contains(&ignore_key(i.kind, w))
                && !typing.is_some_and(|c| i.range.start <= c && c <= i.range.end)
                && !composing.as_ref().is_some_and(|m| m.start < i.range.end && i.range.start < m.end)
        }).collect();
        f.issues.iter().zip(ok).filter(|(_, ok)| *ok).map(|(i, _)| i)
    }

    pub(super) fn spell_kick(&mut self, cx: &mut Context<Self>) {
        if self.spell.busy.get() || self.spell.want.borrow().is_empty() { return }
        if let Some((id, _, at)) = self.spell.typing.get()
            && self.spell.want.borrow().iter().any(|j| j.id == id)
            && at.elapsed() < PAUSE
        {
            self.spell.busy.set(true);
            let wait = PAUSE - at.elapsed();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |e, cx| { e.spell.busy.set(false); e.spell_kick(cx) });
            }).detach();
            return;
        }
        let epoch = spelling::epoch();
        let jobs: Vec<Job> = {
            let mut want = self.spell.want.borrow_mut();
            let (mut n, mut bytes) = (0, 0);
            while n < want.len() && n < BATCH_JOBS && (n == 0 || bytes + want[n].text.text.len() <= BATCH_BYTES) { bytes += want[n].text.text.len(); n += 1 }
            want.drain(..n).collect()
        };
        {
            let mut found = self.spell.found.borrow_mut();
            for j in &jobs { if let Some(f) = found.get_mut(&j.id).filter(|f| f.text == j.text.text) { f.asked = true } }
        }
        let grammar = spelling::grammar_on();
        self.spell.busy.set(true);
        cx.spawn(async move |this, cx| {
            let out = cx.background_spawn(async move {
                let _s = crate::devtools::span("spell-check");
                jobs.into_iter().map(|j| { let issues = spelling::check(&proofing::masked(&j.text), grammar); (j, issues) }).collect::<Vec<_>>()
            }).await;
            let _ = this.update(cx, |e, cx| {
                e.spell.busy.set(false);
                e.spell_store(out, epoch);
                cx.notify();
            });
        }).detach();
    }

    fn spell_store(&mut self, out: Vec<(Job, Vec<Issue>)>, epoch: u64) {
        let now = spelling::epoch();
        let found = self.spell.found.get_mut();
        for (j, issues) in out {
            let Some(f) = found.get_mut(&j.id) else { continue };
            if epoch != now || f.epoch != epoch { continue }
            if f.text == j.text.text {
                (f.issues, f.fresh) = (issues, f.sig == marks_sig(&j.text));
            } else {
                f.issues = proofing::carry(&j.text.text, &f.text, &issues);
            }
        }
    }

    pub(super) fn spell_hit(&self, pos: Pos) -> Option<SpellMenu> {
        if self.read_only || !spelling::enabled() || !self.proofed(pos.block) { return None }
        let text = self.core.text_of(pos.block)?;
        let found = self.spell.found.borrow();
        let f = found.get(&pos.block).filter(|f| f.text == text.text)?;
        let i = self.shown_issues(pos.block, f, None, None).find(|i| i.range.start <= pos.offset && pos.offset <= i.range.end)?.clone();
        let word = text.text.get(i.range.clone())?.to_string();
        let guesses = match i.kind {
            Kind::Grammar => i.guesses.clone(),
            Kind::Spelling if !i.guesses.is_empty() => i.guesses.clone(),
            Kind::Spelling => spelling::guesses(&text.text, &proofing::masked(text), i.range.clone()),
        };
        Some(SpellMenu { block: pos.block, range: i.range, word, kind: i.kind, detail: i.detail, guesses })
    }

    pub(super) fn spell_right_click(&mut self, pos: Pos, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(m) = self.spell_hit(pos) else { return false };
        self.core.clear_block_sel();
        self.set_caret(Pos::new(m.block, m.range.start), false);
        self.core.sel.head = Pos::new(m.block, m.range.end);
        self.restart_blink(window, cx);
        self.spell.menu = Some(m);
        self.menu = Some(Menu::Ctx { pos: at, kind: CtxKind::Selection, sub: None });
        cx.notify();
        true
    }

    pub(super) fn spell_menu(&self) -> Option<&SpellMenu> {
        let m = self.spell.menu.as_ref()?;
        let (a, b) = self.core.ordered();
        (a.block == m.block && b.block == m.block && a.offset == m.range.start && b.offset == m.range.end).then_some(m)
    }

    pub(super) fn spell_replace(&mut self, with: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.spell.menu.take() else { return };
        if self.core.text_of(m.block).and_then(|t| t.text.get(m.range.clone())) != Some(m.word.as_str()) { return }
        self.core.checkpoint(EditKind::Other);
        let Some(t) = self.core.text_mut(m.block) else { return };
        super::find::replace_in(t, m.range.clone(), with, m.block == TITLE);
        self.set_caret(Pos::new(m.block, m.range.start + with.len()), false);
        self.changed(window, cx);
    }

    pub(super) fn spell_learn(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.spell.menu.take() else { return };
        if let Err(e) = spelling::learn(&m.word) { log::warn!("spelling: learning {:?} failed: {e}", m.word) }
        cx.refresh_windows();
    }

    pub(super) fn spell_ignore(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.spell.menu.take() else { return };
        self.spell.ignored.get_mut().insert(ignore_key(m.kind, &m.word));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::ignore_key;
    use crate::spelling::Kind;

    #[test]
    fn grammar_and_spelling_are_ignored_apart() {
        assert_ne!(ignore_key(Kind::Grammar, "a apple"), ignore_key(Kind::Spelling, "a apple"));
        assert_eq!(ignore_key(Kind::Spelling, "teh"), "teh");
    }
}
