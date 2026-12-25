; ============================================================================
; Oh My Notes — Unbounded Z3 SMT-LIB2 Proofs of Post-v0.0.6 / v0.0.8 Invariants
; ============================================================================
; Covers all 9 Track A3 implicit invariant families across crypto, locking,
; editor pro-escape, async autosave / progressive markdown, store trash
; partitions, relational table links, incremental SQLite record bodies, and
; Cloudflare Workers Cloud E2EE / object reservation:
;   Z1. Standalone Envelope AAD Context-Binding & Sync-Conflict Rebind Non-Bypass
;       (crates/core/src/doc_crypto.rs:763-873, crates/core/src/store.rs:3466-3477,5347-5418)
;   Z2. Folder Vault Tree Non-Nesting & Unique Enclosing-Vault Resolution
;       (crates/core/src/doc_crypto.rs:553-568,1102-1130,1344-1375;
;        crates/core/src/store.rs:5098-5166,5420-5434)
;   Z3. SessionKeyCache Monotonic Idle-Lock Expiry & LockState 3-Way OS-Flag Reconciliation
;       (crates/core/src/doc_crypto.rs:378-466; crates/core/src/lock.rs:146-180,297-434)
;   Z4. 21-Layer resolve_editor_escape_with_pro Priority Lattice & keep_md_preview Invariance
;       (src/editor/view.rs:895-912,2712-2846,4721-4727,5690-5789)
;   Z5. 3-Hop Off-Thread Autosave Generation CAS, SaveJob Drop Refcount Conservation,
;       & Progressive Markdown append_loaded Epoch Idempotence
;       (src/autosave.rs:123-196; crates/core/src/store/save_job.rs:173-286;
;        src/app.rs:3732-3895; crates/core/src/editor/core.rs:954-982)
;   Z6. Store Active index vs trash Partition Disjointness (dom(index) ∩ dom(trash) == ∅)
;       (crates/core/src/store.rs:4236-4444)
;   Z7. Relational table::Doc Bidirectional FieldType::Link Symmetry & opts.single Cardinality
;       (crates/core/src/table/actions.rs:21-200,369-397; crates/core/src/table/ops.rs:151-183)
;   Z8. Incremental SQLite Dirty _record_bodies Deletion Non-Resurrection Equivalence
;       (crates/core/src/table/ops.rs:118-183; crates/core/src/table/sqlite.rs:299-355)
;   Z9. Cloud E2EE /encrypt Atomic Key-Commit Ordering & Account.objects Reservation Refcount
;       (cloud/api/src/index.ts:223-240,327-345; cloud/api/src/keys.ts:47-58;
;        cloud/api/src/account.ts:89-97)
;
; Every section includes:
;   - Reachability sanity checks (EXPECT sat) to rule out vacuous axioms
;   - Pre-fix negative controls (EXPECT sat) proving buggy logic admits counterexamples
;   - Unbounded universal / inductive proofs (EXPECT unsat on negated invariant)
;
; Verified with: z3 -smt2 formal/z3/v008_invariants.smt2
; ============================================================================

(set-logic ALL)

(define-fun b2i ((b Bool)) Int (ite b 1 0))

; ============================================================================
; Z1: Standalone Envelope AAD Context-Binding & Sync-Conflict Rebind Non-Bypass
; ============================================================================
; Mirrors doc_crypto::verify_expected_context and Store::{read_doc_text,
; unlock_doc, change_doc_password, remove_doc_password}.
;
; Encoding:
;   EMPTY_REL = 0; any valid normalized path has rel > 0.
;   verify-ctx(hdr_id, hdr_rel, has_exp, exp_id, exp_rel):
;     passes iff !has_exp OR (hdr_id == exp_id && (exp_rel == 0 || hdr_rel == exp_rel))

(define-const EMPTY_REL Int 0)

(define-fun z1-verify-ctx
  ((hdr_id Int) (hdr_rel Int) (has_exp Bool) (exp_id Int) (exp_rel Int)) Bool
  (=> has_exp
      (and (= hdr_id exp_id)
           (or (= exp_rel EMPTY_REL) (= hdr_rel exp_rel)))))

; Pre-fix buggy Store::unlock_doc / read_doc_text:
;   let expected = (hdr_id == req_id).then(|| DocContext(req_id, req_rel));
;   When hdr_id != req_id (cross-note file swap), expected becomes None!
(define-fun z1-buggy-open
  ((aead_ok Bool) (hdr_id Int) (hdr_rel Int)
   (req_id Int) (req_rel Int) (is_conflict_rel Bool)) Bool
  (let ((has_exp (= hdr_id req_id)))
    (and aead_ok
         (or (z1-verify-ctx hdr_id hdr_rel has_exp req_id req_rel)
             (and is_conflict_rel
                  (z1-verify-ctx hdr_id hdr_rel true hdr_id hdr_rel))))))

; Pre-fix buggy conflict fallback without hdr_id == req_id guard:
;   Even if primary check always passes Some(req_ctx), falling back to
;   stored_ctx whenever is_conflict_rel(req_rel) without requiring hdr_id == req_id
;   allows cross-note swap via a conflict-styled filename!
(define-fun z1-buggy-conflict-fallback
  ((aead_ok Bool) (hdr_id Int) (hdr_rel Int)
   (req_id Int) (req_rel Int) (is_conflict_rel Bool)) Bool
  (and aead_ok
       (or (z1-verify-ctx hdr_id hdr_rel true req_id req_rel)
           (and is_conflict_rel
                (z1-verify-ctx hdr_id hdr_rel true hdr_id hdr_rel)))))

; Fixed Store standalone open:
;   1. Primary check ALWAYS passes Some(DocContext(req_id, req_rel)).
;   2. Conflict fallback permitted ONLY when hdr_id == req_id AND is_conflict_rel(req_rel),
;      decrypting under stored_ctx and rebinding the envelope header to (req_id, req_rel).
(define-fun z1-fixed-open
  ((aead_ok Bool) (hdr_id Int) (hdr_rel Int)
   (req_id Int) (req_rel Int) (is_conflict_rel Bool)) Bool
  (and aead_ok
       (or (z1-verify-ctx hdr_id hdr_rel true req_id req_rel)
           (and (= hdr_id req_id)
                is_conflict_rel
                (z1-verify-ctx hdr_id hdr_rel true hdr_id hdr_rel)))))

; Post-open header context after fixed open (rebound to req_rel on conflict fallback)
(define-fun z1-fixed-post-rel
  ((hdr_id Int) (hdr_rel Int) (req_id Int) (req_rel Int) (is_conflict_rel Bool)) Int
  (ite (z1-verify-ctx hdr_id hdr_rel true req_id req_rel)
       hdr_rel
       (ite (and (= hdr_id req_id) is_conflict_rel) req_rel hdr_rel)))

; Z1.0: Reachability — both normal open and legitimate same-doc conflict rebind succeed
(push 1)
(declare-const id_a Int) (declare-const rel_orig Int) (declare-const rel_conf Int)
(assert (> rel_orig EMPTY_REL))
(assert (> rel_conf EMPTY_REL))
(assert (not (= rel_orig rel_conf)))
(assert (z1-fixed-open true id_a rel_orig id_a rel_orig false))
(assert (z1-fixed-open true id_a rel_orig id_a rel_conf true))
(assert (= (z1-fixed-post-rel id_a rel_orig id_a rel_conf true) rel_conf))
(echo "CHECK z1_reachability_normal_and_conflict_rebind EXPECT sat")
(check-sat)
(pop 1)

; Z1.1: Negative control — pre-fix conditional `expected = (hdr_id == req_id)`
;       bypasses AAD context verification on a cross-note file swap!
(push 1)
(declare-const hdr_id Int) (declare-const hdr_rel Int)
(declare-const req_id Int) (declare-const req_rel Int)
(assert (> hdr_rel EMPTY_REL))
(assert (> req_rel EMPTY_REL))
(assert (not (= hdr_id req_id)))
(assert (not (= hdr_rel req_rel)))
(assert (z1-buggy-open true hdr_id hdr_rel req_id req_rel false))
(echo "CHECK z1_negative_control_buggy_conditional_expected_cross_note_swap EXPECT sat")
(check-sat)
(pop 1)

; Z1.2: Negative control — unrestricted conflict fallback (missing hdr_id == req_id)
;       still allows cross-note swap when attacker targets a conflict-named file!
(push 1)
(declare-const hdr_id Int) (declare-const hdr_rel Int)
(declare-const req_id Int) (declare-const req_rel Int)
(assert (> hdr_rel EMPTY_REL))
(assert (> req_rel EMPTY_REL))
(assert (not (= hdr_id req_id)))
(assert (z1-buggy-conflict-fallback true hdr_id hdr_rel req_id req_rel true))
(echo "CHECK z1_negative_control_buggy_conflict_fallback_without_id_match EXPECT sat")
(check-sat)
(pop 1)

; Z1.3: Universal soundness — fixed open guarantees:
;   1. Zero cross-note swap bypass (open => hdr_id == req_id, conflict or not).
;   2. Zero non-conflict path transplant bypass (open && !is_conflict_rel => hdr_rel == req_rel).
;   3. Post-rebind header ALWAYS binds to (req_id, req_rel) and requires aead_ok.
(push 1)
(declare-const aead_ok Bool)
(declare-const hdr_id Int) (declare-const hdr_rel Int)
(declare-const req_id Int) (declare-const req_rel Int)
(declare-const is_conflict_rel Bool)
(assert (> req_rel EMPTY_REL))
(assert (> hdr_rel EMPTY_REL))
(define-const ok Bool (z1-fixed-open aead_ok hdr_id hdr_rel req_id req_rel is_conflict_rel))
(define-const post_rel Int (z1-fixed-post-rel hdr_id hdr_rel req_id req_rel is_conflict_rel))
(assert (and ok
             (or (not aead_ok)
                 (not (= hdr_id req_id))
                 (and (not is_conflict_rel) (not (= hdr_rel req_rel)))
                 (not (= post_rel req_rel)))))
(echo "CHECK z1_fixed_aad_context_binding_zero_cross_note_swap EXPECT unsat")
(check-sat)
(pop 1)


; ============================================================================
; Z2: Folder Vault Tree Non-Nesting & Unique Enclosing-Vault Resolution
; ============================================================================
; Mirrors doc_crypto::find_enclosing_vault, doc_crypto::encrypt_folder_recursive,
; Store::enclosing_vault, Store::encrypt_folder, and Store::ensure_crypto_move_allowed.

; Z2.0: Reachability — concrete 4-node tree with two sibling non-nested vaults under ROOT
;       satisfies EVERY universal tree & non-nesting axiom used in Z2.2/Z2.3!
(push 1)
(define-const root Int 0) (define-const v1 Int 1) (define-const v2 Int 2) (define-const d1 Int 3)
(define-fun anc ((a Int) (b Int)) Bool
  (or (= a b)
      (and (= a 0) (or (= b 1) (= b 2) (= b 3)))
      (and (= a 1) (= b 3))))
(define-fun depth ((x Int)) Int
  (ite (= x 0) 0 (ite (or (= x 1) (= x 2)) 1 (ite (= x 3) 2 10))))
(define-fun is_vault ((x Int)) Bool (or (= x 1) (= x 2)))
(define-fun fmk ((x Int)) Int (+ 100 x))

(assert (forall ((x Int)) (anc x x)))
(assert (forall ((x Int) (y Int)) (=> (and (anc x y) (anc y x)) (= x y))))
(assert (forall ((x Int) (y Int) (z Int)) (=> (and (anc x y) (anc y z)) (anc x z))))
(assert (forall ((a Int) (b Int) (d Int)) (=> (and (anc a d) (anc b d)) (or (anc a b) (anc b a)))))
(assert (forall ((a Int) (b Int)) (=> (and (anc a b) (not (= a b))) (< (depth a) (depth b)))))
(assert (forall ((x Int)) (>= (depth x) 0)))
(assert (forall ((u Int) (v Int)) (=> (and (is_vault u) (is_vault v) (anc u v)) (= u v))))
(assert (forall ((u Int) (v Int)) (=> (and (is_vault u) (is_vault v) (not (= u v))) (not (= (fmk u) (fmk v))))))

(assert (anc root v1)) (assert (anc root v2)) (assert (anc v1 d1))
(assert (not (anc v1 v2))) (assert (not (anc v2 v1)))
(assert (not (is_vault root))) (assert (is_vault v1)) (assert (is_vault v2)) (assert (not (is_vault d1)))
(echo "CHECK z2_reachability_non_nested_sibling_vaults EXPECT sat")
(check-sat)
(pop 1)

; Z2.1: Negative control — allowing nested Outer/Inner vaults makes enclosing_vault(doc)
;       resolve to Inner (FMK_inner, shorter rel path) while doc was sealed under Outer!
(push 1)
(define-const outer_v Int 1) (define-const inner_v Int 2) (define-const doc Int 3)
(declare-const ev Int)
(define-fun anc ((a Int) (b Int)) Bool
  (or (= a b)
      (and (= a 1) (or (= b 2) (= b 3)))
      (and (= a 2) (= b 3))))
(define-fun depth ((x Int)) Int
  (ite (= x 1) 1 (ite (= x 2) 2 (ite (= x 3) 3 10))))
(define-fun is_vault ((x Int)) Bool (or (= x 1) (= x 2)))
(define-fun fmk ((x Int)) Int (+ 100 x))

(assert (forall ((x Int)) (anc x x)))
(assert (forall ((x Int) (y Int)) (=> (and (anc x y) (anc y x)) (= x y))))
(assert (forall ((x Int) (y Int) (z Int)) (=> (and (anc x y) (anc y z)) (anc x z))))
(assert (forall ((a Int) (b Int) (d Int)) (=> (and (anc a d) (anc b d)) (or (anc a b) (anc b a)))))
(assert (forall ((a Int) (b Int)) (=> (and (anc a b) (not (= a b))) (< (depth a) (depth b)))))
(assert (forall ((x Int)) (>= (depth x) 0)))
; Distinct vaults have distinct FMKs
(assert (forall ((u Int) (v Int)) (=> (and (is_vault u) (is_vault v) (not (= u v))) (not (= (fmk u) (fmk v))))))

; Nested vault hierarchy: Outer -> Inner -> doc (both Outer and Inner are vaults!)
(assert (not (= outer_v inner_v)))
(assert (not (= inner_v doc)))
(assert (anc outer_v inner_v))
(assert (anc inner_v doc))
(assert (is_vault outer_v))
(assert (is_vault inner_v))
(assert (not (is_vault doc)))

; Nearest enclosing vault resolution (find_enclosing_vault):
; ev is a vault ancestor of doc, and every vault ancestor of doc is an ancestor of ev.
(assert (is_vault ev))
(assert (anc ev doc))
(assert (forall ((w Int)) (=> (and (is_vault w) (anc w doc)) (anc w ev))))

; Counterexample: doc was sealed under Outer, yet enclosing_vault(doc) == Inner != Outer,
; causing BOTH FMK mismatch AND rel-path depth mismatch!
(assert (= ev inner_v))
(assert (not (= (fmk ev) (fmk outer_v))))
(assert (not (= (- (depth doc) (depth ev)) (- (depth doc) (depth outer_v)))))
(echo "CHECK z2_negative_control_nested_outer_inner_fmk_and_rel_mismatch EXPECT sat")
(check-sat)
(pop 1)

; Z2.2: Universal soundness — under the non-nesting invariant, ANY document sealed under
;       a vault ancestor v_seal has a UNIQUE enclosing vault ev == v_seal, guaranteeing
;       exact FMK match and exact relative-path depth match!
(push 1)
(declare-const v_seal Int) (declare-const ev Int) (declare-const doc Int)
(declare-fun anc (Int Int) Bool)
(declare-fun depth (Int) Int)
(declare-fun is_vault (Int) Bool)
(declare-fun fmk (Int) Int)

(assert (forall ((x Int)) (anc x x)))
(assert (forall ((x Int) (y Int)) (=> (and (anc x y) (anc y x)) (= x y))))
(assert (forall ((x Int) (y Int) (z Int)) (=> (and (anc x y) (anc y z)) (anc x z))))
(assert (forall ((a Int) (b Int) (d Int)) (=> (and (anc a d) (anc b d)) (or (anc a b) (anc b a)))))
(assert (forall ((a Int) (b Int)) (=> (and (anc a b) (not (= a b))) (< (depth a) (depth b)))))
; Non-nesting invariant: no two distinct vaults are ancestor/descendant
(assert (forall ((u Int) (v Int)) (=> (and (is_vault u) (is_vault v) (anc u v)) (= u v))))

; doc was sealed under vault ancestor v_seal; find_enclosing_vault returned ev
(assert (is_vault v_seal)) (assert (anc v_seal doc))
(assert (is_vault ev))     (assert (anc ev doc))
(assert (forall ((w Int)) (=> (and (is_vault w) (anc w doc)) (anc w ev))))

; Negated theorem: can ev != v_seal, or FMK differ, or rel-path depth differ?
(assert (or
  (not (= ev v_seal))
  (not (= (fmk ev) (fmk v_seal)))
  (not (= (- (depth doc) (depth ev)) (- (depth doc) (depth v_seal))))))
(echo "CHECK z2_fixed_non_nesting_unique_enclosing_vault_fmk_and_rel EXPECT unsat")
(check-sat)
(pop 1)

; Z2.3: Inductive preservation — BOTH encrypt_folder (with non-nesting guard)
;       AND move_subtree (with cross-vault boundary guard) preserve non-nesting!
(push 1)
(declare-fun anc (Int Int) Bool)
(declare-fun is_vault (Int) Bool)

; Tree partial order + linear ancestors + pre-state non-nesting invariant
(assert (forall ((x Int)) (anc x x)))
(assert (forall ((x Int) (y Int)) (=> (and (anc x y) (anc y x)) (= x y))))
(assert (forall ((x Int) (y Int) (z Int)) (=> (and (anc x y) (anc y z)) (anc x z))))
(assert (forall ((a Int) (b Int) (d Int)) (=> (and (anc a d) (anc b d)) (or (anc a b) (anc b a)))))
(assert (forall ((u Int) (v Int)) (=> (and (is_vault u) (is_vault v) (anc u v)) (= u v))))

; Case A: encrypt_folder(target) guarded by no vault ancestor AND no vault descendant
(declare-const target Int)
(assert (forall ((a Int)) (=> (and (anc a target) (not (= a target))) (not (is_vault a)))))
(assert (forall ((d Int)) (=> (and (anc target d) (not (= target d))) (not (is_vault d)))))
(define-fun is-vault-enc ((x Int)) Bool (or (is_vault x) (= x target)))

; Case B: move(src, dst_parent) with !anc(src, dst_parent) and same enclosing vault
;         (strict vault ancestors of src == vault ancestors of dst_parent)
(declare-const src Int) (declare-const dst_parent Int)
(assert (not (anc src dst_parent)))
(assert (forall ((a Int))
  (= (and (is_vault a) (anc a src) (not (= a src)))
     (and (is_vault a) (anc a dst_parent)))))
; Post-move ancestor relation:
(define-fun anc-move ((u Int) (v Int)) Bool
  (ite (anc src v)
       (or (and (anc src u) (anc u v))
           (and (not (anc src u)) (anc u dst_parent)))
       (anc u v)))

(declare-const u_bad Int) (declare-const v_bad Int)
(assert (or
  ; Violates non-nesting after encrypt_folder
  (and (is-vault-enc u_bad) (is-vault-enc v_bad) (anc u_bad v_bad) (not (= u_bad v_bad)))
  ; Violates non-nesting after move
  (and (is_vault u_bad) (is_vault v_bad) (anc-move u_bad v_bad) (not (= u_bad v_bad)))))
(echo "CHECK z2_fixed_encrypt_and_move_preserve_non_nesting_induction EXPECT unsat")
(check-sat)
(pop 1)


; ============================================================================
; Z3: SessionKeyCache Monotonic Idle-Lock Expiry & LockState 3-Way Reconciliation
; ============================================================================
; Part A mirrors doc_crypto::SessionKeyCache::{is_entry_expired, get_at,
; is_unlocked_at, evict_expired_at} (doc_crypto.rs:378-466).
; Part B mirrors lock::LockState::{lock_of, set_locked, reconcile_os_flags}
; (lock.rs:146-180, 297-434).

(define-fun z3-expired
  ((present Bool) (last_used Int) (has_limit Bool) (limit Int) (now Int)) Bool
  (and present has_limit (>= now last_used) (>= (- now last_used) limit)))

; Fixed get_at: evicts if expired -> None; else refreshes last_used = now -> Some
(define-fun z3-get-ret ((present Bool) (last_used Int) (has_limit Bool) (limit Int) (now Int)) Bool
  (and present (not (z3-expired present last_used has_limit limit now))))

(define-fun z3-get-present ((present Bool) (last_used Int) (has_limit Bool) (limit Int) (now Int)) Bool
  (z3-get-ret present last_used has_limit limit now))

(define-fun z3-get-last-used ((present Bool) (last_used Int) (has_limit Bool) (limit Int) (now Int)) Int
  (ite (z3-get-ret present last_used has_limit limit now) now last_used))

; Fixed is_unlocked_at: evicts if expired -> false; else returns present WITHOUT refreshing last_used!
(define-fun z3-unlocked-ret ((present Bool) (last_used Int) (has_limit Bool) (limit Int) (now Int)) Bool
  (and present (not (z3-expired present last_used has_limit limit now))))

(define-fun z3-unlocked-present ((present Bool) (last_used Int) (has_limit Bool) (limit Int) (now Int)) Bool
  (z3-unlocked-ret present last_used has_limit limit now))

(define-fun z3-unlocked-last-used ((present Bool) (last_used Int) (has_limit Bool) (limit Int) (now Int)) Int
  last_used)

; Z3.0: Reachability of SessionKeyCache insert -> get_at refresh -> is_unlocked_at poll -> expire
(push 1)
(declare-const limit Int) (declare-const t0 Int) (declare-const t1 Int) (declare-const t2 Int) (declare-const t3 Int)
(assert (= limit 300)) (assert (= t0 1000)) (assert (= t1 1100)) (assert (= t2 1350)) (assert (= t3 1400))
; get_at(t1) succeeds & refreshes last_used to 1100
(assert (z3-get-ret true t0 true limit t1))
(define-const lu1 Int (z3-get-last-used true t0 true limit t1))
(assert (= lu1 1100))
; is_unlocked_at(t2=1350) succeeds & preserves last_used=1100
(assert (z3-unlocked-ret true lu1 true limit t2))
(define-const lu2 Int (z3-unlocked-last-used true lu1 true limit t2))
(assert (= lu2 1100))
; at t3=1400 (1400 - 1100 == 300 >= limit), get_at returns None and evicts!
(assert (not (z3-get-ret true lu2 true limit t3)))
(echo "CHECK z3_reachability_session_key_cache_lifecycle EXPECT sat")
(check-sat)
(pop 1)

; Z3.1: Negative control — if is_unlocked_at refreshed last_used (e.g. UI polling via get_at),
;       periodic polls at t1 < t0 + limit keep the key alive past t0 + limit indefinitely!
(push 1)
(declare-const limit Int) (declare-const t0 Int) (declare-const t1 Int) (declare-const t2 Int)
(assert (> limit 0))
(assert (<= t0 t1)) (assert (< (- t1 t0) limit))
(assert (>= (- t2 t0) limit)) (assert (< (- t2 t1) limit))
; Buggy is_unlocked_at refreshes last_used to t1
(define-const buggy_lu1 Int (z3-get-last-used true t0 true limit t1))
; At t2 >= t0 + limit, key erroneously remains unlocked!
(assert (z3-get-ret true buggy_lu1 true limit t2))
(echo "CHECK z3_negative_control_buggy_is_unlocked_refresh_defeats_idle_lock EXPECT sat")
(check-sat)
(pop 1)

; Z3.2: Universal soundness of SessionKeyCache monotonic idle-lock expiry
(push 1)
(declare-const present Bool) (declare-const lu0 Int)
(declare-const has_limit Bool) (declare-const limit Int)
(declare-const t1 Int) (declare-const t2 Int)
(assert (>= limit 0))
(assert (<= lu0 t1))
(assert (<= t1 t2))

; Step 1a: get_at(t1)
(define-const g_ret Bool (z3-get-ret present lu0 has_limit limit t1))
(define-const g_pres Bool (z3-get-present present lu0 has_limit limit t1))
(define-const g_lu Int (z3-get-last-used present lu0 has_limit limit t1))

; Step 1b: is_unlocked_at(t1) followed by get_at(t2) / is_unlocked_at(t2)
(define-const u_ret1 Bool (z3-unlocked-ret present lu0 has_limit limit t1))
(define-const u_pres1 Bool (z3-unlocked-present present lu0 has_limit limit t1))
(define-const u_lu1 Int (z3-unlocked-last-used present lu0 has_limit limit t1))
(define-const g_ret2 Bool (z3-get-ret u_pres1 u_lu1 has_limit limit t2))
(define-const u_ret2 Bool (z3-unlocked-ret u_pres1 u_lu1 has_limit limit t2))
(define-const exp1 Bool (z3-expired present lu0 has_limit limit t1))

(assert (or
  ; Expired key returned or not evicted by get_at
  (and exp1 (or g_ret g_pres))
  ; Expired key returned or not evicted by is_unlocked_at
  (and exp1 (or u_ret1 u_pres1))
  ; get_at refreshes last_used iff present && !expired
  (and present (not exp1) (not (= g_lu t1)))
  (and (or (not present) exp1) (not (= g_lu lu0)))
  ; get_at breaks monotonicity of last_used
  (< g_lu lu0)
  ; is_unlocked_at EVER mutates last_used
  (not (= u_lu1 lu0))
  ; Polling is_unlocked_at(t1) delays expiry past lu0 + limit at t2
  (and has_limit (>= (- t2 lu0) limit) (or g_ret2 u_ret2))))
(echo "CHECK z3_fixed_session_key_cache_monotonic_idle_expiry EXPECT unsat")
(check-sat)
(pop 1)

; Part B: LockState 3-Way OS-Flag Reconciliation (lock.rs:351-434)
(define-fun z3-lock-want ((own Bool) (held Bool) (base Bool) (has Bool)) Bool
  (ite (= has base) (or own held)
    (ite has true
      (ite held true false))))

(define-fun z3-lock-relock-req ((own Bool) (held Bool) (base Bool) (has Bool)) Bool
  (and (not (= has base))
       (ite has (and (not own) (not held))
         (and (not held) own))))

; Z3.3: Reachability of ancestor override and writable external lock adoption
(push 1)
; Ancestor lock overrides externally cleared OS flag (held=true, base=true, has=false)
(assert (z3-lock-want false true true false))
(assert (not (z3-lock-relock-req false true true false)))
; External lock adopted when own=false, held=false, base=false, has=true
(assert (z3-lock-want false false false true))
(assert (z3-lock-relock-req false false false true))
(echo "CHECK z3_reachability_lock_state_3way_reconcile EXPECT sat")
(check-sat)
(pop 1)

; Z3.4: Negative control — naive 2-way reconciliation (`want = has`, ignoring ancestor `held`)
;       lets an externally cleared OS flag unlock a file inside a locked folder/top!
(push 1)
(declare-const own Bool) (declare-const held Bool) (declare-const base Bool) (declare-const has Bool)
(assert held) (assert base) (assert (not has))
(define-const buggy_want Bool has)
(assert (not buggy_want))
(echo "CHECK z3_negative_control_buggy_2way_reconcile_breaks_ancestor_lock EXPECT sat")
(check-sat)
(pop 1)

; Z3.5: Universal soundness of LockState 3-way OS-flag reconciliation:
;   1. Local files are NEVER locked, NEVER trigger metadata updates, NEVER flip OS flags.
;   2. Ancestor lock (`held`) ALWAYS overrides an externally cleared OS flag (`!has`):
;      want == true, zero metadata change, and when non-dataless & OS write succeeds,
;      post OS flag == true and marked' == true.
;   3. `can_write_meta == false` produces ZERO metadata updates (`own' == own`) and
;      reverts `marked'` to `base` whenever an external diff required a metadata write.
;   4. `dataless` early skip (`want && !has`) NEVER coincides with a pending `relock_req`.
;   5. When managed doc, writable meta, non-dataless, and OS write succeeds:
;      post OS flag == (own' || held) AND marked' == (own' || held).
(push 1)
(declare-const is_local Bool) (declare-const is_folder Bool)
(declare-const own Bool) (declare-const held Bool)
(declare-const base Bool) (declare-const has Bool)
(declare-const dataless Bool) (declare-const set_ok Bool) (declare-const can_write_meta Bool)

; lock_of(id).is_some() for any item (lock.rs:146-156): local files always false
(define-const effective_locked Bool (and (not is_local) (or own held)))

; Managed document check (lock.rs:367-426)
(define-const active_doc Bool (and (not is_local) (not is_folder)))
(define-const want Bool (ite active_doc (z3-lock-want own held base has) false))
(define-const relock_raw Bool (ite active_doc (z3-lock-relock-req own held base has) false))
(define-const dataless_skip Bool (and active_doc want (not has) dataless))
(define-const need_flag_write Bool (and active_doc (not dataless_skip) (not (= want has))))
(define-const flag_upd Bool (and need_flag_write set_ok))
(define-const os_flag1 Bool (ite flag_upd want has))
(define-const mid_marked Bool
  (ite (not active_doc) base
    (ite (or dataless_skip (and need_flag_write (not set_ok))) base want)))

(define-const meta_upd Bool (and relock_raw can_write_meta))
(define-const own1 Bool (ite meta_upd has own))
(define-const marked1 Bool
  (ite (and relock_raw (not can_write_meta)) base mid_marked))

(assert (or
  ; 1. Local file locked or touched
  (and is_local (or effective_locked meta_upd flag_upd (not (= own1 own)) (not (= marked1 base))))
  ; 2. Ancestor lock overridden by externally cleared OS flag
  (and active_doc held (not has)
       (or (not want) meta_upd (not (= own1 own))
           (and (not dataless) set_ok (or (not os_flag1) (not marked1)))))
  ; 3. Read-only metadata produces metadata update or fails to revert marked on deferred relock
  (and (not can_write_meta)
       (or meta_upd (not (= own1 own)) (and relock_raw (not (= marked1 base)))))
  ; 4. dataless skip leaves a dangling relock_raw
  (and dataless_skip relock_raw)
  ; 5. Healthy writable reconcile fails to align os_flag1 and marked1 with (own1 || held)
  (and active_doc can_write_meta (not dataless) set_ok
       (or (not (= os_flag1 (or own1 held)))
           (not (= marked1 (or own1 held)))))))
(echo "CHECK z3_fixed_lock_state_3way_reconcile_soundness EXPECT unsat")
(check-sat)
(pop 1)


; ============================================================================
; Z4: 21-Layer resolve_editor_escape_with_pro Priority Lattice & keep_md_preview
; ============================================================================
; Mirrors src/editor/view.rs:895-912, 2712-2846, 4721-4727, 5690-5789.
;
; Exact 21-layer action codes (1..21 = transient/pro/focus/preview, 22 = DismissDoc):
;    1 = CloseMenu              8 = CloseAiRewrite (PRO)    15 = ClearBlockSel
;    2 = HistoryEscape          9 = CloseMention            16 = ClearExtraCursors (PRO)
;    3 = CloseLightbox         10 = CloseSlashOrMenu        17 = VimNormal
;    4 = CloseBoardBlock       11 = CancelFormatPainter(PRO)18 = CancelComposing
;    5 = CloseTableBlock       12 = CloseFind               19 = CollapseSelection
;    6 = CancelCrop            13 = CloseCommentOverlay     20 = LeaveFocus
;    7 = CloseInlinePopup      14 = ClearCellSel            21 = HoldMarkdownPreview
;   22 = DismissDoc

; Exact base resolve_editor_escape (view.rs:5690-5731), codes 1..19 (19 = DismissDoc)
(define-fun z4-base-escape
  ((m_keys Bool) (h_prev Bool) (lbox Bool) (b_blk Bool) (t_blk Bool)
   (crop Bool) (in_pop Bool) (mention Bool) (slash Bool) (find_on Bool)
   (cmt Bool) (cell_s Bool) (blk_m Bool) (vim_on Bool) (vim_tr Bool)
   (comp Bool) (has_s Bool) (foc Bool) (md_p Bool)) Int
  (ite m_keys 1 (ite h_prev 2 (ite lbox 3 (ite b_blk 4 (ite t_blk 5
  (ite crop 6 (ite in_pop 7 (ite mention 8 (ite slash 9 (ite find_on 10
  (ite cmt 11 (ite cell_s 12 (ite blk_m 13
  (ite (and vim_on vim_tr) 14
  (ite (and (not vim_on) comp) 15
  (ite (and (not vim_on) has_s) 16
  (ite foc 17 (ite md_p 18 19)))))))))))))))))))

; Exact resolve_editor_escape_with_pro (view.rs:5740-5789), mapped to 1..22
(define-fun z4-pro-escape
  ((m_keys Bool) (h_prev Bool) (lbox Bool) (b_blk Bool) (t_blk Bool)
   (crop Bool) (in_pop Bool) (ai_rw Bool) (mention Bool) (slash Bool)
   (fmt_p Bool) (find_on Bool) (cmt Bool) (cell_s Bool) (blk_m Bool)
   (extra_c Bool) (vim_on Bool) (vim_tr Bool) (comp Bool) (has_s Bool)
   (foc Bool) (md_p Bool)) Int
  (let ((b (z4-base-escape m_keys h_prev lbox b_blk t_blk crop in_pop
                           mention slash find_on cmt cell_s blk_m
                           vim_on vim_tr comp has_s foc md_p)))
    (ite (and ai_rw (> b 7)) 8
      (ite (and fmt_p (> b 9)) 11
        (ite (and extra_c (>= b 14)) 16
          (ite (<= b 7) b
            (ite (<= b 9) (+ b 1)
              (ite (<= b 13) (+ b 2)
                (+ b 3)))))))))

; Direct 21-layer canonical priority order (for exact equivalence verification)
(define-fun z4-canonical-21
  ((m_keys Bool) (h_prev Bool) (lbox Bool) (b_blk Bool) (t_blk Bool)
   (crop Bool) (in_pop Bool) (ai_rw Bool) (mention Bool) (slash Bool)
   (fmt_p Bool) (find_on Bool) (cmt Bool) (cell_s Bool) (blk_m Bool)
   (extra_c Bool) (vim_on Bool) (vim_tr Bool) (comp Bool) (has_s Bool)
   (foc Bool) (md_p Bool)) Int
  (ite m_keys 1 (ite h_prev 2 (ite lbox 3 (ite b_blk 4 (ite t_blk 5
  (ite crop 6 (ite in_pop 7 (ite ai_rw 8 (ite mention 9 (ite slash 10
  (ite fmt_p 11 (ite find_on 12 (ite cmt 13 (ite cell_s 14 (ite blk_m 15
  (ite extra_c 16
  (ite (and vim_on vim_tr) 17
  (ite (and (not vim_on) comp) 18
  (ite (and (not vim_on) has_s) 19
  (ite foc 20 (ite md_p 21 22))))))))))))))))))))))

; 21-layer Lyapunov rank: count of active layers + doc_open (1 if not dismissed)
; Note physical coupling: md_held => !md_p (md_preview_escape_target returns None when already held).
(define-fun z4-rank
  ((m_keys Bool) (h_prev Bool) (lbox Bool) (b_blk Bool) (t_blk Bool)
   (crop Bool) (in_pop Bool) (ai_rw Bool) (mention Bool) (slash Bool)
   (fmt_p Bool) (find_on Bool) (cmt Bool) (cell_s Bool) (blk_m Bool)
   (extra_c Bool) (vim_on Bool) (vim_tr Bool) (comp Bool) (has_s Bool)
   (foc Bool) (md_p Bool) (doc_open Bool)) Int
  (+ (b2i m_keys) (b2i h_prev) (b2i lbox) (b2i b_blk) (b2i t_blk)
     (b2i crop) (b2i in_pop) (b2i ai_rw) (b2i mention) (b2i slash)
     (b2i fmt_p) (b2i find_on) (b2i cmt) (b2i cell_s) (b2i blk_m)
     (b2i extra_c)
     (b2i (and vim_on vim_tr))
     (b2i (and (not vim_on) comp))
     (b2i (and (not vim_on) has_s))
     (b2i foc) (b2i md_p) (b2i doc_open)))

; Z4.0: Reachability of all 3 Pro layers + held Markdown preview
(push 1)
(assert (= (z4-pro-escape false false false false false false false true  true  false false false false false false false false false false false false false) 8))
(assert (= (z4-pro-escape false false false false false false false false false false true  true  false false false false false false false false false false) 11))
(assert (= (z4-pro-escape false false false false false false false false false false false false false false false true  false false false true  false false) 16))
(echo "CHECK z4_reachability_21_layer_pro_escape_lattice EXPECT sat")
(check-sat)
(pop 1)

; Z4.1: Exact equivalence between resolve_editor_escape_with_pro and the canonical
;       21-layer strict priority order across ALL 2^22 combinations!
(push 1)
(declare-const m_keys Bool) (declare-const h_prev Bool) (declare-const lbox Bool)
(declare-const b_blk Bool)  (declare-const t_blk Bool)  (declare-const crop Bool)
(declare-const in_pop Bool) (declare-const ai_rw Bool)  (declare-const mention Bool)
(declare-const slash Bool)  (declare-const fmt_p Bool)  (declare-const find_on Bool)
(declare-const cmt Bool)    (declare-const cell_s Bool) (declare-const blk_m Bool)
(declare-const extra_c Bool)(declare-const vim_on Bool) (declare-const vim_tr Bool)
(declare-const comp Bool)   (declare-const has_s Bool)  (declare-const foc Bool)
(declare-const md_p Bool)

(define-const p Int (z4-pro-escape m_keys h_prev lbox b_blk t_blk crop in_pop ai_rw mention slash fmt_p find_on cmt cell_s blk_m extra_c vim_on vim_tr comp has_s foc md_p))
(define-const c Int (z4-canonical-21 m_keys h_prev lbox b_blk t_blk crop in_pop ai_rw mention slash fmt_p find_on cmt cell_s blk_m extra_c vim_on vim_tr comp has_s foc md_p))
(define-const any21 Bool
  (or m_keys h_prev lbox b_blk t_blk crop in_pop ai_rw mention slash fmt_p find_on
      cmt cell_s blk_m extra_c (and vim_on vim_tr) (and (not vim_on) comp)
      (and (not vim_on) has_s) foc md_p))

(assert (or
  (not (= p c))
  (and any21 (= p 22))
  (and (not any21) (not (= p 22)))))
(echo "CHECK z4_priority_lattice_exact_21_layers EXPECT unsat")
(check-sat)
(pop 1)

; Z4.2: Negative control — pre-fix ClearExtraCursors (view.rs:2734-2739) calls
;       self.changed() -> ScrollIntent::RevealCaret -> drops md_preview_hold = None!
;       When caret is in a previewable Markdown code block with keep_md_preview = true,
;       dropping md_preview_hold re-exposes md_code_previewable = true, breaking BOTH
;       keep_md_preview invariance AND strict Lyapunov rank decrease (r1 == r0)!
(push 1)
(declare-const extra_c0 Bool) (declare-const md_held0 Bool) (declare-const md_block_elig Bool)
(assert extra_c0) (assert md_held0) (assert md_block_elig)
(define-const md_p0 Bool (and md_block_elig (not md_held0))) ; false while held
(define-const step Int (z4-pro-escape false false false false false false false false false false false false false false false extra_c0 false false false false false md_p0))
(assert (= step 16)) ; ClearExtraCursors fires
; Buggy RevealCaret clears md_held -> false, re-exposing md_p1 = true!
(define-const extra_c1 Bool false)
(define-const md_held1 Bool false)
(define-const md_p1 Bool (and md_block_elig (not md_held1)))
(define-const r0 Int (z4-rank false false false false false false false false false false false false false false false extra_c0 false false false false false md_p0 true))
(define-const r1 Int (z4-rank false false false false false false false false false false false false false false false extra_c1 false false false false false md_p1 true))
(assert (and md_held0 (not md_held1) (>= r1 r0)))
(echo "CHECK z4_negative_control_buggy_clear_extra_cursors_drops_md_preview EXPECT sat")
(check-sat)
(pop 1)

; Z4.3: Universal soundness — fixed 21-layer Escape transition (ClearExtraCursors
;       uses PreserveViewport when keep_md_preview is true) guarantees:
;       1. Strict Lyapunov rank decrease (0 <= r1 < r0 <= 22) for EVERY active state.
;       2. keep_md_preview invariance (md_held0 => md_held1) across ALL 21 non-dismissal layers!
(push 1)
(declare-const m_keys Bool) (declare-const h_prev Bool) (declare-const lbox Bool)
(declare-const b_blk Bool)  (declare-const t_blk Bool)  (declare-const crop Bool)
(declare-const in_pop Bool) (declare-const ai_rw Bool)  (declare-const mention Bool)
(declare-const slash Bool)  (declare-const fmt_p Bool)  (declare-const find_on Bool)
(declare-const cmt Bool)    (declare-const cell_s Bool) (declare-const blk_m Bool)
(declare-const extra_c Bool)(declare-const vim_on Bool) (declare-const vim_tr Bool)
(declare-const comp Bool)   (declare-const has_s Bool)  (declare-const foc Bool)
(declare-const md_held0 Bool) (declare-const md_block_elig Bool)

; Physical coupling: md_held0 => md_block_elig, and md_p0 <=> (md_block_elig && !md_held0)
(assert (=> md_held0 md_block_elig))
(define-const md_p0 Bool (and md_block_elig (not md_held0)))

; By z4_priority_lattice_exact_21_layers, z4-pro-escape == z4-canonical-21 universally;
; binding act to z4-canonical-21 avoids redundant LIA splitting on intermediate base codes.
(declare-const act Int)
(assert (= act
  (z4-canonical-21 m_keys h_prev lbox b_blk t_blk crop in_pop ai_rw mention slash fmt_p
                   find_on cmt cell_s blk_m extra_c vim_on vim_tr comp has_s foc md_p0)))

; Fixed transition: clears the active layer selected by `act`;
; ScrollIntent is PreserveViewport whenever (md_held0 || act == 21) — NEVER drops md_held0!
(define-const m_keys1 Bool  (and m_keys  (not (= act 1))))
(define-const h_prev1 Bool  (and h_prev  (not (= act 2))))
(define-const lbox1 Bool    (and lbox    (not (= act 3))))
(define-const b_blk1 Bool   (and b_blk   (not (= act 4))))
(define-const t_blk1 Bool   (and t_blk   (not (= act 5))))
(define-const crop1 Bool    (and crop    (not (= act 6))))
(define-const in_pop1 Bool  (and in_pop  (not (= act 7))))
(define-const ai_rw1 Bool   (and ai_rw   (not (= act 8))))
(define-const mention1 Bool (and mention (not (= act 9))))
(define-const slash1 Bool   (and slash   (not (= act 10))))
(define-const fmt_p1 Bool   (and fmt_p   (not (= act 11))))
(define-const find1 Bool    (and find_on (not (= act 12))))
(define-const cmt1 Bool     (and cmt     (not (= act 13))))
(define-const cell_s1 Bool  (and cell_s  (not (= act 14))))
(define-const blk_m1 Bool   (and blk_m   (not (= act 15))))
(define-const extra_c1 Bool (and extra_c (not (= act 16))))
(define-const vim_tr1 Bool  (and vim_tr  (not (= act 17))))
(define-const comp1 Bool    (and comp    (not (= act 18))))
(define-const has_s1 Bool   (and has_s   (not (= act 19))))
(define-const foc1 Bool     (and foc     (not (= act 20))))
(define-const doc_open1 Bool (not (= act 22)))
(define-const md_held1 Bool (ite (= act 21) true (ite (= act 22) false md_held0)))
(define-const md_p1 Bool    (and doc_open1 md_block_elig (not md_held1)))

; Exact per-layer delta: every single layer stays <= before, and strictly 1 layer drops 1->0!
(define-fun z4-d ((b0 Bool) (b1 Bool)) Int
  (ite (and b0 (not b1)) (- 1) (ite (and (not b0) b1) 1 0)))
(define-const rank_delta Int
  (+ (z4-d m_keys  m_keys1)  (z4-d h_prev  h_prev1)  (z4-d lbox    lbox1)
     (z4-d b_blk   b_blk1)   (z4-d t_blk   t_blk1)   (z4-d crop    crop1)
     (z4-d in_pop  in_pop1)  (z4-d ai_rw   ai_rw1)   (z4-d mention mention1)
     (z4-d slash   slash1)   (z4-d fmt_p   fmt_p1)   (z4-d find_on find1)
     (z4-d cmt     cmt1)     (z4-d cell_s  cell_s1)  (z4-d blk_m   blk_m1)
     (z4-d extra_c extra_c1)
     (z4-d (and vim_on vim_tr)        (and vim_on vim_tr1))
     (z4-d (and (not vim_on) comp)    (and (not vim_on) comp1))
     (z4-d (and (not vim_on) has_s)   (and (not vim_on) has_s1))
     (z4-d foc     foc1)     (z4-d md_p0   md_p1)    (z4-d true    doc_open1)))

(assert (or
  (not (= rank_delta (- 1)))
  (and (not (= act 22)) md_held0 (not md_held1))))
(echo "CHECK z4_fixed_21_layer_strict_lyapunov_and_keep_md_preview EXPECT unsat")
(check-sat)
(pop 1)


; ============================================================================
; Z5: 3-Hop Autosave CAS, SaveJob Drop Refcount & Progressive append_loaded
; ============================================================================
; Part A mirrors src/autosave.rs:123-196 + src/app.rs:3732-3815.
;   outcome: 0 = Wrote, 1 = Same, 2 = Again, 3 = Failed.
; Part B mirrors crates/core/src/store/save_job.rs:173-286.
; Part C mirrors src/app.rs:3840-3895 + crates/core/src/editor/core.rs:954-982.

(define-fun z5-autosave-clean
  ((job_id Int) (job_ed Int) (g0 Int) (ready_ok Bool) (outcome Int)
   (cur_id Int) (cur_ed Int) (cur_gen Int)) Bool
  (and (= cur_id job_id)
       (= cur_ed job_ed)
       (= cur_gen g0)
       ready_ok
       (or (= outcome 0) (= outcome 1))))

; Z5.A0: Reachability of clean commit and dirty-preserved concurrent edit
(push 1)
(assert (z5-autosave-clean 1 10 42 true 0 1 10 42))
(assert (not (z5-autosave-clean 1 10 42 true 0 1 10 43)))
(echo "CHECK z5_reachability_autosave_3hop_cas EXPECT sat")
(check-sat)
(pop 1)

; Z5.A1: Negative control — clearing unsaved without checking generation CAS (cur_gen == g0)
;        or without checking (Wrote || Same) silently drops concurrent user edits!
(push 1)
(declare-const job_id Int) (declare-const job_ed Int) (declare-const g0 Int) (declare-const cur_gen Int)
(assert (> cur_gen g0)) ; user typed while background hop was running
(define-const buggy_clean Bool (and (= job_id job_id) (= job_ed job_ed))) ; missing gen == g0!
(assert (and buggy_clean (> cur_gen g0)))
(echo "CHECK z5_negative_control_buggy_autosave_missing_gen_cas_loses_edits EXPECT sat")
(check-sat)
(pop 1)

; Z5.A2: Universal soundness of 3-hop Autosave generation CAS:
;        mark_clean <=> (here && cur_gen == g0 && ready_ok && (Wrote || Same))
;        Never clears unsaved on: concurrent edit (cur_gen > g0), doc/editor switch (!here),
;        not-ready (!ready_ok), conflict (Again=2), or IO error (Failed=3)!
(push 1)
(declare-const job_id Int) (declare-const job_ed Int) (declare-const g0 Int)
(declare-const ready_ok Bool) (declare-const outcome Int)
(declare-const cur_id Int) (declare-const cur_ed Int) (declare-const cur_gen Int)
(assert (and (<= 0 outcome) (<= outcome 3)))
(assert (>= cur_gen g0)) ; generation is monotonic on the same editor

(define-const here Bool (and (= cur_id job_id) (= cur_ed job_ed)))
(define-const clean Bool (z5-autosave-clean job_id job_ed g0 ready_ok outcome cur_id cur_ed cur_gen))
(define-const unsaved1 Bool (ite clean false true)) ; started unsaved

(assert (or
  (and (not here) (not unsaved1))
  (and (> cur_gen g0) (not unsaved1))
  (and (not ready_ok) (not unsaved1))
  (and (or (= outcome 2) (= outcome 3)) (not unsaved1))
  (and here (= cur_gen g0) ready_ok (or (= outcome 0) (= outcome 1)) unsaved1)))
(echo "CHECK z5_fixed_autosave_3hop_cas_soundness EXPECT unsat")
(check-sat)
(pop 1)

; Part B: SaveJob RAII Drop Refcount Conservation
; State: saving >= 0 (Store.saving[id]), live_armed >= 0 (live SaveJob/Written with armed guard)
; Transition op:
;   0 = Create (save_job):       saving' = saving + 1, live' = live + 1
;   1 = ReadyFail (disarm+dec):  saving' = saving - 1, live' = live - 1 (requires live >= 1)
;   2 = DropDisarmed (post-1):   saving' = saving,     live' = live
;   3 = Run (SaveJob->Written):  saving' = saving,     live' = live     (transfers armed guard)
;   4 = SaveDone (disarm+dec):   saving' = saving - 1, live' = live - 1 (requires live >= 1)
;   5 = DropArmed (panic/cancel):saving' = saving - 1, live' = live - 1 (requires live >= 1)

; Z5.B0: Reachability of create -> cancel/drop -> saving returns to 0
(push 1)
(declare-const s0 Int) (declare-const l0 Int)
(assert (= s0 0)) (assert (= l0 0))
(define-const s1 Int (+ s0 1)) (define-const l1 Int (+ l0 1))
(define-const s2 Int (- s1 1)) (define-const l2 Int (- l1 1))
(assert (and (= s2 0) (= l2 0)))
(echo "CHECK z5_reachability_save_job_raii_lifecycle EXPECT sat")
(check-sat)
(pop 1)

; Z5.B1: Negative control — without RAII Drop on SaveJob/Written (current save_job.rs),
;        dropping a cancelled/panicked task leaves live == 0 with saving > 0 (permanent leak)!
(push 1)
(declare-const saving0 Int) (declare-const live0 Int)
(assert (= saving0 live0)) (assert (= live0 1))
; Buggy drop without RAII Drop impl: live drops to 0, saving stays 1!
(define-const saving1 Int saving0)
(define-const live1 Int (- live0 1))
(assert (and (= live1 0) (> saving1 0)))
(echo "CHECK z5_negative_control_buggy_dropped_save_job_leaks_saving EXPECT sat")
(check-sat)
(pop 1)

; Z5.B2: Universal inductive soundness of RAII Drop refcount conservation:
;        Invariant (saving == live && saving >= 0) holds across ALL 6 transitions;
;        saving NEVER underflows and (live == 0 => saving == 0)!
(push 1)
(declare-const s0 Int) (declare-const l0 Int)
(declare-const s1 Int) (declare-const l1 Int)
(declare-const op Int)
(assert (and (<= 0 op) (<= op 5)))
(assert (and (= s0 l0) (>= s0 0)))
(assert (=> (or (= op 1) (= op 3) (= op 4) (= op 5)) (>= l0 1)))

(assert (=> (= op 0) (and (= s1 (+ s0 1)) (= l1 (+ l0 1)))))
(assert (=> (= op 1) (and (= s1 (- s0 1)) (= l1 (- l0 1)))))
(assert (=> (= op 2) (and (= s1 s0)       (= l1 l0))))
(assert (=> (= op 3) (and (= s1 s0)       (= l1 l0))))
(assert (=> (= op 4) (and (= s1 (- s0 1)) (= l1 (- l0 1)))))
(assert (=> (= op 5) (and (= s1 (- s0 1)) (= l1 (- l0 1)))))

(assert (or
  (< s1 0)
  (not (= s1 l1))
  (and (= l1 0) (not (= s1 0)))))
(echo "CHECK z5_fixed_save_job_drop_refcount_conservation EXPECT unsat")
(check-sat)
(pop 1)

; Part C: Progressive Markdown append_loaded Epoch Idempotence
; State: cur_epoch, applied (Bool: tail already landed for cur_epoch), len (block count)
(define-fun z5-append-fixed-len
  ((cur_ep Int) (applied Bool) (len Int) (deliv_ep Int) (tail Int)) Int
  (ite (and (= deliv_ep cur_ep) (not applied)) (+ len tail) len))

(define-fun z5-append-fixed-applied
  ((cur_ep Int) (applied Bool) (deliv_ep Int)) Bool
  (or applied (= deliv_ep cur_ep)))

; Z5.C0: Reachability of progressive open + tail delivery
(push 1)
(declare-const first_b Int) (declare-const tail_b Int) (declare-const ep Int)
(assert (= first_b 50)) (assert (= tail_b 400)) (assert (= ep 7))
(assert (= (z5-append-fixed-len ep false first_b ep tail_b) 450))
(echo "CHECK z5_reachability_progressive_md_append_loaded EXPECT sat")
(check-sat)
(pop 1)

; Z5.C1: Negative control — unguarded append_loaded (no epoch/applied idempotence)
;        doubles the tail when delivered twice!
(push 1)
(declare-const first_b Int) (declare-const tail_b Int) (declare-const user_b Int)
(assert (>= first_b 1)) (assert (> tail_b 0)) (assert (>= user_b 0))
(define-const len0 Int (+ first_b user_b))
(define-const buggy_len1 Int (+ len0 tail_b))
(define-const buggy_len2 Int (+ buggy_len1 tail_b))
(assert (not (= buggy_len2 (+ len0 tail_b))))
(echo "CHECK z5_negative_control_buggy_duplicate_append_doubles_tail EXPECT sat")
(check-sat)
(pop 1)

; Z5.C2: Universal idempotence & stale-epoch immunity:
;        For ANY unbounded first_b >= 1, user_b >= 0, tail_b >= 0, and ANY two
;        deliveries (deliv1_ep, deliv1_tail) then (deliv2_ep, deliv2_tail):
;        - Duplicate delivery of cur_ep NEVER doubles the tail (len2 == len0 + tail_b).
;        - Stale delivery (deliv_ep != cur_ep) NEVER mutates len or applied!
(push 1)
(declare-const cur_ep Int) (declare-const d1_ep Int) (declare-const d2_ep Int)
(declare-const first_b Int) (declare-const user_b Int) (declare-const tail_b Int) (declare-const stale_tail Int)
(assert (>= first_b 1)) (assert (>= user_b 0)) (assert (>= tail_b 0)) (assert (>= stale_tail 0))
(define-const len0 Int (+ first_b user_b))

; Duplicate same-epoch delivery
(define-const len1_dup Int (z5-append-fixed-len cur_ep false len0 cur_ep tail_b))
(define-const app1_dup Bool (z5-append-fixed-applied cur_ep false cur_ep))
(define-const len2_dup Int (z5-append-fixed-len cur_ep app1_dup len1_dup cur_ep tail_b))

; Stale-epoch delivery followed by matching-epoch delivery
(assert (not (= d1_ep cur_ep)))
(define-const len1_st Int (z5-append-fixed-len cur_ep false len0 d1_ep stale_tail))
(define-const app1_st Bool (z5-append-fixed-applied cur_ep false d1_ep))
(define-const len2_st Int (z5-append-fixed-len cur_ep app1_st len1_st cur_ep tail_b))
(define-const app2_st Bool (z5-append-fixed-applied cur_ep app1_st cur_ep))
; Followed by another stale delivery after matching epoch
(assert (not (= d2_ep cur_ep)))
(define-const len3_st Int (z5-append-fixed-len cur_ep app2_st len2_st d2_ep stale_tail))

(assert (or
  (not (= len1_dup (+ len0 tail_b)))
  (not (= len2_dup (+ len0 tail_b)))
  (not (= len1_st len0))
  app1_st
  (not (= len2_st (+ len0 tail_b)))
  (not (= len3_st (+ len0 tail_b)))))
(echo "CHECK z5_fixed_append_loaded_epoch_idempotence EXPECT unsat")
(check-sat)
(pop 1)


; ============================================================================
; Z6: Store Active index vs trash Partition Disjointness
; ============================================================================
; Mirrors crates/core/src/store.rs:4236-4444 (restore, untrash, trash, purge).
; Partition invariant holds BOTH in memory AND on disk:
;   ∀ k. ¬(mem_idx[k] ∧ mem_tr[k]) ∧ ¬(disk_idx[k] ∧ disk_tr[k])

(define-fun z6-disjoint ((idx (Array Int Bool)) (tr (Array Int Bool))) Bool
  (forall ((k Int)) (not (and (select idx k) (select tr k)))))

; Z6.0: Reachability of create -> trash -> restore -> purge lifecycle from empty Store
(push 1)
(declare-const empty_set (Array Int Bool))
(assert (forall ((x Int)) (not (select empty_set x))))
(define-const idx0 (Array Int Bool) empty_set)
(define-const tr0  (Array Int Bool) empty_set)
(declare-const k Int)
(assert (z6-disjoint idx0 tr0))
(assert (not (select idx0 k))) (assert (not (select tr0 k)))
(define-const idx1 (Array Int Bool) (store idx0 k true))
(define-const idx2 (Array Int Bool) (store idx1 k false))
(define-const tr2  (Array Int Bool) (store tr0 k true))
(define-const idx3 (Array Int Bool) (store idx2 k true))
(define-const tr3  (Array Int Bool) (store tr2 k false))
(define-const tr4  (Array Int Bool) (store tr2 k false))
(assert (and (z6-disjoint idx1 tr0) (z6-disjoint idx2 tr2) (z6-disjoint idx3 tr3) (z6-disjoint idx2 tr4)))
(echo "CHECK z6_reachability_store_partition_lifecycle EXPECT sat")
(check-sat)
(pop 1)

; Z6.1: Negative control — pre-fix Store::restore loop (store.rs:4276-4284):
;       restoring group [k1, k2] calls untrash(k1) (which calls save_index()
;       without save_trash()), then untrash(k2) fails with `?`, skipping save_trash()!
;       Result: k1 ∈ dom(disk_idx) ∩ dom(disk_tr) — disk partition broken!
(push 1)
(declare-const empty_set (Array Int Bool))
(assert (forall ((x Int)) (not (select empty_set x))))
(declare-const k1 Int) (declare-const k2 Int)
(assert (not (= k1 k2)))
(define-const disk_idx0 (Array Int Bool) empty_set)
(define-const disk_tr0  (Array Int Bool) (store (store empty_set k1 true) k2 true))
(assert (z6-disjoint disk_idx0 disk_tr0))
(assert (select disk_tr0 k1)) (assert (select disk_tr0 k2))
; k1 succeeds: save_index writes k1 to disk_idx, save_trash is deferred until loop end
(define-const disk_idx1 (Array Int Bool) (store disk_idx0 k1 true))
; k2 fails via `?` -> returns early BEFORE save_trash(), so disk_tr remains disk_tr0!
(define-const disk_tr1 (Array Int Bool) disk_tr0)
(assert (and (select disk_idx1 k1) (select disk_tr1 k1)))
(assert (not (z6-disjoint disk_idx1 disk_tr1)))
(echo "CHECK z6_negative_control_partial_failure_restore_breaks_disk_disjointness EXPECT sat")
(check-sat)
(pop 1)

; Z6.2: Negative control — pre-fix Store::untrash (store.rs:4370-4388):
;       rebind_moved_crypto fails via `?` AFTER index.insert(k) and BEFORE trash.remove(k),
;       leaving k ∈ dom(mem_idx) ∩ dom(mem_tr)!
(push 1)
(declare-const empty_set (Array Int Bool))
(assert (forall ((x Int)) (not (select empty_set x))))
(declare-const k Int)
(define-const mem_idx0 (Array Int Bool) empty_set)
(define-const mem_tr0  (Array Int Bool) (store empty_set k true))
(assert (z6-disjoint mem_idx0 mem_tr0))
(assert (select mem_tr0 k))
; Buggy ordering: index.insert(k) before fallible rebind, then early return before trash.remove(k)
(define-const mem_idx_bug (Array Int Bool) (store mem_idx0 k true))
(define-const mem_tr_bug (Array Int Bool) mem_tr0)
(assert (not (z6-disjoint mem_idx_bug mem_tr_bug)))
(echo "CHECK z6_negative_control_untrash_error_breaks_mem_disjointness EXPECT sat")
(check-sat)
(pop 1)

; Z6.3: Universal inductive soundness — fixed atomic/lockstep operations:
;   op=0: create(k) when !mem_idx[k] && !mem_tr[k] -> inserts k into idx (mem & disk)
;   op=1: trash(k)  when mem_idx[k]                -> moves k from idx to tr (lockstep mem & disk)
;   op=2: restore_item(k, ok) (idempotent untrash: if k already in idx, clears tr only;
;         if !ok, rolls back / leaves both untouched; if ok, moves k from tr to idx AND
;         persists save_index + save_trash in lockstep — even when a subsequent item fails!)
;   op=3: purge(k)  when mem_tr[k]                 -> removes k from tr (lockstep mem & disk)
(push 1)
(declare-const m_idx0 (Array Int Bool)) (declare-const m_tr0 (Array Int Bool))
(declare-const d_idx0 (Array Int Bool)) (declare-const d_tr0 (Array Int Bool))
(declare-const k Int) (declare-const op Int) (declare-const step_ok Bool)

(assert (z6-disjoint m_idx0 m_tr0))
(assert (z6-disjoint d_idx0 d_tr0))
(assert (forall ((x Int)) (= (select m_idx0 x) (select d_idx0 x))))
(assert (forall ((x Int)) (= (select m_tr0 x)  (select d_tr0 x))))
(assert (and (<= 0 op) (<= op 3)))

(declare-const m_idx1 (Array Int Bool)) (declare-const m_tr1 (Array Int Bool))
(declare-const d_idx1 (Array Int Bool)) (declare-const d_tr1 (Array Int Bool))

; op=0: create(k)
(assert (=> (= op 0)
  (ite (and (not (select m_idx0 k)) (not (select m_tr0 k)) step_ok)
    (and (= m_idx1 (store m_idx0 k true)) (= m_tr1 m_tr0)
         (= d_idx1 (store d_idx0 k true)) (= d_tr1 d_tr0))
    (and (= m_idx1 m_idx0) (= m_tr1 m_tr0) (= d_idx1 d_idx0) (= d_tr1 d_tr0)))))

; op=1: trash(k)
(assert (=> (= op 1)
  (ite (and (select m_idx0 k) step_ok)
    (and (= m_idx1 (store m_idx0 k false)) (= m_tr1 (store m_tr0 k true))
         (= d_idx1 (store d_idx0 k false)) (= d_tr1 (store d_tr0 k true)))
    (and (= m_idx1 m_idx0) (= m_tr1 m_tr0) (= d_idx1 d_idx0) (= d_tr1 d_tr0)))))

; op=2: fixed lockstep & idempotent untrash(k) inside restore loop
(assert (=> (= op 2)
  (ite (and (select m_tr0 k) (not (select m_idx0 k)) step_ok)
    ; Fallible file/crypto steps succeeded -> commit idx+tr together AND lockstep save both!
    (and (= m_idx1 (store m_idx0 k true)) (= m_tr1 (store m_tr0 k false))
         (= d_idx1 (store d_idx0 k true)) (= d_tr1 (store d_tr0 k false)))
    ; Either step failed (rolled back cleanly) or already restored (idempotent no-op)
    (and (= m_idx1 m_idx0) (= m_tr1 m_tr0) (= d_idx1 d_idx0) (= d_tr1 d_tr0)))))

; op=3: purge(k)
(assert (=> (= op 3)
  (ite (and (select m_tr0 k) step_ok)
    (and (= m_idx1 m_idx0) (= m_tr1 (store m_tr0 k false))
         (= d_idx1 d_idx0) (= d_tr1 (store d_tr0 k false)))
    (and (= m_idx1 m_idx0) (= m_tr1 m_tr0) (= d_idx1 d_idx0) (= d_tr1 d_tr0)))))

(declare-const x_chk Int)
(assert (or
  (not (z6-disjoint m_idx1 m_tr1))
  (not (z6-disjoint d_idx1 d_tr1))
  (not (= (select m_idx1 x_chk) (select d_idx1 x_chk)))
  (not (= (select m_tr1 x_chk)  (select d_tr1 x_chk)))))
(echo "CHECK z6_fixed_lockstep_restore_and_idempotent_untrash_disjoint EXPECT unsat")
(check-sat)
(pop 1)


; ============================================================================
; Z7: Relational table::Doc Bidirectional Link Symmetry & opts.single Cardinality
; ============================================================================
; Mirrors crates/core/src/table/actions.rs (add_records, set_cells, remove_records,
; duplicate_records, paste) and undo.
;
; Unbounded model over two linked tables (T1, f1) <-> (T2, f2):
;   alive1(r1), alive2(r2) : Bool
;   L1(r1, r2) : Bool  (r2 in r1[f1])
;   L2(r2, r1) : Bool  (r1 in r2[f2])
;   single1, single2 : Bool (f1.opts.single, f2.opts.single)
;
; Relational invariant:
;   1. Well-formed: L1(r1,r2) => alive1(r1) && alive2(r2); L2(r2,r1) => alive2(r2) && alive1(r1)
;   2. Symmetry:    L1(r1,r2) <=> L2(r2,r1)
;   3. Cardinality: single1 => (L1(r1,x) && L1(r1,y) => x == y)
;                   single2 => (L2(r2,x) && L2(r2,y) => x == y)

; Z7.0: Reachability of valid bidirectional link state with opts.single
(push 1)
(define-fun alive1 ((a Int)) Bool (= a 1))
(define-fun alive2 ((b Int)) Bool (= b 10))
(define-fun L1 ((a Int) (b Int)) Bool (and (= a 1) (= b 10)))
(define-fun L2 ((b Int) (a Int)) Bool (and (= b 10) (= a 1)))
(define-const single1 Bool true) (define-const single2 Bool true)
(assert (forall ((r1 Int) (r2 Int)) (=> (L1 r1 r2) (and (alive1 r1) (alive2 r2)))))
(assert (forall ((r2 Int) (r1 Int)) (=> (L2 r2 r1) (and (alive2 r2) (alive1 r1)))))
(assert (forall ((r1 Int) (r2 Int)) (= (L1 r1 r2) (L2 r2 r1))))
(assert (=> single1 (forall ((r1 Int) (x Int) (y Int)) (=> (and (L1 r1 x) (L1 r1 y)) (= x y)))))
(assert (=> single2 (forall ((r2 Int) (x Int) (y Int)) (=> (and (L2 r2 x) (L2 r2 y)) (= x y)))))
(assert (L1 1 10)) (assert (not (L1 1 20))) (assert (L2 10 1))
(echo "CHECK z7_reachability_bidirectional_links_and_single_cardinality EXPECT sat")
(check-sat)
(pop 1)

; Z7.1: Negative control — pre-fix duplicate_records (actions.rs:64-82) and paste
;       new rows (actions.rs:384-393) insert L1 links WITHOUT mirroring into L2!
(push 1)
(define-const r_src Int 1) (define-const r_dup Int 2) (define-const r2 Int 10)
(define-fun alive1 ((a Int)) Bool (= a r_src))
(define-fun alive2 ((b Int)) Bool (= b r2))
(define-fun L1 ((a Int) (b Int)) Bool (and (= a r_src) (= b r2)))
(define-fun L2 ((b Int) (a Int)) Bool (and (= b r2) (= a r_src)))
(assert (forall ((a Int) (b Int)) (= (L1 a b) (L2 b a))))
(assert (alive1 r_src)) (assert (not (alive1 r_dup))) (assert (alive2 r2))
(assert (L1 r_src r2))
; Buggy duplicate_records: copies L1(r_src, _) to L1'(r_dup, _), leaves L2 unchanged!
(define-fun L1-bug ((a Int) (b Int)) Bool (ite (= a r_dup) (L1 r_src b) (L1 a b)))
(define-fun L2-bug ((b Int) (a Int)) Bool (L2 b a))
; Symmetry broken at (r_dup, r2): r2 in r_dup[f1], but r_dup NOT in r2[f2]!
(assert (and (L1-bug r_dup r2) (not (L2-bug r2 r_dup))))
(echo "CHECK z7_negative_control_buggy_duplicate_and_paste_unmirrored EXPECT sat")
(check-sat)
(pop 1)

; Z7.2: Negative control — pre-fix mirror push (actions.rs:55, 186) pushes r1_b into
;       r2[f2] without enforcing f2.opts.single, overflowing |r2[f2]| to 2 > 1!
(push 1)
(define-const r1_a Int 1) (define-const r1_b Int 2) (define-const r2 Int 10)
(define-fun alive1 ((a Int)) Bool (or (= a r1_a) (= a r1_b)))
(define-fun alive2 ((b Int)) Bool (= b r2))
(define-fun L1 ((a Int) (b Int)) Bool (and (= a r1_a) (= b r2)))
(define-fun L2 ((b Int) (a Int)) Bool (and (= b r2) (= a r1_a)))
(assert (not (= r1_a r1_b)))
(assert (alive1 r1_a)) (assert (alive1 r1_b)) (assert (alive2 r2))
(assert (forall ((a Int) (b Int)) (= (L1 a b) (L2 b a))))
; Pre-state: r2[f2] = {r1_a} (valid single2)
(assert (L1 r1_a r2)) (assert (not (L1 r1_b r2)))
; Buggy set_cells(r1_b, f1, {r2}) mirrors by pushing r1_b onto r2[f2] without evicting r1_a:
(define-fun L2-bug ((b Int) (a Int)) Bool
  (ite (and (= b r2) (= a r1_b)) true (L2 b a)))
; Cardinality single2 violated: both r1_a and r1_b are in L2'(r2)!
(assert (and (L2-bug r2 r1_a) (L2-bug r2 r1_b) (not (= r1_a r1_b))))
(echo "CHECK z7_negative_control_buggy_backlink_single_overflow EXPECT sat")
(check-sat)
(pop 1)

; Z7.3: Universal inductive soundness of FIXED Add & Set transitions:
;       Clamps target set T on single1, filters to alive2, mirrors into L2, AND
;       when single2 is true, atomically evicts any previous holder r_old != r_act
;       from BOTH L2(r2, r_old) and L1(r_old, r2)!
(push 1)
(declare-fun alive1 (Int) Bool) (declare-fun alive2 (Int) Bool)
(declare-fun L1 (Int Int) Bool) (declare-fun L2 (Int Int) Bool)
(declare-const single1 Bool) (declare-const single2 Bool)
; Pre-state relational invariant
(assert (forall ((a Int) (b Int)) (=> (L1 a b) (and (alive1 a) (alive2 b)))))
(assert (forall ((b Int) (a Int)) (=> (L2 b a) (and (alive2 b) (alive1 a)))))
(assert (forall ((a Int) (b Int)) (= (L1 a b) (L2 b a))))
(assert (=> single1 (forall ((a Int) (x Int) (y Int)) (=> (and (L1 a x) (L1 a y)) (= x y)))))
(assert (=> single2 (forall ((b Int) (x Int) (y Int)) (=> (and (L2 b x) (L2 b y)) (= x y)))))

; Action: is_add=true models Add(r_act fresh), is_add=false models Set(r_act alive)
(declare-const is_add Bool)
(declare-const r_act Int)
(declare-fun T (Int) Bool) ; clamped target set for r_act[f1]
(assert (ite is_add (not (alive1 r_act)) (alive1 r_act)))
; Target sanitization: only alive2 targets, and at most one target if single1
(assert (forall ((b Int)) (=> (T b) (alive2 b))))
(assert (=> single1 (forall ((x Int) (y Int)) (=> (and (T x) (T y)) (= x y)))))

(define-fun alive1-next ((a Int)) Bool (or (alive1 a) (and is_add (= a r_act))))
; Fixed L1': for r_act set to T(b); for other r1 != r_act, evict b if single2 && T(b)!
(define-fun L1-next ((a Int) (b Int)) Bool
  (ite (= a r_act)
       (T b)
       (ite (and single2 (T b)) false (L1 a b))))
; Fixed L2': for b with T(b), set to {r_act} if single2 else L2(b,_) U {r_act};
;            for b with !T(b), remove r_act!
(define-fun L2-next ((b Int) (a Int)) Bool
  (ite (T b)
       (ite single2 (= a r_act) (or (= a r_act) (L2 b a)))
       (and (not (= a r_act)) (L2 b a))))

(declare-const a1 Int) (declare-const b1 Int) (declare-const x1 Int) (declare-const y1 Int)
(assert (or
  ; Well-formedness broken
  (and (L1-next a1 b1) (not (and (alive1-next a1) (alive2 b1))))
  (and (L2-next b1 a1) (not (and (alive2 b1) (alive1-next a1))))
  ; Symmetry broken
  (not (= (L1-next a1 b1) (L2-next b1 a1)))
  ; single1 broken
  (and single1 (L1-next a1 x1) (L1-next a1 y1) (not (= x1 y1)))
  ; single2 broken
  (and single2 (L2-next b1 x1) (L2-next b1 y1) (not (= x1 y1)))))
(echo "CHECK z7_fixed_add_and_set_preserve_symmetry_and_single EXPECT unsat")
(check-sat)
(pop 1)

; Z7.4: Universal inductive soundness of FIXED Remove, Duplicate, Paste & Undo:
;   - Remove(r_del): kills r_del, strips L1(r_del, _) AND strips L2(_, r_del).
;   - Duplicate(r_src -> r_dup): copies L1(r_src, b) iff !single2 (preserving r_src's
;     exclusive single2 ownership) and mirrors into L2(b, r_dup).
;   - Paste(r_new, T): identical clamped + mirrored + single2-evicting rule as Add.
;   - Undo(Remove): restores r_del AND its exact recorded pre-remove links (when no
;     intervening op ran, since undo stack pops LIFO!).
(push 1)
(declare-fun alive1 (Int) Bool) (declare-fun alive2 (Int) Bool)
(declare-fun L1 (Int Int) Bool) (declare-fun L2 (Int Int) Bool)
(declare-const single1 Bool) (declare-const single2 Bool)
(assert (forall ((a Int) (b Int)) (=> (L1 a b) (and (alive1 a) (alive2 b)))))
(assert (forall ((b Int) (a Int)) (=> (L2 b a) (and (alive2 b) (alive1 a)))))
(assert (forall ((a Int) (b Int)) (= (L1 a b) (L2 b a))))
(assert (=> single1 (forall ((a Int) (x Int) (y Int)) (=> (and (L1 a x) (L1 a y)) (= x y)))))
(assert (=> single2 (forall ((b Int) (x Int) (y Int)) (=> (and (L2 b x) (L2 b y)) (= x y)))))

; Mode selector: 0 = Remove, 1 = Duplicate, 2 = Paste(new row), 3 = Remove->Undo roundtrip
(declare-const mode Int)
(assert (and (<= 0 mode) (<= mode 3)))

(declare-const r_del Int) (assert (alive1 r_del))
(declare-const r_src Int) (declare-const r_dup Int)
(assert (alive1 r_src)) (assert (not (alive1 r_dup)))
(declare-const r_pst Int) (assert (not (alive1 r_pst)))
(declare-fun Tp (Int) Bool)
(assert (forall ((b Int)) (=> (Tp b) (alive2 b))))
(assert (=> single1 (forall ((x Int) (y Int)) (=> (and (Tp x) (Tp y)) (= x y)))))

(define-fun a1-rem ((a Int)) Bool (and (alive1 a) (not (= a r_del))))
(define-fun l1-rem ((a Int) (b Int)) Bool (and (not (= a r_del)) (L1 a b)))
(define-fun l2-rem ((b Int) (a Int)) Bool (and (not (= a r_del)) (L2 b a)))

; Undo of Remove restores r_del and its exact saved backlinks (recorded in atomic undo entry)
(define-fun a1-undo ((a Int)) Bool (or (a1-rem a) (= a r_del)))
(define-fun l1-undo ((a Int) (b Int)) Bool (ite (= a r_del) (L1 r_del b) (l1-rem a b)))
(define-fun l2-undo ((b Int) (a Int)) Bool (ite (= a r_del) (L2 b r_del) (l2-rem b a)))

(define-fun a1-dup ((a Int)) Bool (or (alive1 a) (= a r_dup)))
(define-fun dup-link ((b Int)) Bool (and (L1 r_src b) (not single2)))
(define-fun l1-dup ((a Int) (b Int)) Bool (ite (= a r_dup) (dup-link b) (L1 a b)))
(define-fun l2-dup ((b Int) (a Int)) Bool (ite (= a r_dup) (dup-link b) (L2 b a)))

(define-fun a1-pst ((a Int)) Bool (or (alive1 a) (= a r_pst)))
(define-fun l1-pst ((a Int) (b Int)) Bool (ite (= a r_pst) (Tp b) (ite (and single2 (Tp b)) false (L1 a b))))
(define-fun l2-pst ((b Int) (a Int)) Bool (ite (Tp b) (ite single2 (= a r_pst) (or (= a r_pst) (L2 b a))) (and (not (= a r_pst)) (L2 b a))))

(define-fun a1-n ((a Int)) Bool (ite (= mode 0) (a1-rem a) (ite (= mode 1) (a1-dup a) (ite (= mode 2) (a1-pst a) (a1-undo a)))))
(define-fun l1-n ((a Int) (b Int)) Bool (ite (= mode 0) (l1-rem a b) (ite (= mode 1) (l1-dup a b) (ite (= mode 2) (l1-pst a b) (l1-undo a b)))))
(define-fun l2-n ((b Int) (a Int)) Bool (ite (= mode 0) (l2-rem b a) (ite (= mode 1) (l2-dup b a) (ite (= mode 2) (l2-pst b a) (l2-undo b a)))))

(declare-const a1 Int) (declare-const b1 Int) (declare-const x1 Int) (declare-const y1 Int)
(assert (or
  (and (l1-n a1 b1) (not (and (a1-n a1) (alive2 b1))))
  (and (l2-n b1 a1) (not (and (alive2 b1) (a1-n a1))))
  (not (= (l1-n a1 b1) (l2-n b1 a1)))
  (and single1 (l1-n a1 x1) (l1-n a1 y1) (not (= x1 y1)))
  (and single2 (l2-n b1 x1) (l2-n b1 y1) (not (= x1 y1)))
  ; Undo of Remove must also match original state identically!
  (and (= mode 3) (or (not (= (a1-n a1) (alive1 a1)))
                      (not (= (l1-n a1 b1) (L1 a1 b1)))
                      (not (= (l2-n b1 a1) (L2 b1 a1)))))))
(echo "CHECK z7_fixed_remove_duplicate_paste_undo_preserve_symmetry_and_single EXPECT unsat")
(check-sat)
(pop 1)


; ============================================================================
; Z8: Incremental SQLite Dirty _record_bodies Deletion Non-Resurrection
; ============================================================================
; Mirrors crates/core/src/table/ops.rs (SetBodies, InsertRecords, RemoveRecords)
; and crates/core/src/table/sqlite.rs:319-355 (write_bodies incremental path).

; Inductive Dirty invariant linking in-memory records and on-disk _record_bodies:
; 1. Alive records are never in dirty.removed (ops.rs:159 clears dirty.removed on insert).
; 2. Whenever memory and disk diverge on record r's body, Dirty MUST schedule r for sync!
(define-fun z8-dirty-inv
  ((m_alive (Array Int Bool)) (m_has (Array Int Bool)) (m_val (Array Int Int))
   (d_has (Array Int Bool))   (d_val (Array Int Int))
   (dirty_b (Array Int Bool)) (dirty_rm (Array Int Bool))) Bool
  (forall ((r Int))
    (and
      (=> (select m_alive r) (not (select dirty_rm r)))
      (let ((m_eff (and (select m_alive r) (select m_has r))))
        (=> (or (not (= m_eff (select d_has r)))
                (and m_eff (select d_has r) (not (= (select m_val r) (select d_val r)))))
            (ite (select m_alive r)
                 (select dirty_b r)
                 (or (select dirty_rm r) (select dirty_b r))))))))

; Incremental write_bodies disk post-state for record r (sqlite.rs:341-354):
;   1. If dirty_rm[r]: DELETE (d_has' = false)
;   2. If dirty_b[r]: if m_alive[r] && m_has[r] -> UPSERT (true, m_val[r]); else DELETE (false)
;   3. Otherwise: untouched (d_has[r], d_val[r])
(define-fun z8-save-has
  ((m_alive (Array Int Bool)) (m_has (Array Int Bool)) (d_has (Array Int Bool))
   (dirty_b (Array Int Bool)) (dirty_rm (Array Int Bool)) (r Int)) Bool
  (ite (select dirty_b r)
       (and (select m_alive r) (select m_has r))
       (ite (select dirty_rm r)
            false
            (select d_has r))))

(define-fun z8-save-val
  ((m_alive (Array Int Bool)) (m_has (Array Int Bool)) (m_val (Array Int Int))
   (d_val (Array Int Int)) (dirty_b (Array Int Bool)) (r Int)) Int
  (ite (and (select dirty_b r) (select m_alive r) (select m_has r))
       (select m_val r)
       (select d_val r)))

; Z8.0: Reachability of 4-step trace (set_record_body(None) -> remove -> undo -> save)
(push 1)
(define-const empty_b (Array Int Bool) ((as const (Array Int Bool)) false))
(define-const zero_v  (Array Int Int)  ((as const (Array Int Int)) 0))
(define-const r1 Int 1) (define-const r2 Int 2)
(define-const m_alive0 (Array Int Bool) (store (store empty_b r1 true) r2 true))
(define-const m_has0   (Array Int Bool) m_alive0)
(define-const m_val0   (Array Int Int)  (store (store zero_v r1 101) r2 202))
(define-const d_has0   (Array Int Bool) m_alive0)
(define-const d_val0   (Array Int Int)  m_val0)
(define-const db0      (Array Int Bool) empty_b)
(define-const drm0     (Array Int Bool) empty_b)
(assert (z8-dirty-inv m_alive0 m_has0 m_val0 d_has0 d_val0 db0 drm0))
; Step 1: set_record_body(r1, None)
(define-const m_has1 (Array Int Bool) (store m_has0 r1 false))
(define-const db1 (Array Int Bool) (store db0 r1 true))
; Step 2: remove_records(r1)
(define-const m_alive2 (Array Int Bool) (store m_alive0 r1 false))
(define-const db2 (Array Int Bool) (store db1 r1 false))
(define-const drm2 (Array Int Bool) (store drm0 r1 true))
; Step 3 (FIXED): undo -> Op::InsertRecords(r1, has=false) UNCONDITIONALLY sets dirty.body(r1)!
(define-const m_alive3 (Array Int Bool) (store m_alive2 r1 true))
(define-const db3 (Array Int Bool) (store db2 r1 true))
(define-const drm3 (Array Int Bool) (store drm2 r1 false))
(assert (z8-dirty-inv m_alive3 m_has1 m_val0 d_has0 d_val0 db3 drm3))
; Step 4: incremental save deletes r1 from disk and preserves r2!
(assert (not (z8-save-has m_alive3 m_has1 d_has0 db3 drm3 r1)))
(assert (z8-save-has m_alive3 m_has1 d_has0 db3 drm3 r2))
(echo "CHECK z8_reachability_delete_remove_undo_save_trace EXPECT sat")
(check-sat)
(pop 1)

; Z8.1: Negative control — pre-fix Op::InsertRecords (ops.rs:158: `if r.has_body() { dirty.body(...) }`)
;       on `set_record_body(None) -> remove_records -> undo -> sqlite::save` RESURRECTS
;       the deleted disk body!
(push 1)
(declare-const empty_b (Array Int Bool))
(assert (forall ((r Int)) (not (select empty_b r))))
(define-const r1 Int 1) (define-const r2 Int 2)
(define-const m_alive0 (Array Int Bool) (store (store empty_b r1 true) r2 true))
(define-const m_has0   (Array Int Bool) m_alive0)
(define-const d_has0   (Array Int Bool) m_alive0)
(define-const db0      (Array Int Bool) empty_b)
(define-const drm0     (Array Int Bool) empty_b)
; Step 1: set_record_body(r1, None)
(define-const m_has1 (Array Int Bool) (store m_has0 r1 false))
(define-const db1 (Array Int Bool) (store db0 r1 true))
; Step 2: remove_records(r1)
(define-const m_alive2 (Array Int Bool) (store m_alive0 r1 false))
(define-const db2 (Array Int Bool) (store db1 r1 false))
(define-const drm2 (Array Int Bool) (store drm0 r1 true))
; Step 3 (BUGGY): Op::InsertRecords checks `if r1.has_body()` (false!), so db3[r1] stays false!
(define-const m_alive3 (Array Int Bool) (store m_alive2 r1 true))
(define-const db3 (Array Int Bool) db2)
(define-const drm3 (Array Int Bool) (store drm2 r1 false))
; Step 4: sqlite::save leaves d_has'[r1] == true while m_has[r1] == false (RESURRECTION!)
(assert (and (not (select m_has1 r1))
             (z8-save-has m_alive3 m_has1 d_has0 db3 drm3 r1)))
(echo "CHECK z8_negative_control_buggy_conditional_dirty_body_resurrects_disk EXPECT sat")
(check-sat)
(pop 1)

; Z8.2: Universal inductive proof — SetBodies (op=0), RemoveRecords (op=1), and FIXED
;       unconditional InsertRecords (op=2) ALL preserve z8-dirty-inv over unbounded records!
(push 1)
(declare-const m_alive0 (Array Int Bool)) (declare-const m_has0 (Array Int Bool))
(declare-const m_val0 (Array Int Int))    (declare-const d_has0 (Array Int Bool))
(declare-const d_val0 (Array Int Int))    (declare-const db0 (Array Int Bool))
(declare-const drm0 (Array Int Bool))
(declare-const r_op Int) (declare-const op Int) (declare-const new_has Bool) (declare-const new_val Int)

(assert (z8-dirty-inv m_alive0 m_has0 m_val0 d_has0 d_val0 db0 drm0))
(assert (and (<= 0 op) (<= op 2)))

(declare-const m_alive1 (Array Int Bool)) (declare-const m_has1 (Array Int Bool))
(declare-const m_val1 (Array Int Int))    (declare-const db1 (Array Int Bool))
(declare-const drm1 (Array Int Bool))

; op=0: SetBodies(r_op, new_has, new_val) on alive record
(assert (=> (= op 0)
  (ite (select m_alive0 r_op)
    (and (= m_alive1 m_alive0) (= m_has1 (store m_has0 r_op new_has))
         (= m_val1 (store m_val0 r_op new_val))
         (= db1 (store db0 r_op true)) (= drm1 drm0))
    (and (= m_alive1 m_alive0) (= m_has1 m_has0) (= m_val1 m_val0) (= db1 db0) (= drm1 drm0)))))

; op=1: RemoveRecords(r_op) on alive record
(assert (=> (= op 1)
  (ite (select m_alive0 r_op)
    (and (= m_alive1 (store m_alive0 r_op false)) (= m_has1 m_has0) (= m_val1 m_val0)
         (= db1 (store db0 r_op false)) (= drm1 (store drm0 r_op true)))
    (and (= m_alive1 m_alive0) (= m_has1 m_has0) (= m_val1 m_val0) (= db1 db0) (= drm1 drm0)))))

; op=2: FIXED Op::InsertRecords(r_op, new_has, new_val) unconditionally marks dirty.body(r_op)!
(assert (=> (= op 2)
  (ite (not (select m_alive0 r_op))
    (and (= m_alive1 (store m_alive0 r_op true))
         (= m_has1 (store m_has0 r_op new_has))
         (= m_val1 (store m_val0 r_op new_val))
         (= db1 (store db0 r_op true))
         (= drm1 (store drm0 r_op false)))
    (and (= m_alive1 m_alive0) (= m_has1 m_has0) (= m_val1 m_val0) (= db1 db0) (= drm1 drm0)))))

(assert (not (z8-dirty-inv m_alive1 m_has1 m_val1 d_has0 d_val0 db1 drm1)))
(echo "CHECK z8_fixed_dirty_invariant_inductive_over_all_ops EXPECT unsat")
(check-sat)
(pop 1)

; Z8.3: Universal disk-memory equivalence theorem — for ANY state satisfying z8-dirty-inv,
;       incremental write_bodies produces exact equivalence with memory for EVERY record r!
(push 1)
(declare-const m_alive (Array Int Bool)) (declare-const m_has (Array Int Bool))
(declare-const m_val (Array Int Int))    (declare-const d_has (Array Int Bool))
(declare-const d_val (Array Int Int))    (declare-const db (Array Int Bool))
(declare-const drm (Array Int Bool))
(declare-const r_chk Int)

(assert (z8-dirty-inv m_alive m_has m_val d_has d_val db drm))

(define-const post_has Bool (z8-save-has m_alive m_has d_has db drm r_chk))
(define-const post_val Int  (z8-save-val m_alive m_has m_val d_val db r_chk))
(define-const mem_eff  Bool (and (select m_alive r_chk) (select m_has r_chk)))

(assert (or
  (not (= post_has mem_eff))
  (and mem_eff (not (= post_val (select m_val r_chk))))))
(echo "CHECK z8_fixed_incremental_save_disk_memory_equivalence EXPECT unsat")
(check-sat)
(pop 1)


; ============================================================================
; Z9: Cloud E2EE /encrypt Atomic Key-Commit & Account.objects Refcount
; ============================================================================
; Part A mirrors cloud/api/src/index.ts:223-240 & cloud/api/src/keys.ts:58.
; Part B mirrors cloud/api/src/index.ts:327-345 & cloud/api/src/account.ts:89-97.

; Part A: Cloud E2EE /encrypt key-commit ordering
; State: enc (Bool: enc=='x1'), has_key (Bool), stored_key (Int), ct_key (Int)
(define-fun z9-e2ee-inv ((enc Bool) (has_key Bool) (stored_key Int) (ct_key Int)) Bool
  (and
    (=> (not enc) (not has_key))
    (=> enc (and has_key (= stored_key ct_key)))))

; Z9.A0: Reachability of failed /encrypt attempt (K1) followed by retry (K2) succeeding
(push 1)
(declare-const k1 Int) (declare-const k2 Int)
(assert (not (= k1 k2)))
; Fixed attempt 1 fails -> state unchanged (enc=false, has_key=false)
(assert (z9-e2ee-inv false false 0 0))
; Fixed attempt 2 succeeds with k2 -> post-encrypt INSERT OR REPLACE writes k2
(assert (z9-e2ee-inv true true k2 k2))
(echo "CHECK z9_reachability_e2ee_encrypt_retry_aligned EXPECT sat")
(check-sat)
(pop 1)

; Z9.A1: Negative control — pre-fix pre-insert `INSERT OR IGNORE` (index.ts:233, keys.ts:58):
;        Attempt 1 inserts k1 BEFORE lib.encrypt fails; Attempt 2 succeeds with k2 != k1
;        but `INSERT OR IGNORE` keeps stale k1 -> PERMANENT key-ciphertext mismatch!
(push 1)
(declare-const k1 Int) (declare-const k2 Int)
(assert (not (= k1 k2)))
; Init: enc0=false, has_key0=false
; Attempt 1 (pre-insert INSERT OR IGNORE + lib.encrypt fails):
(define-const has_key1 Bool true)
(define-const stored_key1 Int k1)
(define-const enc1 Bool false)
; Attempt 2 (pre-insert INSERT OR IGNORE sees row exists -> keeps k1; lib.encrypt succeeds with k2!):
(define-const has_key2 Bool true)
(define-const stored_key2 Int (ite has_key1 stored_key1 k2))
(define-const enc2 Bool true)
(define-const ct_key2 Int k2)
; Both intermediate poisoning (!enc1 && has_key1) AND final key mismatch (stored_key2 != ct_key2)!
(assert (and (not enc1) has_key1 enc2 (not (= stored_key2 ct_key2))))
(echo "CHECK z9_negative_control_buggy_preinsert_ignore_poisons_library_keys EXPECT sat")
(check-sat)
(pop 1)

; Z9.A2: Universal inductive soundness — fixed post-encrypt `INSERT OR REPLACE`:
;        1. If enc0 is already true -> rejected (state unchanged).
;        2. If lib.encrypt fails -> neither library_keys nor libraries.enc is modified.
;        3. If lib.encrypt succeeds with k_req -> commits enc1=true, ct_key1=k_req,
;           and `INSERT OR REPLACE` sets stored_key1=k_req (even if a legacy stale key existed!).
(push 1)
(declare-const enc0 Bool) (declare-const has_key0 Bool) (declare-const stored_key0 Int) (declare-const ct_key0 Int)
(declare-const lib_ok Bool) (declare-const k_req Int)

(assert (z9-e2ee-inv enc0 has_key0 stored_key0 ct_key0))

; Fixed /encrypt step
(define-const accepted Bool (and (not enc0) lib_ok))
(define-const enc1 Bool (ite accepted true enc0))
(define-const has_key1 Bool (ite accepted true has_key0))
; INSERT OR REPLACE always overwrites with k_req on acceptance
(define-const stored_key1 Int (ite accepted k_req stored_key0))
(define-const ct_key1 Int (ite accepted k_req ct_key0))

(assert (not (z9-e2ee-inv enc1 has_key1 stored_key1 ct_key1)))
(echo "CHECK z9_fixed_post_encrypt_replace_key_ciphertext_alignment EXPECT unsat")
(check-sat)
(pop 1)

; Part B: Account.objects Reservation Refcount Conservation
; Row state: 0 = Absent, 1 = Pending (state=0 in SQLite), 2 = Stored (state=1 in SQLite)
; Concurrency state for an arbitrary sha:
;   st in {0, 1, 2}, refs >= 0 (pending reservation refcount),
;   in_put >= 0 (uploaders between reserve and R2 put result),
;   await_st >= 0 (uploaders that completed R2 put and are about to call stored()),
;   r2 : Bool (blob physically present in R2 bucket).

(define-fun z9-obj-inv ((st Int) (refs Int) (in_put Int) (await_st Int) (r2 Bool)) Bool
  (and
    (<= 0 st) (<= st 2)
    (>= refs 0) (>= in_put 0) (>= await_st 0)
    (=> (= st 0) (and (= refs 0) (= in_put 0) (= await_st 0) (not r2)))
    (=> (= st 1) (and (= refs (+ in_put await_st)) (>= refs 1)))
    (=> (= st 2) (and (= refs 0) r2))
    (=> (> await_st 0) r2)
    (=> (and r2 (= st 1)) (>= await_st 1))))

; Z9.B0: Reachability of 2 concurrent uploaders where W1 fails/releases and W2 commits R2!
(push 1)
; Start Absent -> W1 reserves (1,1,1,0,F) -> W2 reserves (1,2,2,0,F) ->
; W1 fails+releases (1,1,1,0,F) -> W2 puts R2 (1,1,0,1,T) -> W2 calls stored (2,0,0,0,T)
(assert (z9-obj-inv 0 0 0 0 false))
(assert (z9-obj-inv 1 1 1 0 false))
(assert (z9-obj-inv 1 2 2 0 false))
(assert (z9-obj-inv 1 1 1 0 false))
(assert (z9-obj-inv 1 1 0 1 true))
(assert (z9-obj-inv 2 0 0 0 true))
(echo "CHECK z9_reachability_account_objects_concurrent_upload EXPECT sat")
(check-sat)
(pop 1)

; Z9.B1: Negative control — pre-fix Account.objects (account.ts:89-97) without refcount:
;        W1 and W2 both reserve(sha); W1 fails and calls release(sha) which deletes the row;
;        W2 finishes R2 put and calls stored(sha) (UPDATE matches 0 rows!) -> ORPHANED R2 BLOB!
(push 1)
; After W1 & W2 reserve: st=1 (Pending)
(define-const st_after_res Int 1)
; W1 fails -> buggy release() unconditionally deletes state=0 row -> st=0 (Absent)!
(define-const st_after_w1_rel Int 0)
; W2 succeeds R2 put -> r2=true, then stored() runs UPDATE WHERE sha=? -> affects 0 rows -> st stays 0!
(define-const r2_after_w2 Bool true)
(define-const st_after_w2_stored Int (ite (= st_after_w1_rel 0) 0 2))
; Counterexample: R2 blob exists while SQLite objects table has NO row (orphaned blob)!
(assert (and r2_after_w2 (= st_after_w2_stored 0)))
(echo "CHECK z9_negative_control_buggy_concurrent_release_orphans_r2_blob EXPECT sat")
(check-sat)
(pop 1)

; Z9.B2: Universal inductive soundness — fixed refcounted Account.objects across
;        ALL unbounded concurrent uploaders and ALL 4 interleaving steps:
;          op=0: reserve (quota ok)
;          op=1: r2_put_ok (one in_put finishes R2 put -> await_st + 1, r2 = true)
;          op=2: r2_put_fail_and_release (one in_put fails -> dec refcount, delete iff refcount' == 0)
;          op=3: call_stored (one await_st calls stored() -> st = Stored, refs = 0)
;        Proves:
;          1. z9-obj-inv is preserved inductively across all interleavings.
;          2. ZERO orphaned R2 blobs (r2 => st != 0) at EVERY step!
;          3. Clean quota reclamation when all uploaders fail without writing R2
;             (in_put == 0 && await_st == 0 && !r2 => st == 0 && refs == 0).
(push 1)
(declare-const st0 Int) (declare-const refs0 Int) (declare-const ip0 Int) (declare-const aw0 Int) (declare-const r20 Bool)
(declare-const st1 Int) (declare-const refs1 Int) (declare-const ip1 Int) (declare-const aw1 Int) (declare-const r21 Bool)
(declare-const op Int)

(assert (z9-obj-inv st0 refs0 ip0 aw0 r20))
(assert (and (<= 0 op) (<= op 3)))
(assert (=> (or (= op 1) (= op 2)) (>= ip0 1)))
(assert (=> (= op 3) (>= aw0 1)))

; op=0: reserve(sha)
(assert (=> (= op 0)
  (ite (= st0 2)
    ; Already Stored: touch only, no new pending reservation needed
    (and (= st1 2) (= refs1 0) (= ip1 ip0) (= aw1 aw0) (= r21 r20))
    ; Absent or Pending: create/increment refcount and add active uploader
    (and (= st1 1) (= refs1 (+ refs0 1)) (= ip1 (+ ip0 1)) (= aw1 aw0) (= r21 r20)))))

; op=1: R2 put succeeds for one in_put uploader
(assert (=> (= op 1)
  (and (= st1 st0) (= refs1 refs0) (= ip1 (- ip0 1)) (= aw1 (+ aw0 1)) (= r21 true))))

; op=2: R2 put fails -> release(sha) decrements refcount, deletes row ONLY if Pending && refs' == 0
(assert (=> (= op 2)
  (ite (= st0 1)
    (and (= refs1 (- refs0 1))
         (= st1 (ite (= (- refs0 1) 0) 0 1))
         (= ip1 (- ip0 1)) (= aw1 aw0) (= r21 r20))
    ; Already Stored by another uploader: release is a no-op on row
    (and (= st1 2) (= refs1 0) (= ip1 (- ip0 1)) (= aw1 aw0) (= r21 r20)))))

; op=3: stored(sha) called by one await_st uploader
(assert (=> (= op 3)
  (and (= st1 2) (= refs1 0) (= ip1 ip0) (= aw1 (- aw0 1)) (= r21 r20))))

(assert (or
  (not (z9-obj-inv st1 refs1 ip1 aw1 r21))
  ; Orphaned R2 blob!
  (and r21 (= st1 0))
  ; Leaked reservation after all uploaders failed with nothing written to R2!
  (and (= ip1 0) (= aw1 0) (not r21) (not (and (= st1 0) (= refs1 0))))))
(echo "CHECK z9_fixed_objects_refcount_conservation_zero_orphans EXPECT unsat")
(check-sat)
(pop 1)
