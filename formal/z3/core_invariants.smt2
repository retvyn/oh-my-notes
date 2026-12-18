; ============================================================================
; Oh My Notes — Unbounded Z3 SMT-LIB2 Proofs of Core Editor Invariants
; ============================================================================
; Covers crates/core/src/editor/core.rs and src/editor/view.rs:
;   P1. dirty_text_log ring-buffer contiguity & overflow soundness (MAX=64)
;   P2. Fine-grained revision-token invalidation soundness (6 counters)
;   P3. HistoryEntry::BlockText + IME Composition + delete_comment commutation
;
; Every section includes:
;   - Reachability sanity checks (EXPECT sat) to rule out vacuous axioms
;   - Unbounded inductive & safety proofs (EXPECT unsat for negated property)
;   - Negative controls (EXPECT sat) proving the formal spec catches the exact
;     bugs discovered in the Phase A Layer 4 audit
;
; Verified with: z3 -smt2 formal/z3/core_invariants.smt2
; ============================================================================

(set-logic AUFLIA)

(define-fun max2 ((a Int) (b Int)) Int (ite (>= a b) a b))

; ============================================================================
; P1: dirty_text_log Ring-Buffer Contiguity & Overflow Soundness
; ============================================================================
; Mirrors Core::finish_text_edit, Core::bump_structural,
; Core::adopt_generations_after, and Core::dirty_text_log_since.

(define-const MAX_DIRTY_LOG Int 64)
(define-const DROP_N Int 32)

; Contiguity & history-fidelity invariant over unbounded dg, base, len
(define-fun p1-inv
  ((dg Int) (base Int) (len Int)
   (log_gen (Array Int Int)) (log_blk (Array Int Int))
   (ev_struct (Array Int Bool)) (ev_blk (Array Int Int))) Bool
  (and
    (>= dg 0)
    (>= base 0)
    (<= base dg)
    (>= len 0)
    (<= len MAX_DIRTY_LOG)
    (= len (- dg base))
    (forall ((k Int))
      (=> (and (<= 0 k) (< k len))
          (and
            (= (select log_gen k) (+ base 1 k))
            (not (select ev_struct (+ base 1 k)))
            (= (select log_blk k) (select ev_blk (+ base 1 k))))))))

; dirty_text_log_since(g_query) returns Some iff g_query == dg OR base <= g_query <= dg
(define-fun dirty-since-some ((dg Int) (base Int) (g_query Int)) Bool
  (or (= g_query dg) (and (<= base g_query) (<= g_query dg))))

; ----------------------------------------------------------------------------
; P1.0: Anti-vacuity reachability check (full ring at arbitrary base > 1000)
; ----------------------------------------------------------------------------
(push)
(declare-const dg Int)
(declare-const base Int)
(declare-const len Int)
(declare-const log_gen (Array Int Int))
(declare-const log_blk (Array Int Int))
(declare-const ev_struct (Array Int Bool))
(declare-const ev_blk (Array Int Int))

(assert (p1-inv dg base len log_gen log_blk ev_struct ev_blk))
(assert (= len MAX_DIRTY_LOG))
(assert (> base 1000))
(echo "CHECK p1_reachability_full_ring EXPECT sat")
(check-sat)
(pop)

; ----------------------------------------------------------------------------
; P1.1: Base case — Core::new (dg=0, base=0, len=0) satisfies p1-inv
; ----------------------------------------------------------------------------
(push)
(declare-const log_gen (Array Int Int))
(declare-const log_blk (Array Int Int))
(declare-const ev_struct (Array Int Bool))
(declare-const ev_blk (Array Int Int))

(assert (not (p1-inv 0 0 0 log_gen log_blk ev_struct ev_blk)))
(echo "CHECK p1_init_invariant EXPECT unsat")
(check-sat)
(pop)

; ----------------------------------------------------------------------------
; P1.2: Inductive step — finish_text_edit without drain (len < 64)
; ----------------------------------------------------------------------------
(push)
(declare-const dg Int)
(declare-const base Int)
(declare-const len Int)
(declare-const log_gen (Array Int Int))
(declare-const log_blk (Array Int Int))
(declare-const ev_struct (Array Int Bool))
(declare-const ev_blk (Array Int Int))
(declare-const b_edit Int)

(assert (p1-inv dg base len log_gen log_blk ev_struct ev_blk))
(assert (< len MAX_DIRTY_LOG))

(define-const dg1 Int (+ dg 1))
(define-const base1 Int base)
(define-const len1 Int (+ len 1))
(define-const log_gen1 (Array Int Int) (store log_gen len dg1))
(define-const log_blk1 (Array Int Int) (store log_blk len b_edit))
(define-const ev_struct1 (Array Int Bool) (store ev_struct dg1 false))
(define-const ev_blk1 (Array Int Int) (store ev_blk dg1 b_edit))

(push)
(echo "CHECK p1_step_no_drain_reachable EXPECT sat")
(check-sat)
(pop)

(assert (not (p1-inv dg1 base1 len1 log_gen1 log_blk1 ev_struct1 ev_blk1)))
(echo "CHECK p1_step_no_drain_preserves_inv EXPECT unsat")
(check-sat)
(pop)

; ----------------------------------------------------------------------------
; P1.3: Inductive step — finish_text_edit WITH ring drain (len == 64 -> 33)
; ----------------------------------------------------------------------------
; Exact closed-form model of core.rs:819-824:
;   drain(..32), base' = remaining[0].0 - 1, push((dg + 1, b_edit))
(push)
(declare-const dg Int)
(declare-const base Int)
(declare-const len Int)
(declare-const log_gen (Array Int Int))
(declare-const log_blk (Array Int Int))
(declare-const ev_struct (Array Int Bool))
(declare-const ev_blk (Array Int Int))
(declare-const b_edit Int)

(assert (p1-inv dg base len log_gen log_blk ev_struct ev_blk))
(assert (= len MAX_DIRTY_LOG))

(define-const dg1 Int (+ dg 1))
(define-const base1 Int (- (select log_gen DROP_N) 1))
(define-const len1 Int (+ (- MAX_DIRTY_LOG DROP_N) 1)) ; 33
(define-const ev_struct1 (Array Int Bool) (store ev_struct dg1 false))
(define-const ev_blk1 (Array Int Int) (store ev_blk dg1 b_edit))

; Closed-form post-drain entry accessors (no array-shift quantifier!)
(define-fun drain-gen1 ((k Int)) Int
  (ite (< k (- MAX_DIRTY_LOG DROP_N))
       (select log_gen (+ k DROP_N))
       dg1))
(define-fun drain-blk1 ((k Int)) Int
  (ite (< k (- MAX_DIRTY_LOG DROP_N))
       (select log_blk (+ k DROP_N))
       b_edit))

; Reachability of drain precondition + post-state
(push)
(assert (> base 0))
(echo "CHECK p1_step_drain_reachable EXPECT sat")
(check-sat)
(pop)

; Safety 1: p1-inv holds for ALL unbounded base >= 0 and ALL k in [0, len1)
(push)
(declare-const k_chk Int)
(assert (or
  (< dg1 0) (< base1 0) (> base1 dg1)
  (< len1 0) (> len1 MAX_DIRTY_LOG)
  (not (= len1 (- dg1 base1)))
  (and (<= 0 k_chk) (< k_chk len1)
       (or
         (not (= (drain-gen1 k_chk) (+ base1 1 k_chk)))
         (select ev_struct1 (+ base1 1 k_chk))
         (not (= (drain-blk1 k_chk) (select ev_blk1 (+ base1 1 k_chk))))))))
(echo "CHECK p1_step_drain_preserves_inv EXPECT unsat")
(check-sat)
(pop)

; Safety 2: any query g_query whose dropped entry lay in (g_query, base1]
; MUST receive None (overflow fallback), never an incomplete Some slice.
(push)
(declare-const g_query Int)
(assert (<= base g_query))
(assert (< g_query base1))
(assert (dirty-since-some dg1 base1 g_query))
(echo "CHECK p1_drain_drops_stale_queries_to_none EXPECT unsat")
(check-sat)
(pop)
(pop)

; ----------------------------------------------------------------------------
; P1.4: Inductive step — adopt_generations_after (and bump_structural)
; ----------------------------------------------------------------------------
(push)
(declare-const dg Int)
(declare-const base Int)
(declare-const len Int)
(declare-const prev_dg Int)
(declare-const log_gen (Array Int Int))
(declare-const log_blk (Array Int Int))
(declare-const ev_struct (Array Int Bool))
(declare-const ev_blk (Array Int Int))

(assert (p1-inv dg base len log_gen log_blk ev_struct ev_blk))
(assert (>= prev_dg 0))

(define-const max_dg Int (max2 prev_dg dg))
(define-const dg1 Int (+ max_dg 1))
(define-const base1 Int dg1)
(define-const len1 Int 0)

(push)
(assert (> prev_dg dg))
(echo "CHECK p1_adopt_generations_reachable EXPECT sat")
(check-sat)
(pop)

; Safety: p1-inv preserved, strictly monotonic, and invalidates all g <= max(prev_dg, dg)
(push)
(declare-const g_old Int)
(assert (not (and
  (p1-inv dg1 base1 len1 log_gen log_blk ev_struct ev_blk)
  (> dg1 dg)
  (> dg1 prev_dg)
  (=> (<= g_old max_dg) (not (dirty-since-some dg1 base1 g_old))))))
(echo "CHECK p1_adopt_generations_sound EXPECT unsat")
(check-sat)
(pop)
(pop)

; ----------------------------------------------------------------------------
; P1.5: Negative control — raw view.rs:718 display_gen overwrite breaks p1-inv
; ----------------------------------------------------------------------------
(push)
(declare-const dg Int)
(declare-const prev_dg Int)
(declare-const log_gen (Array Int Int))
(declare-const log_blk (Array Int Int))
(declare-const ev_struct (Array Int Bool))
(declare-const ev_blk (Array Int Int))

(assert (>= dg 0))
(assert (> prev_dg (+ dg 1)))
; Buggy sequence: bump_all() sets base1 = dg + 1, len1 = 0,
; then view.rs overwrites dg1 = max(prev_dg, dg + 1) + 1 without updating base1!
(define-const base1 Int (+ dg 1))
(define-const dg1 Int (+ prev_dg 1))
(define-const len1 Int 0)
; Consumer holding prev_dg queries dirty_text_log_since(prev_dg):
; erroneously receives Some(&[]) despite full document replacement!
(assert (dirty-since-some dg1 base1 prev_dg))
(assert (not (p1-inv dg1 base1 len1 log_gen log_blk ev_struct ev_blk)))
(echo "CHECK p1_negative_control_raw_overwrite_caught EXPECT sat")
(check-sat)
(pop)

; ----------------------------------------------------------------------------
; P1.6: Slice completeness & partition_point exactness theorem
; ----------------------------------------------------------------------------
; Whenever p1-inv holds and dirty_text_log_since(g_query) returns Some:
;   1. idx = g_query - base is the exact partition_point(|g| g <= g_query)
;   2. Every generation g_mod in (g_query, dg] is non-structural
;   3. Every event (g_mod, ev_blk[g_mod]) for g_mod in (g_query, dg] is in log[idx..len)
(push)
(declare-const dg Int)
(declare-const base Int)
(declare-const len Int)
(declare-const log_gen (Array Int Int))
(declare-const log_blk (Array Int Int))
(declare-const ev_struct (Array Int Bool))
(declare-const ev_blk (Array Int Int))
(declare-const g_query Int)
(declare-const g_mod Int)

(assert (p1-inv dg base len log_gen log_blk ev_struct ev_blk))
(assert (dirty-since-some dg base g_query))
(define-const idx Int (- g_query base))

(assert (or
  (< idx 0)
  (> idx len)
  (exists ((k Int)) (and (<= 0 k) (< k idx) (> (select log_gen k) g_query)))
  (exists ((k Int)) (and (<= idx k) (< k len) (<= (select log_gen k) g_query)))
  (and (< g_query g_mod) (<= g_mod dg)
       (or (select ev_struct g_mod)
           (let ((k (- g_mod base 1)))
             (not (and (<= idx k) (< k len)
                       (= (select log_gen k) g_mod)
                       (= (select log_blk k) (select ev_blk g_mod)))))))))
(echo "CHECK p1_slice_completeness_and_no_struct_edit EXPECT unsat")
(check-sat)
(pop)

; ============================================================================
; P2: Fine-Grained Revision-Token Invalidation Soundness (6 Counters)
; ============================================================================
; Models Core's 6 counters: generation, display_gen, struct_gen, eq_gen,
; toc_gen, comment_gen, plus dirty_text_base and document projections.

(define-fun p2-inv
  ((gen Int) (dgen Int) (sgen Int) (eqg Int) (tocg Int) (cmtg Int) (base Int)) Bool
  (and
    (>= sgen 0)
    (>= eqg 0)
    (>= tocg 0)
    (>= cmtg 0)
    (<= sgen gen)
    (<= gen dgen)
    (<= 0 base)
    (<= base dgen)))

(push)
(declare-const gen Int)   (declare-const dgen Int) (declare-const sgen Int)
(declare-const eqg Int)   (declare-const tocg Int) (declare-const cmtg Int)
(declare-const base Int)
(declare-const p_disp Int) (declare-const p_comm Int) (declare-const p_tree Int)
(declare-const p_eq Int)   (declare-const p_toc Int)  (declare-const p_cmt Int)

(declare-const gen1 Int)   (declare-const dgen1 Int) (declare-const sgen1 Int)
(declare-const eqg1 Int)   (declare-const tocg1 Int) (declare-const cmtg1 Int)
(declare-const base1 Int)
(declare-const p_disp1 Int) (declare-const p_comm1 Int) (declare-const p_tree1 Int)
(declare-const p_eq1 Int)   (declare-const p_toc1 Int)  (declare-const p_cmt1 Int)

; Edit selector: 0=Preview/Cancel, 1=BlockText, 2=CommentsChanged, 3=Structural, 4=AdoptAfter
(declare-const op Int)
(declare-const flag_heading Bool)
(declare-const flag_title Bool)
(declare-const flag_eq Bool)
(declare-const flag_cmt Bool)

; Previous core counters for op=4 (adopt_generations_after)
(declare-const o_gen Int) (declare-const o_dgen Int) (declare-const o_sgen Int)
(declare-const o_eqg Int) (declare-const o_tocg Int) (declare-const o_cmtg Int)
(declare-const o_base Int)

(assert (p2-inv gen dgen sgen eqg tocg cmtg base))
(assert (p2-inv o_gen o_dgen o_sgen o_eqg o_tocg o_cmtg o_base))
(assert (and (<= 0 op) (<= op 4)))

(assert (=> (= op 0)
  (and
    (= gen1 gen) (= dgen1 (+ dgen 1)) (= sgen1 sgen)
    (= eqg1 eqg) (= tocg1 tocg) (= cmtg1 cmtg)
    (<= base base1) (<= base1 dgen1)
    (= p_comm1 p_comm) (= p_tree1 p_tree) (= p_eq1 p_eq)
    (= p_toc1 p_toc) (= p_cmt1 p_cmt))))

(assert (=> (= op 1)
  (and
    (= gen1 (+ gen 1)) (= dgen1 (+ dgen 1)) (= sgen1 sgen)
    (= eqg1 (ite flag_eq (+ eqg 1) eqg))
    (= tocg1 (ite (or flag_heading flag_title) (+ tocg 1) tocg))
    (= cmtg1 (ite flag_cmt (+ cmtg 1) cmtg))
    (<= base base1) (<= base1 dgen1)
    (= p_tree1 p_tree)
    (=> (not flag_eq) (= p_eq1 p_eq))
    (=> (not (or flag_heading flag_title)) (= p_toc1 p_toc))
    (=> (not flag_cmt) (= p_cmt1 p_cmt)))))

(assert (=> (= op 2)
  (and
    (= gen1 (+ gen 1)) (= dgen1 (+ dgen 1)) (= sgen1 sgen)
    (= eqg1 eqg) (= tocg1 tocg) (= cmtg1 (+ cmtg 1))
    (= base1 dgen1)
    (= p_tree1 p_tree) (= p_eq1 p_eq) (= p_toc1 p_toc))))

(assert (=> (= op 3)
  (and
    (= gen1 (+ gen 1)) (= dgen1 (+ dgen 1)) (= sgen1 (+ sgen 1))
    (= eqg1 (+ eqg 1)) (= tocg1 (+ tocg 1)) (= cmtg1 (+ cmtg 1))
    (= base1 dgen1))))

(assert (=> (= op 4)
  (and
    (= gen1 (+ (max2 o_gen gen) 1))
    (= dgen1 (+ (max2 o_dgen dgen) 1))
    (= sgen1 (+ (max2 o_sgen sgen) 1))
    (= eqg1 (+ (max2 o_eqg eqg) 1))
    (= tocg1 (+ (max2 o_tocg tocg) 1))
    (= cmtg1 (+ (max2 o_cmtg cmtg) 1))
    (= base1 dgen1))))

; Anti-vacuity: verify all 5 transition kinds (op = 0..4) are reachable
(push)
(assert (= op 0)) (assert (not (= p_disp1 p_disp)))
(echo "CHECK p2_op0_preview_reachable EXPECT sat")
(check-sat)
(pop)

(push)
(assert (= op 1)) (assert flag_eq) (assert (not (= p_eq1 p_eq)))
(echo "CHECK p2_op1_block_text_reachable EXPECT sat")
(check-sat)
(pop)

(push)
(assert (= op 2)) (assert (not (= p_cmt1 p_cmt)))
(echo "CHECK p2_op2_comments_reachable EXPECT sat")
(check-sat)
(pop)

(push)
(assert (= op 3)) (assert (not (= p_tree1 p_tree)))
(echo "CHECK p2_op3_structural_reachable EXPECT sat")
(check-sat)
(pop)

(push)
(assert (= op 4)) (assert (> o_dgen dgen))
(echo "CHECK p2_op4_adopt_after_reachable EXPECT sat")
(check-sat)
(pop)

; P2.1: Every unchanged revision token implies its projection is unchanged
(push)
(assert (or
  (and (= dgen1 dgen) (not (= p_disp1 p_disp)))
  (and (= gen1 gen)   (not (= p_comm1 p_comm)))
  (and (= sgen1 sgen) (not (= p_tree1 p_tree)))
  (and (= eqg1 eqg)   (not (= p_eq1 p_eq)))
  (and (= tocg1 tocg) (not (= p_toc1 p_toc)))
  (and (= cmtg1 cmtg) (not (= p_cmt1 p_cmt)))))
(echo "CHECK p2_revision_invalidation_soundness EXPECT unsat")
(check-sat)
(pop)

; P2.2: Ordering invariant (sgen <= gen <= dgen, 0 <= base <= dgen), monotonicity & adopt_after
(push)
(assert (or
  (not (p2-inv gen1 dgen1 sgen1 eqg1 tocg1 cmtg1 base1))
  (< gen1 gen) (< dgen1 dgen) (< sgen1 sgen)
  (< eqg1 eqg) (< tocg1 tocg) (< cmtg1 cmtg)
  (and (= op 4)
       (or (<= gen1 o_gen) (<= dgen1 o_dgen) (<= sgen1 o_sgen)
           (<= eqg1 o_eqg) (<= tocg1 o_tocg) (<= cmtg1 o_cmtg)
           (not (= base1 dgen1))))))
(echo "CHECK p2_monotonicity_and_adopt_sound EXPECT unsat")
(check-sat)
(pop)
(pop)

; ============================================================================
; P3: HistoryEntry::BlockText + IME Composition + delete_comment Commutation
; ============================================================================
; Models Core's document map, active Composition, single-block vs full undo/redo
; entries, and comment thread/anchor invariants.

(define-fun committed-text
  ((doc (Array Int Int)) (comp_on Bool) (comp_blk Int) (comp_prev Int) (b Int)) Int
  (ite (and comp_on (= b comp_blk)) comp_prev (select doc b)))

(define-fun committed-anchor
  ((anc (Array Int Bool)) (comp_on Bool) (comp_blk Int) (comp_prev_anc Bool) (b Int)) Bool
  (ite (and comp_on (= b comp_blk)) comp_prev_anc (select anc b)))

; Core structural + comment + history invariant
; undo_kind / redo_kind: 0 = Empty, 1 = Full, 2 = BlockText
(define-fun p3-inv
  ((exists_blk (Array Int Bool))
   (anc (Array Int Bool))
   (thread_live Bool)
   (comp_on Bool) (comp_blk Int) (comp_prev_anc Bool)
   (u_kind Int) (u_blk Int) (u_anc Bool) (u_full_anc (Array Int Bool))
   (r_kind Int) (r_blk Int) (r_anc Bool) (r_full_anc (Array Int Bool))) Bool
  (and
    (<= 0 u_kind) (<= u_kind 2)
    (<= 0 r_kind) (<= r_kind 2)
    (=> comp_on (select exists_blk comp_blk))
    (=> (= u_kind 2) (select exists_blk u_blk))
    (=> (= r_kind 2) (select exists_blk r_blk))
    (=> (not thread_live)
        (and
          (forall ((b Int)) (not (select anc b)))
          (=> comp_on (not comp_prev_anc))
          (=> (= u_kind 2) (not u_anc))
          (=> (= u_kind 1) (forall ((b Int)) (not (select u_full_anc b))))
          (=> (= r_kind 2) (not r_anc))
          (=> (= r_kind 1) (forall ((b Int)) (not (select r_full_anc b))))))))

; ----------------------------------------------------------------------------
; P3.0: Anti-vacuity reachability check (active composition + BlockText undo)
; ----------------------------------------------------------------------------
(push)
(declare-const exists_blk (Array Int Bool))
(declare-const anc (Array Int Bool))
(declare-const thread_live Bool)
(declare-const comp_on Bool) (declare-const comp_blk Int) (declare-const comp_prev_anc Bool)
(declare-const u_kind Int) (declare-const u_blk Int) (declare-const u_anc Bool) (declare-const u_full_anc (Array Int Bool))
(declare-const r_kind Int) (declare-const r_blk Int) (declare-const r_anc Bool) (declare-const r_full_anc (Array Int Bool))

(assert (p3-inv exists_blk anc thread_live comp_on comp_blk comp_prev_anc u_kind u_blk u_anc u_full_anc r_kind r_blk r_anc r_full_anc))
(assert comp_on) (assert (= u_kind 2)) (assert thread_live) (assert comp_prev_anc)
(echo "CHECK p3_state_reachable EXPECT sat")
(check-sat)
(pop)

; ----------------------------------------------------------------------------
; P3.1: preview_composition preserves committed_doc & generation;
;       cancel_composition restores doc == committed_doc exactly
; ----------------------------------------------------------------------------
(push)
(declare-const doc0 (Array Int Int))
(declare-const exists_blk (Array Int Bool))
(declare-const gen0 Int)
(declare-const b_comp Int)
(declare-const pre1 Int)
(declare-const pre2 Int)
(declare-const b_any Int)

(assert (select exists_blk b_comp))
(define-const comp_on1 Bool true)
(define-const comp_blk1 Int b_comp)
(define-const comp_prev1 Int (select doc0 b_comp))
(define-const doc1 (Array Int Int) (store doc0 b_comp pre1))
(define-const gen1 Int gen0)

(define-const comp_on2 Bool true)
(define-const comp_blk2 Int comp_blk1)
(define-const comp_prev2 Int comp_prev1)
(define-const doc2 (Array Int Int) (store doc1 b_comp pre2))
(define-const gen2 Int gen1)

(define-const comp_on3 Bool false)
(define-const doc3 (Array Int Int) (store doc2 comp_blk2 comp_prev2))
(define-const gen3 Int gen2)

(assert (or
  (not (= (committed-text doc1 comp_on1 comp_blk1 comp_prev1 b_any) (select doc0 b_any)))
  (not (= (committed-text doc2 comp_on2 comp_blk2 comp_prev2 b_any) (select doc0 b_any)))
  (not (= (select doc3 b_any) (select doc0 b_any)))
  (not (= gen1 gen0))
  (not (= gen2 gen0))
  (not (= gen3 gen0))))
(echo "CHECK p3_preview_cancel_committed_invariance EXPECT unsat")
(check-sat)
(pop)

; ----------------------------------------------------------------------------
; P3.2: preview -> finish_composition -> undo -> redo commutation
; ----------------------------------------------------------------------------
(push)
(declare-const doc0 (Array Int Int))
(declare-const exists_blk (Array Int Bool))
(declare-const b_comp Int)
(declare-const pre Int)
(declare-const b_any Int)

(assert (select exists_blk b_comp))
(define-const comp_prev Int (select doc0 b_comp))
(define-const doc_pre (Array Int Int) (store doc0 b_comp pre))
(define-const u_bt_id Int b_comp)
(define-const u_bt_text Int comp_prev)
(define-const doc_fin (Array Int Int) (store doc_pre b_comp (select doc_pre b_comp)))
(define-const r_bt_id Int u_bt_id)
(define-const r_bt_text Int (select doc_fin u_bt_id))
(define-const doc_undo (Array Int Int) (store doc_fin u_bt_id u_bt_text))
(define-const doc_redo (Array Int Int) (store doc_undo r_bt_id r_bt_text))

(assert (or
  (not (= (select doc_undo b_any) (select doc0 b_any)))
  (not (= (select doc_redo b_any) (select doc_fin b_any)))))
(echo "CHECK p3_finish_undo_redo_commutation EXPECT unsat")
(check-sat)
(pop)

; ----------------------------------------------------------------------------
; P3.3: delete_comment during active composition (FIXED contract vs BUG)
; ----------------------------------------------------------------------------
(push)
(declare-const exists_blk (Array Int Bool))
(declare-const anc0 (Array Int Bool))
(declare-const comp_on0 Bool) (declare-const comp_blk0 Int) (declare-const comp_prev_anc0 Bool)
(declare-const u_kind0 Int) (declare-const u_blk0 Int) (declare-const u_anc0 Bool) (declare-const u_full_anc0 (Array Int Bool))
(declare-const r_kind0 Int) (declare-const r_blk0 Int) (declare-const r_anc0 Bool) (declare-const r_full_anc0 (Array Int Bool))

(assert (p3-inv exists_blk anc0 true comp_on0 comp_blk0 comp_prev_anc0 u_kind0 u_blk0 u_anc0 u_full_anc0 r_kind0 r_blk0 r_anc0 r_full_anc0))
(assert comp_on0)

; Fixed delete_comment: clears thread_live, anc, undo, redo, AND comp_prev_anc
(declare-const anc1 (Array Int Bool))
(declare-const u_full_anc1 (Array Int Bool))
(declare-const r_full_anc1 (Array Int Bool))
(assert (forall ((b Int)) (not (select anc1 b))))
(assert (forall ((b Int)) (not (select u_full_anc1 b))))
(assert (forall ((b Int)) (not (select r_full_anc1 b))))
(define-const comp_prev_anc1 Bool false)

; Followed by cancel_composition: restores comp_prev_anc1 into anc[comp_blk0]
(define-const anc2 (Array Int Bool) (store anc1 comp_blk0 comp_prev_anc1))

(push)
(assert (or
  (not (p3-inv exists_blk anc1 false comp_on0 comp_blk0 comp_prev_anc1 u_kind0 u_blk0 false u_full_anc1 r_kind0 r_blk0 false r_full_anc1))
  (not (p3-inv exists_blk anc2 false false comp_blk0 false u_kind0 u_blk0 false u_full_anc1 r_kind0 r_blk0 false r_full_anc1))
  (exists ((b Int)) (committed-anchor anc1 comp_on0 comp_blk0 comp_prev_anc1 b))))
(echo "CHECK p3_delete_comment_fixed_no_resurrection EXPECT unsat")
(check-sat)
(pop)

; Negative control: unfixed delete_comment leaves comp_prev_anc0 untouched ->
; cancel_composition resurrects dangling anchor!
(push)
(define-const anc_bug (Array Int Bool) (store anc1 comp_blk0 comp_prev_anc0))
(assert comp_prev_anc0)
(assert (not (p3-inv exists_blk anc_bug false false comp_blk0 false u_kind0 u_blk0 false u_full_anc1 r_kind0 r_blk0 false r_full_anc1)))
(echo "CHECK p3_negative_control_unfixed_delete_comment_caught EXPECT sat")
(check-sat)
(pop)
(pop)

; ----------------------------------------------------------------------------
; P3.4: Core::restore(new_doc) clearing undo/redo (FIXED contract vs BUG)
; ----------------------------------------------------------------------------
(push)
(declare-const exists_old (Array Int Bool))
(declare-const exists_new (Array Int Bool))
(declare-const anc_new (Array Int Bool))
(declare-const thread_live_new Bool)
(declare-const u_kind0 Int) (declare-const u_blk0 Int) (declare-const u_anc0 Bool) (declare-const u_full_anc0 (Array Int Bool))
(declare-const r_kind0 Int) (declare-const r_blk0 Int) (declare-const r_anc0 Bool) (declare-const r_full_anc0 (Array Int Bool))

(assert (=> (not thread_live_new) (forall ((b Int)) (not (select anc_new b)))))

; Fixed restore(): clears composition, undo (0), redo (0)
(push)
(assert (not (p3-inv exists_new anc_new thread_live_new false 0 false 0 0 false u_full_anc0 0 0 false r_full_anc0)))
(echo "CHECK p3_restore_clearing_history_preserves_inv EXPECT unsat")
(check-sat)
(pop)

; Negative control: unfixed restore() retains BlockText entry for block absent in new_doc
(push)
(assert (= u_kind0 2))
(assert (select exists_old u_blk0))
(assert (not (select exists_new u_blk0)))
(assert (not (p3-inv exists_new anc_new thread_live_new false 0 false u_kind0 u_blk0 u_anc0 u_full_anc0 r_kind0 r_blk0 r_anc0 r_full_anc0)))
(echo "CHECK p3_negative_control_unfixed_restore_caught EXPECT sat")
(check-sat)
(pop)
(pop)
