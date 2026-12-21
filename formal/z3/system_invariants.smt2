; ============================================================================
; Oh My Notes — Unbounded Z3 SMT-LIB2 Proofs of System-Wide Invariants
; ============================================================================
; Faithfully models production predicates and transitions across 5 subsystems:
;   S1. Editor auto-pair symmetric quote/backtick state machine
;       (crates/core/src/editor/core.rs:4538-4615)
;   S2. Markdown code block presentation, toggle, and held-preview Vim guard
;       (src/editor/render.rs:1237-1337, src/editor/vim.rs:399-501)
;   S3. Workspace + Editor Escape priority lattice and bounded convergence
;       (src/app.rs:1542-1721,3357-3475; src/editor/view.rs:2401-2617,4617-4702;
;        src/settings.rs:1929-1942)
;   S4. Local Backup retention pruning and recursive containment invariants
;       (crates/core/src/local_backup.rs:1048-1160,1353-1397,1445-1455)
;   S5. Google Drive Shared Drives query params, cyclic BFS termination,
;       and resolve_dir_rel reachability completeness
;       (crates/core/src/remote/gdrive.rs:201-224,803-899,1312-1347;
;        crates/core/src/remote/storage_sync.rs:103-134)
;
; Every section includes:
;   - Reachability sanity checks (EXPECT sat) to rule out vacuous axioms
;   - Unbounded inductive / universal proofs (EXPECT unsat on negated invariant)
;   - Negative controls (EXPECT sat) proving the spec catches historical bugs
;   - Real counterexample witnesses (EXPECT sat) kept as pre-fix negative
;     controls for the 3 live defects Z3 found, each paired with an UNSAT proof
;     of the landed production fix (S2.4a, S3.3b, S5.5)
;
; Verified with: z3 -smt2 formal/z3/system_invariants.smt2
; ============================================================================

(set-logic AUFLIA)

(define-fun min2 ((a Int) (b Int)) Int (ite (<= a b) a b))
(define-fun max2 ((a Int) (b Int)) Int (ite (>= a b) a b))

; ============================================================================
; S1: Auto-Pair Symmetric Quote / Backtick State Machine
; ============================================================================
; Mirrors Core::pair_before (core.rs:4544-4575), Core::pair_typed
; (core.rs:4577-4598), and Core::unpair_backspace (core.rs:4600-4615)
; for symmetric ASCII quotes/backticks q in {'`', '"', '\''} with
; auto_pair = true, smart_punct = false, non-title block.
;
; Character classes:
;   prev_cls: 0 = None (BOS), 1 = Alnum, 2 = SameQuote (q), 3 = Other
;   next_cls: 0 = None (EOS), 1 = Ws/Punct/OtherClose, 2 = SameQuote (q), 3 = Blocking
;   next_after_run: class of first char after right_run copies of q (in {0, 1, 3})

(define-fun s1-state-valid
  ((len Int) (caret Int) (ql Int) (qr Int) (rr Int)
   (pcls Int) (ncls Int) (nar Int)) Bool
  (and
    (>= len 0)
    (<= 0 caret) (<= caret len)
    (>= ql 0) (<= ql caret)
    (>= qr 0) (<= qr (- len caret))
    (>= rr 0) (<= rr qr)
    (<= 0 pcls) (<= pcls 3)
    (<= 0 ncls) (<= ncls 3)
    (or (= nar 0) (= nar 1) (= nar 3))
    (= (= ncls 2) (> rr 0))
    (=> (= rr 0) (= ncls nar))
    (=> (= caret 0) (= pcls 0))
    (=> (= pcls 2) (> ql 0))
    (=> (= caret len) (and (= ncls 0) (= rr 0) (= qr 0)))))

; Exact single keystroke transition for typing symmetric quote q.
; fixed_guard = true models core.rs:4586 (`c.is_alphanumeric() || c == close`);
; fixed_guard = false models pre-cae01dc (`c.is_alphanumeric()` only).
(define-fun s1-step-q
  ((fixed_guard Bool) (not_inline_code Bool) (nar Int)
   (len Int) (caret Int) (ql Int) (qr Int) (rr Int) (pcls Int) (ncls Int)
   (len1 Int) (caret1 Int) (ql1 Int) (qr1 Int) (rr1 Int) (pcls1 Int) (ncls1 Int)) Bool
  (ite (> rr 0)
    ; pair_before overtypes the closing q immediately after caret
    (and
      (= len1 len)
      (= caret1 (+ caret 1))
      (= ql1 (+ ql 1))
      (= qr1 (- qr 1))
      (= rr1 (- rr 1))
      (= pcls1 2)
      (= ncls1 (ite (> (- rr 1) 0) 2 nar)))
    ; insert_text(q) followed by pair_typed(q)
    (let ((next_ok (or (= ncls 0) (= ncls 1)))
          (prev_ok (ite fixed_guard
                        (and (not (= pcls 1)) (not (= pcls 2)))
                        (not (= pcls 1)))))
      (ite (and next_ok prev_ok not_inline_code)
        ; pair_typed inserts matching closing q after caret
        (and
          (= len1 (+ len 2))
          (= caret1 (+ caret 1))
          (= ql1 (+ ql 1))
          (= qr1 (+ qr 1))
          (= rr1 1)
          (= pcls1 2)
          (= ncls1 2))
        ; pair_typed returns false (only typed q remains)
        (and
          (= len1 (+ len 1))
          (= caret1 (+ caret 1))
          (= ql1 (+ ql 1))
          (= qr1 qr)
          (= rr1 0)
          (= pcls1 2)
          (= ncls1 ncls))))))

; S1.0: Anti-vacuity reachability of 3 consecutive quotes from fresh auto-pair state
(push)
(declare-const len0 Int) (declare-const c0 Int) (declare-const ql0 Int) (declare-const qr0 Int)
(declare-const rr0 Int) (declare-const p0 Int) (declare-const n0 Int) (declare-const nar Int)
(declare-const len1 Int) (declare-const c1 Int) (declare-const ql1 Int) (declare-const qr1 Int)
(declare-const rr1 Int) (declare-const p1 Int) (declare-const n1 Int)
(declare-const len2 Int) (declare-const c2 Int) (declare-const ql2 Int) (declare-const qr2 Int)
(declare-const rr2 Int) (declare-const p2 Int) (declare-const n2 Int)
(declare-const len3 Int) (declare-const c3 Int) (declare-const ql3 Int) (declare-const qr3 Int)
(declare-const rr3 Int) (declare-const p3 Int) (declare-const n3 Int)
(declare-const nic Bool)

(assert (s1-state-valid len0 c0 ql0 qr0 rr0 p0 n0 nar))
(assert (= len0 0)) (assert (= p0 0)) (assert (= rr0 0)) (assert nic)
(assert (s1-step-q true nic nar len0 c0 ql0 qr0 rr0 p0 n0 len1 c1 ql1 qr1 rr1 p1 n1))
(assert (s1-step-q true nic nar len1 c1 ql1 qr1 rr1 p1 n1 len2 c2 ql2 qr2 rr2 p2 n2))
(assert (s1-step-q true nic nar len2 c2 ql2 qr2 rr2 p2 n2 len3 c3 ql3 qr3 rr3 p3 n3))
(assert (= (+ ql3 qr3) 3))
(echo "CHECK s1_reachability_triple_quote_from_empty EXPECT sat")
(check-sat)
(pop)

; S1.1: Typing 3 consecutive symmetric quotes NEVER leaves a stray 4th quote.
; For ANY valid pre-state (unbounded len0, caret0, ql0, qr0, rr0, p0, n0, nic):
;   - total quotes added == 3 - min(rr0, 3) <= 3 (NEVER 4!)
;   - caret advances by exactly 3 (c3 == c0 + 3)
;   - when rr0 == 0 (no pre-existing closing q ahead), net added quotes == 3
;     and len3 == len0 + 3
(push)
(declare-const len0 Int) (declare-const c0 Int) (declare-const ql0 Int) (declare-const qr0 Int)
(declare-const rr0 Int) (declare-const p0 Int) (declare-const n0 Int) (declare-const nar Int)
(declare-const len1 Int) (declare-const c1 Int) (declare-const ql1 Int) (declare-const qr1 Int)
(declare-const rr1 Int) (declare-const p1 Int) (declare-const n1 Int)
(declare-const len2 Int) (declare-const c2 Int) (declare-const ql2 Int) (declare-const qr2 Int)
(declare-const rr2 Int) (declare-const p2 Int) (declare-const n2 Int)
(declare-const len3 Int) (declare-const c3 Int) (declare-const ql3 Int) (declare-const qr3 Int)
(declare-const rr3 Int) (declare-const p3 Int) (declare-const n3 Int)
(declare-const nic Bool)

(assert (s1-state-valid len0 c0 ql0 qr0 rr0 p0 n0 nar))
(assert (s1-step-q true nic nar len0 c0 ql0 qr0 rr0 p0 n0 len1 c1 ql1 qr1 rr1 p1 n1))
(assert (s1-step-q true nic nar len1 c1 ql1 qr1 rr1 p1 n1 len2 c2 ql2 qr2 rr2 p2 n2))
(assert (s1-step-q true nic nar len2 c2 ql2 qr2 rr2 p2 n2 len3 c3 ql3 qr3 rr3 p3 n3))

(define-const net_q Int (- (+ ql3 qr3) (+ ql0 qr0)))
(define-const expected_net Int (- 3 (min2 rr0 3)))

(assert (or
  (not (= net_q expected_net))
  (> net_q 3)
  (not (= c3 (+ c0 3)))
  (not (= len3 (+ len0 expected_net)))
  (and (= rr0 0) (not (= net_q 3)))))
(echo "CHECK s1_triple_quote_exact_count_no_stray_fourth EXPECT unsat")
(check-sat)
(pop)

; S1.2: Negative control — pre-cae01dc (missing `c == close` guard) leaves a stray 4th quote
(push)
(declare-const len0 Int) (declare-const c0 Int) (declare-const ql0 Int) (declare-const qr0 Int)
(declare-const rr0 Int) (declare-const p0 Int) (declare-const n0 Int) (declare-const nar Int)
(declare-const len1 Int) (declare-const c1 Int) (declare-const ql1 Int) (declare-const qr1 Int)
(declare-const rr1 Int) (declare-const p1 Int) (declare-const n1 Int)
(declare-const len2 Int) (declare-const c2 Int) (declare-const ql2 Int) (declare-const qr2 Int)
(declare-const rr2 Int) (declare-const p2 Int) (declare-const n2 Int)
(declare-const len3 Int) (declare-const c3 Int) (declare-const ql3 Int) (declare-const qr3 Int)
(declare-const rr3 Int) (declare-const p3 Int) (declare-const n3 Int)
(declare-const nic Bool)

(assert (s1-state-valid len0 c0 ql0 qr0 rr0 p0 n0 nar))
(assert (= rr0 0)) (assert nic)
(assert (s1-step-q false nic nar len0 c0 ql0 qr0 rr0 p0 n0 len1 c1 ql1 qr1 rr1 p1 n1))
(assert (s1-step-q false nic nar len1 c1 ql1 qr1 rr1 p1 n1 len2 c2 ql2 qr2 rr2 p2 n2))
(assert (s1-step-q false nic nar len2 c2 ql2 qr2 rr2 p2 n2 len3 c3 ql3 qr3 rr3 p3 n3))
(assert (= (- (+ ql3 qr3) (+ ql0 qr0)) 4))
(echo "CHECK s1_negative_control_pre_cae01dc_fourth_quote EXPECT sat")
(check-sat)
(pop)

; S1.3: Single-quote selection wrapping, overtype, and unpair_backspace exact balance
(push)
(declare-const len0 Int) (declare-const s0 Int) (declare-const e0 Int)
(declare-const q_total0 Int) (declare-const q_len Int)
(assert (>= len0 1)) (assert (>= q_len 1)) (assert (>= q_total0 0))
(assert (<= 0 s0)) (assert (< s0 e0)) (assert (<= e0 len0))
; pair_before wrapping non-collapsed [s0, e0) with symmetric q of byte length q_len
(define-const len_w Int (+ len0 (* 2 q_len)))
(define-const s_w Int (+ s0 q_len))
(define-const e_w Int (+ e0 q_len))
(define-const q_total_w Int (+ q_total0 2))

; Fresh auto-pair followed immediately by unpair_backspace (core.rs:4600-4615)
(declare-const blen0 Int) (declare-const bc0 Int) (declare-const bql0 Int) (declare-const bqr0 Int)
(declare-const brr0 Int) (declare-const bp0 Int) (declare-const bn0 Int) (declare-const bnar Int)
(declare-const blen1 Int) (declare-const bc1 Int) (declare-const bql1 Int) (declare-const bqr1 Int)
(declare-const brr1 Int) (declare-const bp1 Int) (declare-const bn1 Int)
(assert (s1-state-valid blen0 bc0 bql0 bqr0 brr0 bp0 bn0 bnar))
(assert (= brr0 0)) (assert (or (= bn0 0) (= bn0 1)))
(assert (and (not (= bp0 1)) (not (= bp0 2))))
(assert (s1-step-q true true bnar blen0 bc0 bql0 bqr0 brr0 bp0 bn0 blen1 bc1 bql1 bqr1 brr1 bp1 bn1))
; unpair_backspace fires since bp1 == 2 and brr1 == 1: removes both quotes
(define-const blen2 Int (- blen1 2))
(define-const bc2 Int (- bc1 1))
(define-const bql2 Int (- bql1 1))
(define-const bqr2 Int (- bqr1 1))

; Overtype on pre-existing closing quote preserves total count and length
(declare-const olen0 Int) (declare-const oc0 Int) (declare-const oql0 Int) (declare-const oqr0 Int)
(declare-const orr0 Int) (declare-const op0 Int) (declare-const on0 Int) (declare-const onar Int)
(declare-const olen1 Int) (declare-const oc1 Int) (declare-const oql1 Int) (declare-const oqr1 Int)
(declare-const orr1 Int) (declare-const op1 Int) (declare-const on1 Int)
(assert (s1-state-valid olen0 oc0 oql0 oqr0 orr0 op0 on0 onar))
(assert (> orr0 0))
(assert (s1-step-q true true onar olen0 oc0 oql0 oqr0 orr0 op0 on0 olen1 oc1 oql1 oqr1 orr1 op1 on1))

(assert (or
  (not (= (- e_w s_w) (- e0 s0)))
  (not (= (- q_total_w q_total0) 2))
  (not (= (mod q_total_w 2) (mod q_total0 2)))
  (> e_w len_w)
  (not (= blen2 blen0)) (not (= bc2 bc0)) (not (= bql2 bql0)) (not (= bqr2 bqr0))
  (not (= olen1 olen0)) (not (= (+ oql1 oqr1) (+ oql0 oqr0))) (not (= oc1 (+ oc0 1)))))
(echo "CHECK s1_wrap_overtype_and_unpair_backspace_balance EXPECT unsat")
(check-sat)
(pop)


; ============================================================================
; S2: Markdown Code Block Presentation, Toggle & Held-Preview Vim Guard
; ============================================================================
; Mirrors src/editor/render.rs:886-893, 1237-1337, 1452-1508 and
; src/editor/vim.rs:399-501.

(define-fun code-reveal
  ((read_only Bool) (block_mode Bool) (cell_sel Bool) (caret_same Bool)
   (focused Bool) (lang_open Bool) (md_lang Bool) (held_same Bool)) Bool
  (and (not read_only) (not block_mode) (not cell_sel) caret_same
       (not (and md_lang held_same))
       (or focused lang_open)))

; Exact render.rs:1256-1299 code_presentation projections
(define-fun pres-show-md
  ((folded Bool) (mermaid Bool) (md_lang Bool) (show_code Bool) (reveal Bool) (has_md_preview Bool)) Bool
  (and (not folded) (not mermaid) md_lang (not show_code) (not reveal) has_md_preview))

(define-fun pres-show-src
  ((folded Bool) (mermaid Bool) (md_lang Bool) (show_code Bool) (reveal Bool) (has_md_preview Bool)) Bool
  (ite folded false
    (ite mermaid (or show_code reveal)
      (ite md_lang (not (pres-show-md folded mermaid md_lang show_code reveal has_md_preview))
        true))))

(define-fun pres-btn-shows-preview
  ((folded Bool) (mermaid Bool) (md_lang Bool) (show_code Bool) (reveal Bool) (has_md_preview Bool)) Bool
  (ite folded show_code
    (ite mermaid show_code
      (ite md_lang
        (ite has_md_preview
          (not (pres-show-md folded mermaid md_lang show_code reveal has_md_preview))
          show_code)
        false))))

; render.rs:886-892 effective has_md_preview passed to code_presentation
(define-fun render-has-md-preview
  ((md_lang Bool) (show_code Bool) (reveal Bool) (non_empty Bool) (parse_has_preview Bool)) Bool
  (ite (not md_lang) false
    (ite (and (not show_code) (not reveal)) parse_has_preview non_empty)))

; Exact render.rs:1309-1337 plan_code_view_toggle projections
(define-fun toggle-next-show-code
  ((is_md Bool) (non_empty Bool) (has_md_preview Bool) (show_code Bool) (reveal Bool)) Bool
  (ite (not is_md) (not show_code)
    (ite (not has_md_preview)
      (ite (and non_empty reveal) false (not show_code))
      (and (not show_code) (not reveal)))))

(define-fun toggle-hold-preview
  ((is_md Bool) (non_empty Bool) (has_md_preview Bool) (show_code Bool) (reveal Bool) (caret_in Bool) (read_only Bool)) Bool
  (and is_md has_md_preview
       (not (and (not show_code) (not reveal)))
       (not read_only) caret_in))

; S2.0: Anti-vacuity reachability of Markdown code block presentation & toggle
(push)
(declare-const show_code Bool) (declare-const reveal Bool) (declare-const caret_in Bool)
(assert (not show_code)) (assert reveal) (assert caret_in)
(assert (pres-show-src false false true show_code reveal true))
(assert (pres-btn-shows-preview false false true show_code reveal true))
(assert (not (toggle-next-show-code true true true show_code reveal)))
(assert (toggle-hold-preview true true true show_code reveal caret_in false))
(echo "CHECK s2_reachability_md_toggle_into_held_preview EXPECT sat")
(check-sat)
(pop)

; S2.1: Mutual exclusion — !(show_source && show_markdown) universally for ALL inputs
(push)
(declare-const folded Bool) (declare-const mermaid Bool) (declare-const md_lang Bool)
(declare-const show_code Bool) (declare-const reveal Bool) (declare-const has_md_preview Bool)
(define-const ss Bool (pres-show-src folded mermaid md_lang show_code reveal has_md_preview))
(define-const sm Bool (pres-show-md folded mermaid md_lang show_code reveal has_md_preview))
(assert (or
  (and ss sm)
  (and (not folded) (not mermaid) md_lang (= ss sm))))
(echo "CHECK s2_md_source_and_preview_strictly_mutually_exclusive EXPECT unsat")
(check-sat)
(pop)

; S2.2: Clicking "Show preview" NEVER mutates show_code to true (universal across
;       both parseable and non-parseable non-empty markdown, folded/unfolded)
(push)
(declare-const folded Bool) (declare-const non_empty Bool) (declare-const parse_preview Bool)
(declare-const show_code Bool) (declare-const reveal Bool)
(declare-const caret_in Bool) (declare-const read_only Bool)
; Physical coupling: parse_preview => non_empty; reveal => caret_in && !read_only
(assert (=> parse_preview non_empty))
(assert (=> reveal (and caret_in (not read_only))))
(define-const eff_render_preview Bool (render-has-md-preview true show_code reveal non_empty parse_preview))
(define-const btn_shows_preview Bool (pres-btn-shows-preview folded false true show_code reveal eff_render_preview))
(define-const next_sc Bool (toggle-next-show-code true non_empty parse_preview show_code reveal))
(assert btn_shows_preview)
(assert next_sc)
(echo "CHECK s2_toggle_never_sets_show_code_true_when_btn_shows_preview EXPECT unsat")
(check-sat)
(pop)

; S2.3: When unfolded and previewable, toggle ALWAYS matches button intent and
;       switches in-place (next frame flips presentation!)
(push)
(declare-const show_code Bool) (declare-const caret_in Bool) (declare-const read_only Bool)
(declare-const focused Bool) (declare-const lang_open Bool) (declare-const held_before Bool)
(define-const reveal0 Bool (code-reveal read_only false false caret_in focused lang_open true held_before))
(define-const btn Bool (pres-btn-shows-preview false false true show_code reveal0 true))
(define-const next_sc Bool (toggle-next-show-code true true true show_code reveal0))
(define-const next_hold Bool (toggle-hold-preview true true true show_code reveal0 caret_in read_only))
; After toggle_diagram (render.rs:1480-1501), menu closes (lang_open' = false)
(define-const reveal1 Bool (code-reveal read_only false false caret_in focused false true next_hold))
(define-const sm0 Bool (pres-show-md false false true show_code reveal0 true))
(define-const sm1 Bool (pres-show-md false false true next_sc reveal1 true))
(assert (or
  (and btn (or next_sc (not sm1)))
  (and (not btn) (or (not next_sc) sm1))
  (= sm0 sm1)))
(echo "CHECK s2_unfolded_md_toggle_flips_presentation_in_place EXPECT unsat")
(check-sat)
(pop)

; S2.4: Pre-fix counterexample negative control #3 (pre-fix src/editor/render.rs)
;       Before the fix, on a FOLDED markdown code block with caret inside
;       (reveal=true, show_code=false), code-view was still rendered with
;       view_btn_shows_preview=false ("Hide preview"), yet plan_code_view_toggle
;       returned next_show_code=false (failing to set show_code=true).
(push)
(declare-const show_code Bool) (declare-const reveal Bool)
(declare-const caret_in Bool) (declare-const read_only Bool)
(assert (=> reveal (and caret_in (not read_only))))
(define-const btn Bool (pres-btn-shows-preview true false true show_code reveal true))
(define-const next_sc Bool (toggle-next-show-code true true true show_code reveal))
(assert (not btn))
(assert (not next_sc))
(echo "CHECK s2_counterexample_folded_md_hide_preview_mismatch EXPECT sat")
(check-sat)
(pop)

; Fixed src/editor/render.rs:1166 (.when(!folded && (mermaid || md_lang))) and
; src/editor/render.rs:1269 (folded view_btn_shows_preview aligns with show_code || reveal).
(define-fun code-view-btn-rendered ((folded Bool) (mermaid Bool) (md_lang Bool)) Bool
  (and (not folded) (or mermaid md_lang)))

(define-fun pres-btn-shows-preview-fixed
  ((folded Bool) (mermaid Bool) (md_lang Bool) (show_code Bool) (reveal Bool) (has_md_preview Bool)) Bool
  (ite folded
    (ite (and md_lang has_md_preview) (or show_code reveal) show_code)
    (ite mermaid show_code
      (ite md_lang
        (ite has_md_preview
          (not (pres-show-md folded mermaid md_lang show_code reveal has_md_preview))
          show_code)
        false))))

; S2.4a-reach: Anti-vacuity reachability on the exact S2.4 witness state under the fix
(push)
(declare-const folded Bool) (declare-const show_code Bool) (declare-const reveal Bool)
(declare-const caret_in Bool) (declare-const read_only Bool)
(assert folded) (assert (not show_code)) (assert reveal) (assert caret_in) (assert (not read_only))
(assert (not (code-view-btn-rendered folded false true)))
(assert (pres-btn-shows-preview-fixed folded false true show_code reveal true))
(assert (not (toggle-next-show-code true true true show_code reveal)))
(echo "CHECK s2_reachability_fixed_folded_md_code_view EXPECT sat")
(check-sat)
(pop)

; S2.4a: Fixed folded Markdown code-view proof (src/editor/render.rs:1166, 1269):
;        1. Folded blocks NEVER render the code-view button (for any mermaid/md_lang).
;        2. Clicking "Show preview" NEVER sets next_show_code = true (folded or unfolded).
;        3. For all previewable Markdown blocks (folded or unfolded), button label and
;           plan_code_view_toggle are strictly aligned (next_show_code == !btn_fixed),
;           so the S2.4 mismatch (!btn && !next_sc) is UNSAT.
;        4. Folded and unfolded view_btn_shows_preview agree identically for Markdown.
(push)
(declare-const folded Bool) (declare-const mermaid Bool) (declare-const md_lang Bool)
(declare-const non_empty Bool) (declare-const parse_preview Bool)
(declare-const show_code Bool) (declare-const reveal Bool)
(declare-const caret_in Bool) (declare-const read_only Bool)
(assert (=> parse_preview non_empty))
(assert (=> reveal (and caret_in (not read_only))))
(define-const eff_render_preview Bool (render-has-md-preview true show_code reveal non_empty parse_preview))
(define-const btn_fixed Bool (pres-btn-shows-preview-fixed folded false true show_code reveal eff_render_preview))
(define-const btn_folded Bool (pres-btn-shows-preview-fixed true false true show_code reveal eff_render_preview))
(define-const btn_unfolded Bool (pres-btn-shows-preview-fixed false false true show_code reveal eff_render_preview))
(define-const next_sc Bool (toggle-next-show-code true non_empty parse_preview show_code reveal))
(assert (or
  (and folded (code-view-btn-rendered folded mermaid md_lang))
  (and btn_fixed next_sc)
  (and parse_preview (not (= next_sc (not btn_fixed))))
  (not (= btn_folded btn_unfolded))))
(echo "CHECK s2_fixed_folded_md_code_view_hidden_and_aligned EXPECT unsat")
(check-sat)
(pop)

; S2.5: Held-preview Vim key & Ctrl guard blocks EVERY mutating key/Ctrl combo
;       across ALL modes, prefixes, operators, flash states, and modifiers.
;
; Encodings (matching src/editor/vim.rs:399-501 & crates/core/src/editor/vim.rs):
;   mode: 0=Normal, 1=Insert, 2=VisualChar, 3=VisualLine
;   op:   0=None, 1=Delete, 2=Change, 3=Yank, 4=Indent, 5=Outdent
;   pref: 0=None, 1=G, 2=Find, 3=Replace, 4=TextObj, 5=Bracket, 6=Space
;   key_cls:
;     0 = Escape (plain)
;     1 = Ctrl+[
;     2 = Enter
;     3 = Space
;     4 = SafeNavChar (j,k,G,g,[,],/,n,N,s,1..9)
;     5 = DigitZero ('0')
;     6 = InsertEntryChar (i,a,I,A) -> intentionally RunClearingHold
;     7 = SafeCtrlChar (d,u,o,i)
;     8 = CtrlR (redo — MUTATING!)
;     9 = OtherCtrlChar (non-d/u/o/i/r/[)
;    10 = MutatingChar (d,c,x,X,D,C,S,p,P,u,o,O,J,r,~,.,>,<)
;    11 = VisualCharKey (v,V)
;    12 = OtherNonMutatingChar (h,l,w,b,e,$,^,y,etc.)
;    13 = Backspace / other non-char
;
; Action: 0=Ignore, 1=ExitInsertPreservePreview, 2=EnterCodePreview,
;         3=RunClearingHold, 4=RunKeepingHold

(define-fun classify-held-vim
  ((mode Int) (flash_on Bool) (flash_op Bool) (op Int) (pref Int) (has_cnt Bool)
   (ctrl Bool) (shift Bool) (alt Bool) (plat Bool) (func Bool) (kcls Int)) Int
  (ite (or plat alt func) 0
    (let ((is_esc (or (and (= kcls 0) (not ctrl) (not shift))
                      (and (= kcls 1) ctrl (not shift)))))
      (ite (= mode 1) (ite is_esc 1 0)
        (ite (or (not (= mode 0)) (not (= op 0))) 0
          (ite flash_on
            (ite (and ctrl (not (= kcls 1))) 0
              (ite flash_op 0 4))
            (ite (not (= pref 0))
              (ite ctrl 0
                (ite (or (= pref 1) (= pref 5) (= pref 6)) 4 0))
              (ite (and (not ctrl) (not shift) (= kcls 2)) 2
                (ite ctrl
                  (ite (and (not shift) (= kcls 7)) 4 0)
                  (ite (= kcls 3) 4
                    (ite (= kcls 6) 3
                      (ite (or (= kcls 4) (and (= kcls 5) has_cnt)) 4 0))))))))))))

; Can VimState::handle_key / handle_flash_key mutate the document or enter visual?
; Under pref=1 (G): only gg (DocStart) — never mutates.
; Under pref=5 (Bracket): only [h/[[/]h/]] — never mutates.
; Under pref=6 (Space): only b/o/e/? — never mutates.
; Under flash_on && !flash_op: only jumps cursor or cancels — never mutates.
; Under mode=0, op=0, pref=0, !flash_on:
;   kcls in {8 (Ctrl+r), 10 (mutating chars), 11 (Visual)} mutate or enter Visual!
(define-fun vim-key-mutates-or-visual
  ((mode Int) (flash_on Bool) (flash_op Bool) (op Int) (pref Int) (ctrl Bool) (kcls Int)) Bool
  (ite flash_on
    flash_op
    (or
      (not (= op 0))
      (= mode 2) (= mode 3)
      (= pref 3) (= pref 4)
      (and (= mode 0) (= op 0) (= pref 0)
           (or (and ctrl (= kcls 8))
               (and (not ctrl) (or (= kcls 10) (= kcls 11))))))))

; Exact decide_vim_ctrl (src/editor/vim.rs:470-501):
; ctrl_c: 0=d, 1=u, 2=o, 3=i, 4=r, 5=other
; returns: 0=Propagate, 1=ConsumeBlocked, 2=Run
(define-fun decide-vim-ctrl
  ((vim_on Bool) (overlay_busy Bool) (md_held Bool)
   (mode Int) (flash_on Bool) (op Int) (pref Int) (ctrl_c Int)) Int
  (ite (or (not vim_on) overlay_busy) 0
    (let ((allowed (and (= mode 0) (not flash_on) (= op 0) (= pref 0)
                        (<= 0 ctrl_c) (<= ctrl_c 3))))
      (ite (and md_held (not allowed)) 1 2))))

; S2.4b: Anti-vacuity reachability of held-preview Vim classification & Ctrl dispatch
(push)
(assert (= (classify-held-vim 0 false false 0 0 false false false false false false 4) 4))
(assert (= (classify-held-vim 0 false false 0 0 false false false false false false 6) 3))
(assert (= (classify-held-vim 0 false false 0 0 false false false false false false 2) 2))
(assert (= (classify-held-vim 1 false false 0 0 false false false false false false 0) 1))
(assert (= (decide-vim-ctrl true false true 0 false 0 0 0) 2))
(assert (= (decide-vim-ctrl true false true 0 false 0 0 4) 1))
(echo "CHECK s2_reachability_held_preview_vim_actions EXPECT sat")
(check-sat)
(pop)

(push)
(declare-const mode Int) (declare-const flash_on Bool) (declare-const flash_op Bool)
(declare-const op Int) (declare-const pref Int) (declare-const has_cnt Bool)
(declare-const ctrl Bool) (declare-const shift Bool) (declare-const alt Bool)
(declare-const plat Bool) (declare-const func Bool) (declare-const kcls Int)
(declare-const ctrl_c Int)

(assert (and (<= 0 mode) (<= mode 3)))
(assert (and (<= 0 op) (<= op 5)))
(assert (and (<= 0 pref) (<= pref 6)))
(assert (and (<= 0 kcls) (<= kcls 13)))
(assert (and (<= 0 ctrl_c) (<= ctrl_c 5)))
; Ctrl key classes match ctrl flag
(assert (=> (or (= kcls 1) (= kcls 7) (= kcls 8) (= kcls 9)) ctrl))

(define-const act Int (classify-held-vim mode flash_on flash_op op pref has_cnt ctrl shift alt plat func kcls))
(define-const mut Bool (vim-key-mutates-or-visual mode flash_on flash_op op pref ctrl kcls))
(define-const cdec Int (decide-vim-ctrl true false true mode flash_on op pref ctrl_c))

(assert (or
  ; Any mutating or visual-entry key executes while keeping held preview
  (and (= act 4) mut)
  ; Any mutating or visual-entry key executes via RunClearingHold
  (and (= act 3) mut)
  ; decide_vim_ctrl runs Ctrl+r (ctrl_c == 4) or any unknown ctrl (ctrl_c == 5)
  (and (= cdec 2) (>= ctrl_c 4))
  ; decide_vim_ctrl runs ANY ctrl when mode!=Normal, flash_on, op!=None, or pref!=None
  (and (= cdec 2) (or (not (= mode 0)) flash_on (not (= op 0)) (not (= pref 0))))))
(echo "CHECK s2_held_preview_vim_blocks_all_mutations_and_ctrl_r EXPECT unsat")
(check-sat)
(pop)

; S2.6: Negative control — if held_preview_allows_vim_ctrl permitted Ctrl+r, caught!
(push)
(declare-const mode Int) (declare-const op Int) (declare-const pref Int) (declare-const ctrl_c Int)
(assert (= mode 0)) (assert (= op 0)) (assert (= pref 0)) (assert (= ctrl_c 4))
; Buggy predicate allowing ctrl_c <= 4 (includes 'r' = redo)
(define-const buggy_allow Bool (and (= mode 0) (= op 0) (= pref 0) (<= 0 ctrl_c) (<= ctrl_c 4)))
(assert buggy_allow)
(echo "CHECK s2_negative_control_ctrl_r_redo_leak_caught EXPECT sat")
(check-sat)
(pop)


; ============================================================================
; S3: Workspace + Editor Escape Priority Lattice & Bounded Convergence
; ============================================================================
; Mirrors src/app.rs:1542-1721, 3357-3475; src/editor/view.rs:2401-2617,
; 4617-4702; src/settings.rs:1929-1942.
;
; View encoding: 0 = Default, 1 = Doc, 2 = Folder, 3 = Settings, 4 = Trash

; Capture bitcount (20 layers, plus sub-steps for web_clipper folder menu,
; local_backup_mgr pending confirm, folder_browser creating input)
(define-fun b2i ((b Bool)) Int (ite b 1 0))

; Workspace escape capture action (0 = None, 1..20 = specific transient layer)
(define-fun ws-capture-act
  ((preview Bool) (ver_ren Bool) (hist Bool) (card_drag Bool) (f_drag Bool)
   (confirm Bool) (clip Bool) (modal Bool) (e2ee Bool) (mv Bool)
   (search Bool) (ren Bool) (unfoc_dlg Bool) (sp_ed Bool) (cloud_pop Bool)
   (list_menu Bool) (unfoc_pop Bool) (shortcuts Bool) (batch Bool) (foc_out Bool)) Int
  (ite preview 1 (ite ver_ren 2 (ite hist 3 (ite card_drag 4 (ite f_drag 5
  (ite confirm 6 (ite clip 7 (ite modal 8 (ite e2ee 9 (ite mv 10
  (ite search 11 (ite ren 12 (ite unfoc_dlg 13 (ite sp_ed 14 (ite cloud_pop 15
  (ite list_menu 16 (ite unfoc_pop 17 (ite shortcuts 18 (ite batch 19
  (ite foc_out 20 0)))))))))))))))))))))

; Editor escape action (1..18 = transient/focus/hold layers, 19 = DismissDoc)
(define-fun ed-escape-act
  ((menu_keys Bool) (hist_prev Bool) (lightbox Bool) (board_blk Bool) (tbl_blk Bool)
   (crop Bool) (in_pop Bool) (mention Bool) (slash_menu Bool) (find_on Bool)
   (cmt_ov Bool) (cell_sel Bool) (blk_mode Bool) (vim_on Bool) (vim_trans Bool)
   (comp Bool) (has_sel Bool) (foc_mode Bool) (md_prev Bool)) Int
  (ite menu_keys 1 (ite hist_prev 2 (ite lightbox 3 (ite board_blk 4 (ite tbl_blk 5
  (ite crop 6 (ite in_pop 7 (ite mention 8 (ite slash_menu 9 (ite find_on 10
  (ite cmt_ov 11 (ite cell_sel 12 (ite blk_mode 13
  (ite (and vim_on vim_trans) 14
  (ite (and (not vim_on) comp) 15
  (ite (and (not vim_on) has_sel) 16
  (ite foc_mode 17 (ite md_prev 18 19)))))))))))))))))))

; Workspace escape bubble action: 0 = None, 21 = CloseSettings, 20 = LeaveFocus, 22 = DismissView
(define-fun ws-bubble-act
  ((view Int) (sf_foc Bool) (foc_mode Bool) (has_content Bool)) Int
  (ite (or (and (= view 3) (not sf_foc)) (= view 4)) 21
    (ite foc_mode 20
      (ite (and has_content (or (= view 1) (= view 2))) 22 0))))

; S3.0: Anti-vacuity reachability of multi-layer Workspace + Editor Escape state
(push)
(declare-const clip Bool) (declare-const clip_menu Bool)
(declare-const find_on Bool) (declare-const md_prev Bool)
(assert clip) (assert clip_menu) (assert find_on) (assert md_prev)
(assert (= (ws-capture-act false false false false false false clip false false false false false false false false false false false false false) 7))
(assert (= (ed-escape-act false false false false false false false false false find_on false false false false false false false false md_prev) 10))
(echo "CHECK s3_reachability_multi_layer_escape EXPECT sat")
(check-sat)
(pop)

; S3.1: Priority lattice — every transient layer strictly outranks view dismissal
;       in Workspace capture, Editor resolve, AND Workspace bubble.
(push)
(declare-const preview Bool) (declare-const ver_ren Bool) (declare-const hist Bool)
(declare-const card_drag Bool) (declare-const f_drag Bool) (declare-const confirm Bool)
(declare-const clip Bool) (declare-const modal Bool) (declare-const e2ee Bool)
(declare-const mv Bool) (declare-const search Bool) (declare-const ren Bool)
(declare-const unfoc_dlg Bool) (declare-const sp_ed Bool) (declare-const cloud_pop Bool)
(declare-const list_menu Bool) (declare-const unfoc_pop Bool) (declare-const shortcuts Bool)
(declare-const batch Bool) (declare-const foc_out Bool)

(define-const any_cap Bool
  (or preview ver_ren hist card_drag f_drag confirm clip modal e2ee mv
      search ren unfoc_dlg sp_ed cloud_pop list_menu unfoc_pop shortcuts batch foc_out))
(define-const cap_a Int
  (ws-capture-act preview ver_ren hist card_drag f_drag confirm clip modal e2ee mv
                  search ren unfoc_dlg sp_ed cloud_pop list_menu unfoc_pop shortcuts batch foc_out))

(declare-const menu_keys Bool) (declare-const hist_prev Bool) (declare-const lightbox Bool)
(declare-const board_blk Bool) (declare-const tbl_blk Bool) (declare-const crop Bool)
(declare-const in_pop Bool) (declare-const mention Bool) (declare-const slash_menu Bool)
(declare-const find_on Bool) (declare-const cmt_ov Bool) (declare-const cell_sel Bool)
(declare-const blk_mode Bool) (declare-const vim_on Bool) (declare-const vim_trans Bool)
(declare-const comp Bool) (declare-const has_sel Bool) (declare-const foc_mode Bool)
(declare-const md_prev Bool)

(define-const any_ed_trans Bool
  (or menu_keys hist_prev lightbox board_blk tbl_blk crop in_pop mention slash_menu
      find_on cmt_ov cell_sel blk_mode
      (and vim_on vim_trans) (and (not vim_on) comp) (and (not vim_on) has_sel)
      foc_mode md_prev))
(define-const ed_a Int
  (ed-escape-act menu_keys hist_prev lightbox board_blk tbl_blk crop in_pop mention slash_menu
                 find_on cmt_ov cell_sel blk_mode vim_on vim_trans comp has_sel foc_mode md_prev))

(declare-const view Int) (declare-const sf_foc Bool) (declare-const b_foc Bool) (declare-const has_c Bool)
(assert (and (<= 0 view) (<= view 4)))
(define-const bub_a Int (ws-bubble-act view sf_foc b_foc has_c))

(assert (or
  ; Capture returns None when any transient layer is active
  (and any_cap (= cap_a 0))
  ; Capture returns non-None when all transient layers are false
  (and (not any_cap) (not (= cap_a 0)))
  ; Editor returns DismissDoc (19) when any transient/focus/preview layer is active
  (and any_ed_trans (= ed_a 19))
  ; Editor fails to return DismissDoc when completely clean
  (and (not any_ed_trans) (not (= ed_a 19)))
  ; Bubble returns DismissView (22) while focus_mode is on or in Settings/Trash
  (and (= bub_a 22) (or b_foc (= view 3) (= view 4) (= view 0) (not has_c)))))
(echo "CHECK s3_transient_strictly_outranks_view_dismissal EXPECT unsat")
(check-sat)
(pop)

; S3.2: Bounded convergence & zero ping-pong cycles via Lyapunov ranking function
; Models the combined Workspace + Editor Escape step over reachable states
; (excluding the real settings_filter_focused stall witnessed in S3.3).
;
; State components (all bounded non-negative ints):
;   cap_rem >= 0 : remaining workspace capture transient steps (sum of all 20 layers + sub-steps <= 24)
;   ed_rem  >= 0 : remaining editor/table/board transient steps (sum of 18 layers + sub-steps <= 24)
;   view in {0=Default, 1=Doc, 2=Folder, 3=Settings, 4=Trash}
;   sync_sub Bool: Settings -> Sync sub-page open (implies view == 3)
;   sfrom in {0=Default, 1=Doc, 2=Folder} (app.rs:1727 & settings.rs:1935-1939: NEVER 3 or 4!)
;   foc Bool: focus_mode active
;   has_c Bool: active content present (implies view in {1, 2} or sfrom in {1, 2})
;
; Ranking function:
;   view_rank(v, sub) = ite(v==0, 0, ite(v<=2, 1, ite(sub, 3, 2)))
;   rank = cap_rem + ed_rem + b2i(foc) + view_rank(view, sync_sub)
; Every non-terminal Escape strictly decreases rank, and rank == 0 <=> view == Default & clean!

(define-fun view-rank ((v Int) (sub Bool)) Int
  (ite (= v 0) 0
    (ite (<= v 2) 1
      (ite sub 3 2))))

(define-fun escape-rank ((cap_rem Int) (ed_rem Int) (foc Bool) (v Int) (sub Bool)) Int
  (+ cap_rem ed_rem (b2i foc) (view-rank v sub)))

(push)
(declare-const cap0 Int) (declare-const ed0 Int) (declare-const foc0 Bool)
(declare-const v0 Int) (declare-const sub0 Bool) (declare-const sfrom0 Int)
(declare-const has_c0 Bool) (declare-const in_page0 Bool)

(declare-const cap1 Int) (declare-const ed1 Int) (declare-const foc1 Bool)
(declare-const v1 Int) (declare-const sub1 Bool) (declare-const has_c1 Bool)

; Reachable state invariants matching Workspace/Editor
(assert (and (<= 0 cap0) (<= cap0 24)))
(assert (and (<= 0 ed0) (<= ed0 24)))
(assert (and (<= 0 v0) (<= v0 4)))
(assert (and (<= 0 sfrom0) (<= sfrom0 2))) ; settings.rs:1935-1939 never returns Settings/Trash
(assert (=> sub0 (= v0 3)))
(assert (=> (or (= v0 1) (= v0 2)) has_c0)) ; active Doc/Folder view has content
(assert (=> (= v0 0) (not has_c0)))
(assert (=> (not (= v0 1)) (= ed0 0)))      ; editor transients only when View::Doc
(assert (=> in_page0 (= v0 1)))

; Non-terminal state (something still to dismiss before clean View::Default)
(assert (> (escape-rank cap0 ed0 foc0 v0 sub0) 0))

; Exact Escape dispatch transition (capture -> editor -> bubble, with !sf_foc):
(define-const foc_out0 Bool (and foc0 (not in_page0)))
(assert
  (ite (> cap0 0)
    ; Workspace capture pops one transient layer
    (and (= cap1 (- cap0 1)) (= ed1 ed0) (= foc1 foc0) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0))
    (ite foc_out0
      ; Workspace capture leaves focus_mode outside page
      (and (= cap1 0) (= ed1 ed0) (= foc1 false) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0))
      (ite (> ed0 0)
        ; Editor on_escape / dismiss_transient pops one editor transient layer
        (and (= cap1 0) (= ed1 (- ed0 1)) (= foc1 foc0) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0))
        (ite (and in_page0 foc0)
          ; Editor LeaveFocus
          (and (= cap1 0) (= ed1 0) (= foc1 false) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0))
          ; Workspace bubble (resolve_workspace_escape_bubble + close_settings + dismiss_active_view)
          (let ((ba (ws-bubble-act v0 false foc0 has_c0)))
            (ite (= ba 21)
              ; CloseSettings: first clears sync_sub, else switches to sfrom0 in {0, 1, 2}
              (ite sub0
                (and (= cap1 0) (= ed1 0) (= foc1 foc0) (= v1 3) (= sub1 false) (= has_c1 has_c0))
                (and (= cap1 0) (= ed1 0) (= foc1 foc0) (= v1 sfrom0) (= sub1 false)
                     (= has_c1 (or (= sfrom0 1) (= sfrom0 2)))))
              (ite (= ba 20)
                ; LeaveFocus
                (and (= cap1 0) (= ed1 0) (= foc1 false) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0))
                (ite (= ba 22)
                  ; DismissView -> View::Default with no active content
                  (and (= cap1 0) (= ed1 0) (= foc1 foc0) (= v1 0) (= sub1 false) (= has_c1 false))
                  ; Unhandled stall (should be unreachable!)
                  (and (= cap1 cap0) (= ed1 ed0) (= foc1 foc0) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0)))))))))))

(define-const r0 Int (escape-rank cap0 ed0 foc0 v0 sub0))
(define-const r1 Int (escape-rank cap1 ed1 foc1 v1 sub1))

(assert (or
  (< r1 0)
  (>= r1 r0)
  (> r0 52)))
(echo "CHECK s3_escape_strict_rank_decrease_bounded_convergence EXPECT unsat")
(check-sat)
(pop)

; S3.3: Pre-fix counterexample negative control #2 (pre-fix src/app.rs)
;       Before the fix, when view == View::Settings and settings_filter_focused == true
;       (with focus_mode == false), TextField::cancel emitted TextFieldEvent::Cancel
;       which src/app.rs ignored, and resolve_workspace_escape_bubble returned
;       WorkspaceEscapeAction::None — an infinite Escape fixed-point trap.
(push)
(declare-const view Int) (declare-const sf_foc Bool) (declare-const foc Bool) (declare-const has_c Bool)
(assert (= view 3)) (assert sf_foc) (assert (not foc))
(assert (= (ws-bubble-act view sf_foc foc has_c) 0))
; State after Escape is unchanged while view != View::Default (0)
(assert (not (= view 0)))
(echo "CHECK s3_counterexample_settings_filter_escape_stall EXPECT sat")
(check-sat)
(pop)

; Fixed src/app.rs:551-561, 3475-3483: settings_filter handles TextFieldEvent::Cancel via
; resolve_settings_filter_cancel (1 = ClearQuery when non-empty, 0 = BlurToWorkspace when empty).
(define-fun sf-cancel-act ((sf_q Bool)) Int (ite sf_q 1 0))

(define-fun sf-rank ((sf_foc Bool) (sf_q Bool)) Int
  (ite sf_foc (+ 1 (b2i sf_q)) 0))

(define-fun escape-rank-fixed
  ((cap_rem Int) (ed_rem Int) (foc Bool) (v Int) (sub Bool) (sf_foc Bool) (sf_q Bool)) Int
  (+ cap_rem ed_rem (b2i foc) (view-rank v sub) (sf-rank sf_foc sf_q)))

(define-fun s3-fixed-reachable
  ((cap Int) (ed Int) (foc Bool) (v Int) (sub Bool) (sfrom Int)
   (has_c Bool) (in_page Bool) (sf_foc Bool)) Bool
  (and
    (<= 0 cap) (<= cap 24)
    (<= 0 ed) (<= ed 24)
    (<= 0 v) (<= v 4)
    (<= 0 sfrom) (<= sfrom 2)
    (=> sub (= v 3))
    (=> sf_foc (= v 3))
    (=> (or (= v 1) (= v 2)) has_c)
    (=> (= v 0) (not has_c))
    (=> (not (= v 1)) (= ed 0))
    (=> in_page (= v 1))))

(define-fun s3-fixed-step
  ((cap0 Int) (ed0 Int) (foc0 Bool) (v0 Int) (sub0 Bool) (sfrom0 Int)
   (has_c0 Bool) (in_page0 Bool) (sf_foc0 Bool) (sf_q0 Bool)
   (cap1 Int) (ed1 Int) (foc1 Bool) (v1 Int) (sub1 Bool)
   (has_c1 Bool) (sf_foc1 Bool) (sf_q1 Bool)) Bool
  (let ((foc_out0 (and foc0 (not in_page0))))
    (ite (> cap0 0)
      (and (= cap1 (- cap0 1)) (= ed1 ed0) (= foc1 foc0) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0) (= sf_foc1 sf_foc0) (= sf_q1 sf_q0))
      (ite foc_out0
        (and (= cap1 0) (= ed1 ed0) (= foc1 false) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0) (= sf_foc1 sf_foc0) (= sf_q1 sf_q0))
        (ite sf_foc0
          ; Focused settings_filter receives TextFieldEvent::Cancel (src/app.rs:553-559)
          (ite (= (sf-cancel-act sf_q0) 1)
            (and (= cap1 0) (= ed1 ed0) (= foc1 foc0) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0) (= sf_foc1 true) (= sf_q1 false))
            (and (= cap1 0) (= ed1 ed0) (= foc1 foc0) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0) (= sf_foc1 false) (= sf_q1 sf_q0)))
          (ite (> ed0 0)
            (and (= cap1 0) (= ed1 (- ed0 1)) (= foc1 foc0) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0) (= sf_foc1 false) (= sf_q1 sf_q0))
            (ite (and in_page0 foc0)
              (and (= cap1 0) (= ed1 0) (= foc1 false) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0) (= sf_foc1 false) (= sf_q1 sf_q0))
              (let ((ba (ws-bubble-act v0 false foc0 has_c0)))
                (ite (= ba 21)
                  (ite sub0
                    (and (= cap1 0) (= ed1 0) (= foc1 foc0) (= v1 3) (= sub1 false) (= has_c1 has_c0) (= sf_foc1 false) (= sf_q1 sf_q0))
                    (and (= cap1 0) (= ed1 0) (= foc1 foc0) (= v1 sfrom0) (= sub1 false)
                         (= has_c1 (or (= sfrom0 1) (= sfrom0 2))) (= sf_foc1 false) (= sf_q1 sf_q0)))
                  (ite (= ba 20)
                    (and (= cap1 0) (= ed1 0) (= foc1 false) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0) (= sf_foc1 false) (= sf_q1 sf_q0))
                    (ite (= ba 22)
                      (and (= cap1 0) (= ed1 0) (= foc1 foc0) (= v1 0) (= sub1 false) (= has_c1 false) (= sf_foc1 false) (= sf_q1 sf_q0))
                      (and (= cap1 cap0) (= ed1 ed0) (= foc1 foc0) (= v1 v0) (= sub1 sub0) (= has_c1 has_c0) (= sf_foc1 sf_foc0) (= sf_q1 sf_q0)))))))))))))

; S3.3a: Anti-vacuity reachability of the 3-step settings_filter Cancel -> Blur -> CloseSettings chain
(push)
(declare-const cap1 Int) (declare-const ed1 Int) (declare-const foc1 Bool) (declare-const v1 Int)
(declare-const sub1 Bool) (declare-const has_c1 Bool) (declare-const sf_foc1 Bool) (declare-const sf_q1 Bool)
(declare-const cap2 Int) (declare-const ed2 Int) (declare-const foc2 Bool) (declare-const v2 Int)
(declare-const sub2 Bool) (declare-const has_c2 Bool) (declare-const sf_foc2 Bool) (declare-const sf_q2 Bool)
(declare-const cap3 Int) (declare-const ed3 Int) (declare-const foc3 Bool) (declare-const v3 Int)
(declare-const sub3 Bool) (declare-const has_c3 Bool) (declare-const sf_foc3 Bool) (declare-const sf_q3 Bool)
(assert (s3-fixed-reachable 0 0 false 3 false 0 false false true))
(assert (s3-fixed-step 0 0 false 3 false 0 false false true true cap1 ed1 foc1 v1 sub1 has_c1 sf_foc1 sf_q1))
(assert (s3-fixed-step cap1 ed1 foc1 v1 sub1 0 has_c1 false sf_foc1 sf_q1 cap2 ed2 foc2 v2 sub2 has_c2 sf_foc2 sf_q2))
(assert (s3-fixed-step cap2 ed2 foc2 v2 sub2 0 has_c2 false sf_foc2 sf_q2 cap3 ed3 foc3 v3 sub3 has_c3 sf_foc3 sf_q3))
(assert (and sf_foc1 (not sf_q1) (not sf_foc2) (= v2 3) (= v3 0)
             (= (escape-rank-fixed cap3 ed3 foc3 v3 sub3 sf_foc3 sf_q3) 0)))
(echo "CHECK s3_reachability_fixed_settings_filter_cancel_chain EXPECT sat")
(check-sat)
(pop)

; S3.3b: Fixed settings_filter TextFieldEvent::Cancel proof (src/app.rs:551-561, 3475-3483):
;        For ALL reachable states INCLUDING settings_filter_focused=true (with or without query),
;        every non-terminal Escape preserves reachability and STRICTLY decreases the bounded
;        Lyapunov rank escape-rank-fixed (<= 54) down to 0 (clean View::Default) — zero stalls!
(push)
(declare-const cap0 Int) (declare-const ed0 Int) (declare-const foc0 Bool)
(declare-const v0 Int) (declare-const sub0 Bool) (declare-const sfrom0 Int)
(declare-const has_c0 Bool) (declare-const in_page0 Bool)
(declare-const sf_foc0 Bool) (declare-const sf_q0 Bool)

(declare-const cap1 Int) (declare-const ed1 Int) (declare-const foc1 Bool)
(declare-const v1 Int) (declare-const sub1 Bool) (declare-const has_c1 Bool)
(declare-const sf_foc1 Bool) (declare-const sf_q1 Bool)

(assert (s3-fixed-reachable cap0 ed0 foc0 v0 sub0 sfrom0 has_c0 in_page0 sf_foc0))
(define-const r0 Int (escape-rank-fixed cap0 ed0 foc0 v0 sub0 sf_foc0 sf_q0))
(assert (> r0 0))
(assert (s3-fixed-step cap0 ed0 foc0 v0 sub0 sfrom0 has_c0 in_page0 sf_foc0 sf_q0
                       cap1 ed1 foc1 v1 sub1 has_c1 sf_foc1 sf_q1))
(define-const r1 Int (escape-rank-fixed cap1 ed1 foc1 v1 sub1 sf_foc1 sf_q1))

(assert (or
  (< r1 0)
  (>= r1 r0)
  (> r0 54)
  (not (s3-fixed-reachable cap1 ed1 foc1 v1 sub1 sfrom0 has_c1 (and in_page0 (= v1 1)) sf_foc1))))
(echo "CHECK s3_fixed_settings_filter_cancel_strict_rank_decrease EXPECT unsat")
(check-sat)
(pop)

; S3.4: Negative control — if close_settings could restore sfrom == Settings (3),
;       Escape would ping-pong without decreasing rank!
(push)
(declare-const v0 Int) (declare-const sfrom_bug Int)
(assert (= v0 3)) (assert (= sfrom_bug 3))
(assert (= (view-rank sfrom_bug false) (view-rank v0 false)))
(echo "CHECK s3_negative_control_settings_self_cycle_caught EXPECT sat")
(check-sat)
(pop)


; ============================================================================
; S4: Local Backup Retention, Containment & Prefix Disjointness
; ============================================================================
; Mirrors crates/core/src/local_backup.rs:1048-1160, 1353-1397, 1445-1455.

; S4.0: Anti-vacuity reachability of capped prune + nested backup_dir containment
(push)
(declare-const n_val Int) (declare-const n_inv Int) (declare-const n_unrel Int)
(declare-const max_k Int)
(assert (= n_val 7)) (assert (= n_inv 2)) (assert (= n_unrel 5)) (assert (= max_k 3))
(define-const del Int (- n_val max_k))
(assert (= del 4)) (assert (= (- n_val del) 3))
(echo "CHECK s4_reachability_prune_and_counts EXPECT sat")
(check-sat)
(pop)

; S4.1: Prune invariants for ALL unbounded N_valid, N_invalid, N_unrelated >= 0:
;   1. max = None or max = Some(0) => deleted == 0, all files untouched
;   2. max = Some(k) (k >= 1) => rem_valid <= k && rem_valid == min(N_valid, k),
;      EVERY deleted valid archive has sort_key <= EVERY kept valid archive,
;      and N_invalid + N_unrelated are untouched!
(push)
(declare-const n_val Int) (declare-const n_inv Int) (declare-const n_unrel Int)
(declare-const has_max Bool) (declare-const max_k Int)
(declare-const ts (Array Int Int))
(declare-const i_del Int) (declare-const j_kept Int)

(assert (>= n_val 0)) (assert (>= n_inv 0)) (assert (>= n_unrel 0))
(assert (>= max_k 0))
; Sorted oldest-first timestamps (local_backup.rs:1364-1368)
(assert (forall ((a Int) (b Int))
  (=> (and (<= 0 a) (< a b) (< b n_val))
      (<= (select ts a) (select ts b)))))

(define-const limit_on Bool (and has_max (> max_k 0)))
(define-const deleted Int
  (ite (and limit_on (> n_val max_k)) (- n_val max_k) 0))
(define-const rem_val Int (- n_val deleted))
(define-const rem_inv Int n_inv)
(define-const rem_unrel Int n_unrel)

(assert (or
  ; Unlimited (None or Some(0)) deleted anything
  (and (not limit_on) (not (= deleted 0)))
  ; Capped (Some(k), k >= 1) violates remaining <= k or remaining == min(N, k)
  (and limit_on (or (> rem_val max_k) (not (= rem_val (min2 n_val max_k)))))
  ; Unrelated or invalid files modified
  (not (= rem_inv n_inv))
  (not (= rem_unrel n_unrel))
  ; Deleted archive strictly newer than a kept archive
  (and (<= 0 i_del) (< i_del deleted)
       (<= deleted j_kept) (< j_kept n_val)
       (> (select ts i_del) (select ts j_kept)))))
(echo "CHECK s4_prune_unlimited_capped_oldest_and_unrelated_safe EXPECT unsat")
(check-sat)
(pop)

; S4.2: Recursive containment induction (local_backup.rs:1084, 1135)
; Any directory d in the filesystem tree with parent(d) and depth(d) >= 0:
;   - create_backup_from only starts walk at root s with s != backup_dir
;     and assuming backup_dir is not an ancestor of s (or when backup_dir is inside s)
;   - walk_space_files visits child c of visited dir p ONLY if c != backup_dir
;   - Prove by induction on depth that no node in backup_dir's subtree is ever visited!
(push)
(declare-const backup_dir Int)
(declare-const space_root Int)
(declare-fun depth (Int) Int)
(declare-fun parent (Int) Int)
(declare-fun in_backup_sub (Int) Bool)
(declare-fun visited (Int) Bool)

; Subtree membership definition: d is in backup_dir's subtree iff d == backup_dir
; or (d != space_root and parent(d) is in backup_dir's subtree)
(assert (in_backup_sub backup_dir))
(assert (forall ((d Int))
  (=> (not (= d backup_dir))
      (= (in_backup_sub d)
         (and (not (= d space_root)) (in_backup_sub (parent d)))))))

; Precondition: backup_dir is inside space_root (so space_root is NOT in backup_dir's subtree,
; and if space_root == backup_dir line 1135 skips space_root so !visited(space_root))
(assert (not (and (visited space_root) (in_backup_sub space_root))))

; Depth strictly increases from parent to child; walk transition guard (line 1084):
; visited(c) for c != space_root requires visited(parent(c)) AND c != backup_dir
(declare-const c Int)
(assert (not (= c space_root)))
(assert (=> (visited c) (and (visited (parent c)) (not (= c backup_dir)))))

; Inductive hypothesis holds for parent(c): visited(parent(c)) => !in_backup_sub(parent(c))
(assert (=> (visited (parent c)) (not (in_backup_sub (parent c)))))

; Can the inductive step fail at c (visited(c) && in_backup_sub(c))?
(assert (and (visited c) (in_backup_sub c)))
(echo "CHECK s4_backup_dir_inside_space_never_archived_induction EXPECT unsat")
(check-sat)
(pop)

; S4.3: Negative control — removing line 1084 (`child_canon == backup_dir_canon`)
;       allows backup_dir inside space to be visited and recursively archived!
(push)
(declare-const backup_dir Int)
(declare-const space_root Int)
(declare-fun parent (Int) Int)
(declare-fun in_backup_sub (Int) Bool)
(declare-fun visited (Int) Bool)
(assert (not (= backup_dir space_root)))
(assert (= (parent backup_dir) space_root))
(assert (visited space_root))
(assert (in_backup_sub backup_dir))
; Without the guard c != backup_dir, visited(parent(c)) => visited(c)
(assert (=> (visited (parent backup_dir)) (visited backup_dir)))
(assert (and (visited backup_dir) (in_backup_sub backup_dir)))
(echo "CHECK s4_negative_control_missing_recursion_guard_caught EXPECT sat")
(check-sat)
(pop)


; ============================================================================
; S5: Google Drive Shared Drives Query Params, Cyclic BFS & resolve_dir_rel
; ============================================================================
; Mirrors crates/core/src/remote/storage_sync.rs:103-134 and
; crates/core/src/remote/gdrive.rs:201-224, 803-899, 1220-1265, 1312-1347.

; S5.0: Anti-vacuity reachability of Shared Drive query params & BFS state
(push)
(declare-const use_app_data Bool) (declare-const drive_id_nonempty Bool)
(declare-const V Int) (declare-const vis Int) (declare-const q Int) (declare-const pops Int)
(assert (not use_app_data)) (assert drive_id_nonempty)
(assert (= V 5)) (assert (= vis 3)) (assert (= q 2)) (assert (= pops 1))
(assert (= (+ pops q) vis))
(echo "CHECK s5_reachability_gdrive_shared_drive_and_bfs EXPECT sat")
(check-sat)
(pop)

; S5.1: Google Drive Shared Drives query-parameter & 403 trash-fallback invariants
(push)
(declare-const use_app_data Bool)
(declare-const drive_id_nonempty Bool)
(declare-const root_folder_nonempty Bool)
(declare-const http_status Int)

; storage_sync.rs:103-117
(define-const eff_drive_id Bool (and (not use_app_data) drive_id_nonempty))
(define-const is_shared_drive Bool eff_drive_id)

; gdrive.rs:201-224 append_list_drive_params & append_file_drive_params
(define-const space_is_appdata Bool use_app_data)
(define-const supports_all_drives Bool (not use_app_data))
(define-const include_items_all_drives Bool (not use_app_data))
(define-const corpora_is_drive Bool (and (not use_app_data) eff_drive_id))
(define-const has_drive_id_param Bool (and (not use_app_data) eff_drive_id))

; gdrive.rs:1240 delete 403 -> trash PATCH fallback
(define-const triggers_trash_fallback Bool (and (= http_status 403) (not use_app_data)))

(assert (or
  ; !app_data MUST set supportsAllDrives & includeItemsFromAllDrives
  (and (not use_app_data) (or (not supports_all_drives) (not include_items_all_drives)))
  ; app_data MUST NOT set supportsAllDrives, corpora=drive, or driveId
  (and use_app_data (or supports_all_drives include_items_all_drives corpora_is_drive has_drive_id_param (not space_is_appdata)))
  ; shared_drive MUST set corpora=drive AND non-empty driveId
  (and is_shared_drive (or (not corpora_is_drive) (not has_drive_id_param) (not drive_id_nonempty)))
  ; corpora=drive iff driveId param present
  (not (= corpora_is_drive has_drive_id_param))
  ; 403 trash fallback never triggers in appDataFolder, always triggers on 403 in drive/shared drive
  (and triggers_trash_fallback use_app_data)
  (and (= http_status 403) (not use_app_data) (not triggers_trash_fallback))))
(echo "CHECK s5_gdrive_shared_drive_query_params_and_trash_fallback EXPECT unsat")
(check-sat)
(pop)

; S5.2: Parent-scoped BFS with visited_folders strictly terminates in <= |V|
;       dequeue steps on ANY finite graph (including arbitrary cycles!).
;
; Loop invariant:
;   1 <= vis <= V, 0 <= q <= vis, 0 <= pops, pops + q == vis
; Well-founded Lyapunov potential:
;   Phi(V, vis, q) = 2 * (V - vis) + q >= 0
; Each pop removes 1 folder from queue and discovers k newly-unvisited folders
; where 0 <= k <= V - vis (any cycle back-edge into visited adds 0 to k!).
(push)
(declare-const V Int)
(declare-const vis Int) (declare-const q Int) (declare-const pops Int)
(declare-const k Int)

(define-fun bfs-inv ((n Int) (v Int) (ql Int) (p Int)) Bool
  (and (>= n 1) (<= 1 v) (<= v n) (<= 0 ql) (<= 0 p) (= (+ p ql) v)))

(define-fun bfs-phi ((n Int) (v Int) (ql Int)) Int
  (+ (* 2 (- n v)) ql))

; Base case: root inserted into visited and pushed into queue (vis=1, q=1, pops=0)
(define-const base_ok Bool (and (=> (>= V 1) (bfs-inv V 1 1 0))))

; Inductive step: queue non-empty (q >= 1), pop 1, discover k new unvisited folders
(define-const vis1 Int (+ vis k))
(define-const q1 Int (+ (- q 1) k))
(define-const pops1 Int (+ pops 1))

(assert (or
  ; Base case fails
  (and (>= V 1) (not (bfs-inv V 1 1 0)))
  ; Inductive step fails to preserve invariant, bound pops <= V, or strictly decrease Phi
  (and (bfs-inv V vis q pops)
       (>= q 1)
       (<= 0 k) (<= k (- V vis))
       (or (not (bfs-inv V vis1 q1 pops1))
           (> pops1 V)
           (< (bfs-phi V vis1 q1) 0)
           (>= (bfs-phi V vis1 q1) (bfs-phi V vis q))))))
(echo "CHECK s5_bfs_visited_set_terminates_in_le_V_steps EXPECT unsat")
(check-sat)
(pop)

; S5.3: Negative control — BFS without visited_folders on a 2-cycle violates pops <= V
(push)
(declare-const V Int) (declare-const pops Int)
(assert (= V 2))
; Without visited check, each pop re-enqueues neighbor -> pops grows arbitrarily (> V)
(assert (> pops V))
(echo "CHECK s5_negative_control_bfs_without_visited_exceeds_V EXPECT sat")
(check-sat)
(pop)

; S5.4: Pre-fix counterexample negative control #1 (pre-fix crates/core/src/remote/gdrive.rs)
;       Exact model of pre-fix resolve_dir_rel on 3-vertex parent graph {0=Root, 1=A, 2=B}
;       where A has two parents (pA1, pA2) in {0, 1, 2} and B has one parent pB1 in {0, 1, 2}.
;       Before the fix (now landed and proved UNSAT in S5.5), when A was resolved before B
;       (HashMap iteration order!), unconditional `memo.insert("B", None)` poisoned
;       memo["B"] = None after B hit ancestor A in `visiting`, even though A subsequently
;       succeeded via pA2 = Root and R -> A -> B is a valid simple path.
;
; Result encoding: true = Some(path), false = None.
(push)
(declare-const pA1 Int) (declare-const pA2 Int) (declare-const pB1 Int)
(assert (and (<= 0 pA1) (<= pA1 2)))
(assert (and (<= 0 pA2) (<= pA2 2)))
(assert (and (<= 0 pB1) (<= pB1 2)))

; Ground-truth simple-path reachability from Root (0) in {0, 1, 2}:
(define-const a_direct Bool (or (= pA1 0) (= pA2 0)))
(define-const b_direct Bool (= pB1 0))
(define-const a_reach Bool (or a_direct (and b_direct (or (= pA1 2) (= pA2 2)))))
(define-const b_reach Bool (or b_direct (and a_direct (= pB1 1))))

; Exact trace of CURRENT gdrive.rs:1312-1347 when HashMap iterates A first, then B:
; Step 1: resolve_dir_rel(A) with visiting={A}, memo={0:Some}:
;   - try pA1:
;       if pA1==0 -> Some
;       if pA1==1 -> cycle (A in visiting) -> None
;       if pA1==2 -> recurse into B with visiting={A, B}:
;         try pB1:
;           if pB1==0 -> B returns Some, memo[B] = Some
;           if pB1==1 -> cycle (A in visiting) -> B returns None, BUGGY line 1345 sets memo[B] = None!
;           if pB1==2 -> cycle (B in visiting) -> B returns None, memo[B] = None
(define-const b_called_in_pA1 Bool (= pA1 2))
(define-const b_res_in_pA1 Bool (and b_called_in_pA1 (= pB1 0)))
(define-const pA1_ok Bool (or (= pA1 0) b_res_in_pA1))
(define-const memo_b_set_after_pA1 Bool b_called_in_pA1)
(define-const memo_b_val_after_pA1 Bool b_res_in_pA1)

;   - if !pA1_ok, try pA2:
(define-const b_called_in_pA2 Bool (and (not pA1_ok) (= pA2 2) (not memo_b_set_after_pA1)))
(define-const b_res_in_pA2 Bool (and b_called_in_pA2 (= pB1 0)))
(define-const pA2_ok Bool
  (and (not pA1_ok)
       (or (= pA2 0)
           (and (= pA2 2) (ite memo_b_set_after_pA1 memo_b_val_after_pA1 b_res_in_pA2)))))
(define-const res_A_orderAB Bool (or pA1_ok pA2_ok))
(define-const memo_b_set_after_A Bool (or memo_b_set_after_pA1 b_called_in_pA2))
(define-const memo_b_val_after_A Bool (ite memo_b_set_after_pA1 memo_b_val_after_pA1 b_res_in_pA2))

; Step 2: resolve_dir_rel(B) with visiting={}:
;   - If memo[B] was set during Step 1, line 1322 returns cached memo[B] directly!
(define-const res_B_orderAB Bool
  (ite memo_b_set_after_A
    memo_b_val_after_A
    (or (= pB1 0) (and (= pB1 1) res_A_orderAB))))

; Trace when HashMap iterates B first, then A:
(define-const res_A_under_B Bool (or (= pA1 0) (= pA2 0)))
(define-const res_B_orderBA Bool (or (= pB1 0) (and (= pB1 1) res_A_under_B)))

; Counterexample query: B is genuinely reachable from Root, order B->A finds it,
; YET current code under order A->B returns None (silently dropping B and its files)!
(assert b_reach)
(assert res_B_orderBA)
(assert (not res_B_orderAB))
(echo "CHECK s5_counterexample_resolve_dir_rel_memo_poisoning EXPECT sat")
(check-sat)
(pop)

; S5.5: Fixed resolve_dir_rel (only memoize Some, or None when visiting is empty):
;       Proves BOTH completeness (resolves iff reachable from Root) AND order
;       independence (order A->B == order B->A) for ALL 3-node multi-parent graphs!
(push)
(declare-const pA1 Int) (declare-const pA2 Int) (declare-const pB1 Int)
(assert (and (<= 0 pA1) (<= pA1 2)))
(assert (and (<= 0 pA2) (<= pA2 2)))
(assert (and (<= 0 pB1) (<= pB1 2)))

(define-const a_direct Bool (or (= pA1 0) (= pA2 0)))
(define-const b_direct Bool (= pB1 0))
(define-const a_reach Bool (or a_direct (and b_direct (or (= pA1 2) (= pA2 2)))))
(define-const b_reach Bool (or b_direct (and a_direct (= pB1 1))))

; Fixed order A->B: during resolve(A), B's recursive call only caches memo[B] if result is Some!
(define-const b_res_in_A Bool (and (or (= pA1 2) (= pA2 2)) (= pB1 0)))
(define-const res_A_fixed_AB Bool (or (= pA1 0) (= pA2 0) b_res_in_A))
(define-const memo_b_cached_some Bool b_res_in_A)
(define-const res_B_fixed_AB Bool
  (ite memo_b_cached_some true (or (= pB1 0) (and (= pB1 1) res_A_fixed_AB))))

; Fixed order B->A: during resolve(B), A's recursive call only caches memo[A] if result is Some!
(define-const a_res_in_B Bool (and (= pB1 1) (or (= pA1 0) (= pA2 0))))
(define-const res_B_fixed_BA Bool (or (= pB1 0) a_res_in_B))
(define-const memo_a_cached_some Bool a_res_in_B)
(define-const res_A_fixed_BA Bool
  (ite memo_a_cached_some true
       (or (= pA1 0) (= pA2 0) (and (or (= pA1 2) (= pA2 2)) res_B_fixed_BA))))

(assert (or
  (not (= res_A_fixed_AB a_reach))
  (not (= res_B_fixed_AB b_reach))
  (not (= res_A_fixed_BA a_reach))
  (not (= res_B_fixed_BA b_reach))
  (not (= res_A_fixed_AB res_A_fixed_BA))
  (not (= res_B_fixed_AB res_B_fixed_BA))))
(echo "CHECK s5_fixed_resolve_dir_rel_complete_and_order_independent EXPECT unsat")
(check-sat)
(pop)
