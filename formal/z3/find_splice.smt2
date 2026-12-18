; ============================================================================
; Oh My Notes — Unbounded Z3 SMT-LIB2 Proof of Incremental Single-Block Find Splice
; ============================================================================
; Mirrors src/editor/find.rs::Find::refresh_core single-block dirty splice.
; Formulated in decidable QF_UFLIA (quantifier-free uninterpreted functions +
; linear integer arithmetic) with explicit induction lemmas so every unbounded
; proof terminates deterministically in milliseconds.
;
; Proves soundness for ANY cap M >= 1 (runtime MAX_HITS = 10_000), ANY number
; of visible blocks N >= 1, and ANY non-negative per-block match counts:
;   FL. Induction lemmas for prefix-sum shift & disjoint block intervals (unsat)
;   F0. Anti-vacuity reachability: grow, shrink-to-zero, cap-overflow (sat)
;   F1. partition_point(|&o| o < b_edit) exactness when old_r is None (unsat)
;   F2. Uncapped splice (raw_len <= M): cap agreement, no underflow, by_block
;       range bijection, element-by-element equivalence to full scan, and
;       strict lexicographic ordering (unsat)
;   F3. Capped overflow splice (raw_len > M): raw_len > M <=> tot_new > M,
;       exact equality to full scan on [0, M), and exact rebuilt by_block
;       partition on [0, M) (unsat)
;   F4. Negative control: off-by-one `v.start > splice_end` shift caught (sat)
;
; Verified with: z3 -smt2 formal/z3/find_splice.smt2
; ============================================================================

(set-logic QF_UFLIA)

(define-fun min2 ((a Int) (b Int)) Int (ite (<= a b) a b))

; ============================================================================
; FL: Induction Lemmas (Prefix-Sum Shift & Block-Interval Disjointness)
; ============================================================================

; FL.1: Base case & inductive step of prefix-sum shift across single-block edit
;   For o <= b_edit: pref_new(o) == pref_old(o)
;   For o >  b_edit: pref_new(o) == pref_old(o) + (cnt_new(b_edit) - cnt_old(b_edit))
(push)
(declare-const b_edit Int)
(declare-const o Int)
(declare-fun cnt_old (Int) Int)
(declare-fun cnt_new (Int) Int)
(declare-fun pref_old (Int) Int)
(declare-fun pref_new (Int) Int)

(assert (>= b_edit 0))
(assert (>= o 0))
(assert (= (pref_old 0) 0))
(assert (= (pref_new 0) 0))
(assert (= (pref_old (+ o 1)) (+ (pref_old o) (cnt_old o))))
(assert (= (pref_new (+ o 1)) (+ (pref_new o) (cnt_new o))))
(assert (=> (not (= o b_edit)) (= (cnt_new o) (cnt_old o))))
(define-const true_delta Int (- (cnt_new b_edit) (cnt_old b_edit)))

(define-fun shift-holds ((k Int)) Bool
  (ite (<= k b_edit)
       (= (pref_new k) (pref_old k))
       (= (pref_new k) (+ (pref_old k) true_delta))))

(assert (or
  ; Base case o = 0 fails
  (not (shift-holds 0))
  ; Inductive step o -> o + 1 fails
  (and (shift-holds o) (not (shift-holds (+ o 1))))))
(echo "CHECK fl1_prefix_sum_shift_induction EXPECT unsat")
(check-sat)
(pop)

; FL.2: Monotone prefix sums imply distinct block intervals [pref(o), pref(o+1)) are disjoint
(push)
(declare-const o1 Int)
(declare-const o2 Int)
(declare-const i Int)
(declare-fun pref (Int) Int)
(assert (not (= o1 o2)))
; Monotonicity: o1 < o2 => pref(o1 + 1) <= pref(o2)
(assert (=> (< o1 o2) (<= (pref (+ o1 1)) (pref o2))))
(assert (=> (< o2 o1) (<= (pref (+ o2 1)) (pref o1))))
; Suppose i lies in both [pref(o1), pref(o1 + 1)) and [pref(o2), pref(o2 + 1))
(assert (<= (pref o1) i)) (assert (< i (pref (+ o1 1))))
(assert (<= (pref o2) i)) (assert (< i (pref (+ o2 1))))
(echo "CHECK fl2_block_intervals_disjoint EXPECT unsat")
(check-sat)
(pop)

; ============================================================================
; Shared Model for F0..F4 (Single-Block Incremental Find Splice)
; ============================================================================

(declare-const M Int)       ; Symbolic MAX_HITS >= 1
(declare-const N Int)       ; Symbolic visible text block count >= 1
(declare-const b_edit Int)  ; Edited block ordinal in [0, N)

(assert (>= M 1))
(assert (>= N 1))
(assert (and (<= 0 b_edit) (< b_edit N)))

(declare-fun cnt_old (Int) Int)
(declare-fun cnt_new (Int) Int)
(declare-fun pref_old (Int) Int)
(declare-fun pref_new (Int) Int)
(declare-fun off_old (Int Int) Int)
(declare-fun off_new (Int Int) Int)
(declare-fun owner_old (Int) Int)
(declare-fun owner_new (Int) Int)

; Helper asserting all ground prefix/count/monotonicity properties for a block o in [0, N)
(define-fun valid-blk ((o Int)) Bool
  (and
    (<= 0 o) (< o N)
    (>= (cnt_old o) 0)
    (>= (cnt_new o) 0)
    (= (pref_old (+ o 1)) (+ (pref_old o) (cnt_old o)))
    (= (pref_new (+ o 1)) (+ (pref_new o) (cnt_new o)))
    (<= 0 (pref_old o)) (<= (pref_old (+ o 1)) (pref_old N))
    (<= 0 (pref_new o)) (<= (pref_new (+ o 1)) (pref_new N))
    (=> (not (= o b_edit)) (= (cnt_new o) (cnt_old o)))
    ; Prefix-shift theorem proved in FL.1
    (ite (<= o b_edit)
         (= (pref_new o) (pref_old o))
         (= (pref_new o) (+ (pref_old o) (- (cnt_new b_edit) (cnt_old b_edit)))))
    (ite (< o b_edit)
         (= (pref_new (+ o 1)) (pref_old (+ o 1)))
         (= (pref_new (+ o 1)) (+ (pref_old (+ o 1)) (- (cnt_new b_edit) (cnt_old b_edit)))))))

; Monotonicity relation between two block ordinals a, b in [0, N)
(define-fun mono-pair ((a Int) (b Int)) Bool
  (and
    (=> (< a b) (and (<= (pref_old (+ a 1)) (pref_old b))
                     (<= (pref_new (+ a 1)) (pref_new b))))
    (=> (< b a) (and (<= (pref_old (+ b 1)) (pref_old a))
                     (<= (pref_new (+ b 1)) (pref_new a))))))

; Base bounds
(assert (= (pref_old 0) 0))
(assert (= (pref_new 0) 0))
(assert (valid-blk b_edit))
(assert (= (pref_new N) (+ (pref_old N) (- (cnt_new b_edit) (cnt_old b_edit)))))

(define-const tot_old Int (pref_old N))
(define-const tot_new Int (pref_new N))

; Precondition of incremental path: prior Find state was uncapped (tot_old <= M)
(assert (<= tot_old M))

; Prior by_block (derived from Find_Inv on old state)
(define-fun bb-pres-old ((o Int)) Bool (> (cnt_old o) 0))
(define-fun bb-start-old ((o Int)) Int (pref_old o))
(define-fun bb-end-old ((o Int)) Int (pref_old (+ o 1)))

; Prior matches array (derived from Find_Inv)
(define-fun m-ord-old ((i Int)) Int (owner_old i))
(define-fun m-off-old ((i Int)) Int (off_old (owner_old i) (- i (pref_old (owner_old i)))))

; Full-scan oracle after edit
(define-const full_capped Bool (> tot_new M))
(define-const full_len Int (min2 tot_new M))
(define-fun full-ord ((i Int)) Int (owner_new i))
(define-fun full-off ((i Int)) Int (off_new (owner_new i) (- i (pref_new (owner_new i)))))

; Single-block splice parameters (src/editor/find.rs:204-242)
(define-const old_len Int (cnt_old b_edit))
(define-const new_len Int (min2 (cnt_new b_edit) (+ M 1)))
(define-const splice_start Int (pref_old b_edit))
(define-const splice_end Int (+ splice_start old_len))
(define-const raw_len Int (+ (- tot_old old_len) new_len))
(define-const delta Int (- new_len old_len))

; Spliced match entry at index i in [0, raw_len)
(define-fun m-ord-raw ((i Int)) Int
  (ite (< i splice_start)
       (m-ord-old i)
       (ite (< i (+ splice_start new_len))
            b_edit
            (m-ord-old (- i delta)))))

(define-fun m-off-raw ((i Int)) Int
  (ite (< i splice_start)
       (m-off-old i)
       (ite (< i (+ splice_start new_len))
            (off_new b_edit (- i splice_start))
            (m-off-old (- i delta)))))

; Incremental by_block update (src/editor/find.rs:230-242, uncapped case)
(define-fun bb-pres-new ((o Int)) Bool
  (ite (= o b_edit) (> new_len 0) (bb-pres-old o)))

(define-fun bb-start-new ((o Int)) Int
  (ite (= o b_edit)
       splice_start
       (ite (>= (bb-start-old o) splice_end)
            (+ (bb-start-old o) delta)
            (bb-start-old o))))

(define-fun bb-end-new ((o Int)) Int
  (ite (= o b_edit)
       (+ splice_start new_len)
       (ite (>= (bb-start-old o) splice_end)
            (+ (bb-end-old o) delta)
            (bb-end-old o))))

; Owner-interval axioms for a specific index i
(define-fun valid-owner-old ((i Int)) Bool
  (let ((o (owner_old i)))
    (and (valid-blk o)
         (mono-pair o b_edit)
         (<= (pref_old o) i)
         (< i (pref_old (+ o 1))))))

(define-fun valid-owner-new ((i Int)) Bool
  (let ((o (owner_new i)))
    (and (valid-blk o)
         (mono-pair o b_edit)
         (<= (pref_new o) i)
         (< i (pref_new (+ o 1))))))

; ============================================================================
; F0: Anti-vacuity Reachability Checks (grow, shrink-to-zero, cap overflow)
; ============================================================================
(push)
(assert (= M 10000)) (assert (= N 3)) (assert (= b_edit 1))
(assert (valid-blk 0)) (assert (valid-blk 2))
(assert (mono-pair 0 1)) (assert (mono-pair 1 2)) (assert (mono-pair 0 2))
(assert (= (cnt_old 0) 2)) (assert (= (cnt_old 1) 1)) (assert (= (cnt_old 2) 3))
(assert (= (cnt_new 1) 5))
(assert (= (pref_old 3) 6))
(echo "CHECK f0_reachability_uncapped_grow EXPECT sat")
(check-sat)
(pop)

(push)
(assert (= N 3)) (assert (= b_edit 1))
(assert (valid-blk 0)) (assert (valid-blk 2))
(assert (mono-pair 0 1)) (assert (mono-pair 1 2)) (assert (mono-pair 0 2))
(assert (> (cnt_old 0) 0)) (assert (> (cnt_old 1) 0)) (assert (> (cnt_old 2) 0))
(assert (= (cnt_new 1) 0))
(echo "CHECK f0_reachability_shrink_to_zero EXPECT sat")
(check-sat)
(pop)

(push)
(assert (= N 3)) (assert (= b_edit 1))
(assert (valid-blk 0)) (assert (valid-blk 2))
(assert (mono-pair 0 1)) (assert (mono-pair 1 2)) (assert (mono-pair 0 2))
(assert (> (cnt_old 0) 0)) (assert (> (cnt_new 1) (+ M 5)))
(assert (> raw_len M))
(echo "CHECK f0_reachability_cap_overflow EXPECT sat")
(check-sat)
(pop)

; ============================================================================
; F1: partition_point(|&o| o < b_edit) == pref_old(b_edit) when old_r is None
; ============================================================================
(push)
(assert (= (cnt_old b_edit) 0)) ; old_r is None
(declare-const p Int)
(assert (and (<= 0 p) (<= p tot_old)))
(assert (not (= p (pref_old b_edit))))

; If p < pref_old(b_edit), inspect index p (must have m_ord_old(p) >= b_edit)
(assert (=> (< p (pref_old b_edit))
            (and (valid-owner-old p)
                 (>= (m-ord-old p) b_edit))))
; If p > pref_old(b_edit), inspect index pref_old(b_edit) (must have m_ord_old < b_edit)
(assert (=> (> p (pref_old b_edit))
            (and (valid-owner-old (pref_old b_edit))
                 (< (m-ord-old (pref_old b_edit)) b_edit))))
(echo "CHECK f1_partition_point_exactness EXPECT unsat")
(check-sat)
(pop)

; ============================================================================
; F2: Uncapped Splice (raw_len <= M) — Exact Equivalence, Bijection & Ordering
; ============================================================================

; F2a: Cap agreement, total length, and by_block range bijection (no underflow)
(push)
(assert (<= raw_len M))
(declare-const o_chk Int)
(assert (valid-blk o_chk))
(assert (mono-pair o_chk b_edit))

(assert (or
  full_capped
  (not (= raw_len tot_new))
  (not (= raw_len full_len))
  (not (= (bb-pres-new o_chk) (> (cnt_new o_chk) 0)))
  (and (bb-pres-new o_chk)
       (or (< (bb-start-new o_chk) 0)
           (<= (bb-end-new o_chk) (bb-start-new o_chk))
           (not (= (bb-start-new o_chk) (pref_new o_chk)))
           (not (= (bb-end-new o_chk) (pref_new (+ o_chk 1))))))))
(echo "CHECK f2a_uncapped_by_block_bijection_and_cap EXPECT unsat")
(check-sat)
(pop)

; F2b: Element-by-element equivalence with full scan for arbitrary i_chk in [0, full_len)
(push)
(assert (<= raw_len M))
(declare-const i_chk Int)
(assert (and (<= 0 i_chk) (< i_chk full_len)))
(assert (valid-owner-new i_chk))

; Instantiate owner_old on the pre-splice source index when outside b_edit's new span
(assert (=> (< i_chk splice_start)
            (and (valid-owner-old i_chk)
                 (mono-pair (owner_old i_chk) (owner_new i_chk))
                 (= (off_new (owner_old i_chk) (- i_chk (pref_old (owner_old i_chk))))
                    (off_old (owner_old i_chk) (- i_chk (pref_old (owner_old i_chk))))))))
(assert (=> (>= i_chk (+ splice_start new_len))
            (let ((src (- i_chk delta)))
              (and (valid-owner-old src)
                   (mono-pair (owner_old src) (owner_new i_chk))
                   (= (off_new (owner_old src) (- src (pref_old (owner_old src))))
                      (off_old (owner_old src) (- src (pref_old (owner_old src)))))))))

(assert (or
  (not (= (m-ord-raw i_chk) (full-ord i_chk)))
  (not (= (m-off-raw i_chk) (full-off i_chk)))))
(echo "CHECK f2b_uncapped_elementwise_equiv_to_full_scan EXPECT unsat")
(check-sat)
(pop)

; F2c: Strict lexicographic ordering (m_ord_raw[i], m_off_raw[i]) < (m_ord_raw[j], m_off_raw[j])
(push)
(assert (<= raw_len M))
(declare-const i_chk Int)
(declare-const j_chk Int)
(assert (and (<= 0 i_chk) (< i_chk j_chk) (< j_chk raw_len)))
(assert (valid-owner-new i_chk))
(assert (valid-owner-new j_chk))
(assert (mono-pair (owner_new i_chk) (owner_new j_chk)))
; Same-block offsets are strictly increasing
(assert (=> (= (owner_new i_chk) (owner_new j_chk))
            (< (off_new (owner_new i_chk) (- i_chk (pref_new (owner_new i_chk))))
               (off_new (owner_new j_chk) (- j_chk (pref_new (owner_new j_chk)))))))
; Link raw entries to full_ord / full_off (proved in F2b)
(assert (= (m-ord-raw i_chk) (full-ord i_chk)))
(assert (= (m-off-raw i_chk) (full-off i_chk)))
(assert (= (m-ord-raw j_chk) (full-ord j_chk)))
(assert (= (m-off-raw j_chk) (full-off j_chk)))

(assert (not (or (< (m-ord-raw i_chk) (m-ord-raw j_chk))
                 (and (= (m-ord-raw i_chk) (m-ord-raw j_chk))
                      (< (m-off-raw i_chk) (m-off-raw j_chk))))))
(echo "CHECK f2c_uncapped_strict_lexicographic_order EXPECT unsat")
(check-sat)
(pop)

; ============================================================================
; F3: Capped Overflow Splice (raw_len > M) — Exact Equivalence on [0, M)
; ============================================================================
(push)
(assert (> raw_len M))
(declare-const i_chk Int)
(declare-const o_chk Int)

; Check 1: raw_len > M implies full_capped (tot_new > M) and full_len == M
(push)
(assert (or (not full_capped) (not (= full_len M))))
(echo "CHECK f3a_capped_flag_and_len_iff_full_scan EXPECT unsat")
(check-sat)
(pop)

; Check 2: For EVERY i_chk in [0, M), truncated splice equals full scan exactly
(push)
(assert (and (<= 0 i_chk) (< i_chk M)))
(assert (valid-owner-new i_chk))
; Note: if i_chk >= splice_start + new_len, since i_chk < M and new_len <= M+1,
; we necessarily have new_len < M, hence cnt_new(b_edit) == new_len and delta == true_delta!
(assert (=> (< i_chk splice_start)
            (and (valid-owner-old i_chk)
                 (mono-pair (owner_old i_chk) (owner_new i_chk))
                 (= (off_new (owner_old i_chk) (- i_chk (pref_old (owner_old i_chk))))
                    (off_old (owner_old i_chk) (- i_chk (pref_old (owner_old i_chk))))))))
(assert (=> (>= i_chk (+ splice_start new_len))
            (let ((src (- i_chk delta)))
              (and (valid-owner-old src)
                   (mono-pair (owner_old src) (owner_new i_chk))
                   (= (off_new (owner_old src) (- src (pref_old (owner_old src))))
                      (off_old (owner_old src) (- src (pref_old (owner_old src)))))))))
(assert (or
  (not (= (m-ord-raw i_chk) (full-ord i_chk)))
  (not (= (m-off-raw i_chk) (full-off i_chk)))))
(echo "CHECK f3b_capped_elementwise_equiv_on_0_to_M EXPECT unsat")
(check-sat)
(pop)

; Check 3: rebuild_by_block partitions [0, M) into exact [pref_new(o), min(pref_new(o+1), M))
(push)
(assert (valid-blk o_chk))
(assert (mono-pair o_chk b_edit))
(assert (< (pref_new o_chk) M))
(assert (> (cnt_new o_chk) 0))
(assert (<= (pref_new o_chk) i_chk))
(assert (< i_chk (min2 (pref_new (+ o_chk 1)) M)))
(assert (valid-owner-new i_chk))
(assert (mono-pair o_chk (owner_new i_chk)))
(assert (= (m-ord-raw i_chk) (full-ord i_chk))) ; proved in F3b
(assert (not (= (m-ord-raw i_chk) o_chk)))
(echo "CHECK f3c_capped_rebuild_by_block_partition EXPECT unsat")
(check-sat)
(pop)
(pop)

; ============================================================================
; F4: Negative Control — Off-by-one `v.start > splice_end` Shift Is Caught
; ============================================================================
(push)
(assert (<= raw_len M))
(assert (> delta 0))
(declare-const o_next Int)
(assert (valid-blk o_next))
(assert (mono-pair b_edit o_next))
(assert (< b_edit o_next))
(assert (bb-pres-old o_next))
(assert (= (bb-start-old o_next) splice_end))
; Buggy shift using `>` instead of `>=` leaves o_next unshifted at splice_end
(define-const buggy_start Int
  (ite (> (bb-start-old o_next) splice_end)
       (+ (bb-start-old o_next) delta)
       (bb-start-old o_next)))
(assert (not (= buggy_start (pref_new o_next))))
(echo "CHECK f4_negative_control_strict_gt_shift_caught EXPECT sat")
(check-sat)
(pop)
