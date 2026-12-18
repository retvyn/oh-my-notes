---- MODULE ExportSingleFlight ----
(***************************************************************************)
(* Oh My Notes — TLA+ Concurrency Specification of Print / PDF Export Guard*)
(*                                                                         *)
(* Models src/printing.rs:                                                 *)
(*   - ExportGuard atomic single-flight lock (EXPORT_IN_FLIGHT)            *)
(*   - Bounded timeout (60s PRINT_TIMEOUT / PDF_TIMEOUT, abstracted as     *)
(*     MaxTicks) for both Job::Pdf and Job::Print                          *)
(*   - Synchronous cleanup before releasing ExportGuard (no post-timeout   *)
(*     overlap with a lingering modal NSPrintOperation / WebView2)         *)
(*   - Async Future cancellation RAII Drop guard (releases both OS window  *)
(*     resources and ExportGuard atomically on drop)                       *)
(*                                                                         *)
(* Run with TLC (JDK 21):                                                  *)
(*   java -XX:+UseParallelGC -cp tla2tools.jar tlc2.TLC \                  *)
(*     -config formal/tla/ExportSingleFlight.cfg \                         *)
(*     formal/tla/ExportSingleFlight.tla                                   *)
(***************************************************************************)

EXTENDS Naturals, FiniteSets

CONSTANTS
    Jobs,      \* Set of competing print/export callers (e.g. {1, 2})
    NoOwner,   \* Sentinel value outside Jobs (e.g. 0)
    MaxTicks   \* Timeout threshold in discrete ticks (e.g. 3)

VARIABLES
    guardHeld,  \* BOOLEAN: EXPORT_IN_FLIGHT atomic flag
    owner,      \* Jobs \cup {NoOwner}: caller currently holding ExportGuard
    jobState,   \* [Jobs -> {"Idle", "Running", "TimedOutCancelling", "Done", "Rejected"}]
    osOpActive, \* [Jobs -> BOOLEAN]: offscreen WKWebView/WebView2 + print op live
    elapsed     \* 0..MaxTicks: ticks elapsed while owner is Running

vars == <<guardHeld, owner, jobState, osOpActive, elapsed>>

JobStates == {"Idle", "Running", "TimedOutCancelling", "Done", "Rejected"}

TypeOK ==
    /\ guardHeld \in BOOLEAN
    /\ owner \in Jobs \cup {NoOwner}
    /\ jobState \in [Jobs -> JobStates]
    /\ osOpActive \in [Jobs -> BOOLEAN]
    /\ elapsed \in 0..MaxTicks

Init ==
    /\ guardHeld = FALSE
    /\ owner = NoOwner
    /\ jobState = [j \in Jobs |-> "Idle"]
    /\ osOpActive = [j \in Jobs |-> FALSE]
    /\ elapsed = 0

\* Caller acquires ExportGuard when idle and launches OS print/PDF operation.
AcquireSuccess(j) ==
    /\ jobState[j] = "Idle"
    /\ ~guardHeld
    /\ guardHeld' = TRUE
    /\ owner' = j
    /\ jobState' = [jobState EXCEPT ![j] = "Running"]
    /\ osOpActive' = [osOpActive EXCEPT ![j] = TRUE]
    /\ elapsed' = 0

\* Competing caller rejected immediately when EXPORT_IN_FLIGHT is already TRUE.
AcquireReject(j) ==
    /\ jobState[j] = "Idle"
    /\ guardHeld
    /\ jobState' = [jobState EXCEPT ![j] = "Rejected"]
    /\ UNCHANGED <<guardHeld, owner, osOpActive, elapsed>>

\* Clock tick while the active export is running (bounded by MaxTicks).
Tick ==
    /\ guardHeld
    /\ owner \in Jobs
    /\ jobState[owner] = "Running"
    /\ elapsed < MaxTicks
    /\ elapsed' = elapsed + 1
    /\ UNCHANGED <<guardHeld, owner, jobState, osOpActive>>

\* Active export finishes before timeout: tears down OS view, then drops ExportGuard.
CompleteNormally(j) ==
    /\ guardHeld
    /\ owner = j
    /\ jobState[j] = "Running"
    /\ osOpActive' = [osOpActive EXCEPT ![j] = FALSE]
    /\ guardHeld' = FALSE
    /\ owner' = NoOwner
    /\ jobState' = [jobState EXCEPT ![j] = "Done"]
    /\ elapsed' = 0

\* Timeout fires at MaxTicks (for both Job::Pdf and Job::Print):
\* holds ExportGuard until OS operation cleanup finishes (prevents overlap).
TimeoutTrigger(j) ==
    /\ guardHeld
    /\ owner = j
    /\ jobState[j] = "Running"
    /\ elapsed = MaxTicks
    /\ jobState' = [jobState EXCEPT ![j] = "TimedOutCancelling"]
    /\ UNCHANGED <<guardHeld, owner, osOpActive, elapsed>>

\* Post-timeout cleanup closes offscreen WebView / cancels op, then releases guard.
FinishTimeoutCleanup(j) ==
    /\ guardHeld
    /\ owner = j
    /\ jobState[j] = "TimedOutCancelling"
    /\ osOpActive' = [osOpActive EXCEPT ![j] = FALSE]
    /\ guardHeld' = FALSE
    /\ owner' = NoOwner
    /\ jobState' = [jobState EXCEPT ![j] = "Done"]
    /\ elapsed' = 0

\* Async GPUI Task dropped mid-flight (e.g. window closed):
\* RAII Drop guard cleans up offscreen window/temp file AND clears ExportGuard.
FutureDropped(j) ==
    /\ guardHeld
    /\ owner = j
    /\ jobState[j] \in {"Running", "TimedOutCancelling"}
    /\ osOpActive' = [osOpActive EXCEPT ![j] = FALSE]
    /\ guardHeld' = FALSE
    /\ owner' = NoOwner
    /\ jobState' = [jobState EXCEPT ![j] = "Done"]
    /\ elapsed' = 0

\* Completed or rejected caller may initiate a subsequent export request.
ResetJob(j) ==
    /\ jobState[j] \in {"Done", "Rejected"}
    /\ jobState' = [jobState EXCEPT ![j] = "Idle"]
    /\ UNCHANGED <<guardHeld, owner, osOpActive, elapsed>>

Next ==
    \/ Tick
    \/ \E j \in Jobs :
         \/ AcquireSuccess(j)
         \/ AcquireReject(j)
         \/ CompleteNormally(j)
         \/ TimeoutTrigger(j)
         \/ FinishTimeoutCleanup(j)
         \/ FutureDropped(j)
         \/ ResetJob(j)

\* Weak fairness on clock ticks and timeout cleanup guarantees guard release even if
\* an OS print/PDF callback never fires.
Fairness ==
    /\ WF_vars(Tick)
    /\ \A j \in Jobs :
         /\ WF_vars(TimeoutTrigger(j))
         /\ WF_vars(FinishTimeoutCleanup(j))

Spec == Init /\ [][Next]_vars /\ Fairness

\* ---------------------------------------------------------------------------
\* Safety Invariants & Liveness Properties
\* ---------------------------------------------------------------------------

\* At most one caller is actively exporting or cancelling at any instant.
MutualExclusion ==
    Cardinality({j \in Jobs : jobState[j] \in {"Running", "TimedOutCancelling"}}) <= 1

\* At most one underlying OS WKWebView / NSPrintOperation / WebView2 is active;
\* a timed-out export never overlaps a newly acquired export.
NoPostTimeoutOverlap ==
    Cardinality({j \in Jobs : osOpActive[j]}) <= 1

\* Every live OS export resource is uniquely owned by the current guard holder.
GuardMatchesOsOp ==
    \A j \in Jobs : osOpActive[j] <=> (guardHeld /\ owner = j)

\* When the guard is free, zero OS windows / print operations are leaked.
NoLeakedOsResources ==
    (~guardHeld) => (\A j \in Jobs : ~osOpActive[j])

\* Liveness: once acquired, ExportGuard is always eventually released (never stuck).
NoStuckGuard ==
    guardHeld ~> ~guardHeld

====
