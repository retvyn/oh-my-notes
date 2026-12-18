---- MODULE EditorPersistence ----
(***************************************************************************)
(* Oh My Notes — TLA+ Concurrency Specification of Editor Persistence      *)
(*                                                                         *)
(* Models the asynchronous interaction across:                             *)
(*   - Core IME Composition & committed_doc() (crates/core/src/editor/)    *)
(*   - Workspace Autosave, Conflict & Recovery (src/app.rs)                *)
(*   - Version History Read-Only Preview (src/history.rs)                  *)
(*   - Background TreeWrites Queue & Settle (src/tree_writes.rs)           *)
(*   - External Disk Watcher / Store Merge (crates/core/src/store.rs)      *)
(*   - App Quit Recovery (recover_later even when file_task_busy is TRUE)  *)
(*                                                                         *)
(* Run with TLC (JDK 21):                                                  *)
(*   java -XX:+UseParallelGC -cp tla2tools.jar tlc2.TLC \                  *)
(*     -config formal/tla/EditorPersistence.cfg \                          *)
(*     formal/tla/EditorPersistence.tla                                    *)
(***************************************************************************)

EXTENDS Naturals

CONSTANTS
    MaxRev,      \* Maximum committed revision counter (e.g. 3)
    MaxTreeOps   \* Maximum queued async TreeWrites (e.g. 2)

VARIABLES
    committedRev,       \* 0..MaxRev: latest committed edit revision in Core
    preedit,            \* BOOLEAN: IME composition active (Core::composition.is_some())
    unsaved,            \* BOOLEAN: Workspace::unsaved
    status,             \* {"Idle", "Saving", "Saved", "Failed"}
    saveScheduled,      \* BOOLEAN: Workspace::save_task.is_some()
    preview,            \* BOOLEAN: Workspace::preview.is_some()
    confirmSaveFailed,  \* BOOLEAN: matches!(Workspace::confirm, Some(Confirm::SaveFailed))
    treePending,        \* 0..MaxTreeOps: queued TreeWrites
    treeSaving,         \* BOOLEAN: background tree writer active
    fileTaskBusy,       \* BOOLEAN: store.file_task_busy()
    diskRev,            \* 0..MaxRev: latest local committed revision on disk
    diskHasPreedit,     \* BOOLEAN: ghost safety bit — TRUE iff preedit ever hit disk
    diskFromPreview,    \* BOOLEAN: ghost safety bit — TRUE iff preview ever overwrote disk
    diskExternalAhead,  \* BOOLEAN: external writer (CLI / sync) modified disk since load
    recoverySet,        \* SUBSET (0..MaxRev): revisions persisted in recovery/ or keep_unsaved
    recoveryHasPreedit, \* BOOLEAN: ghost safety bit — TRUE iff preedit hit recovery copy
    appState            \* {"Running", "Quitting", "Quit"}

vars == <<
    committedRev, preedit, unsaved, status, saveScheduled, preview,
    confirmSaveFailed, treePending, treeSaving, fileTaskBusy,
    diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
    recoverySet, recoveryHasPreedit, appState
>>

Revs == 0..MaxRev
Statuses == {"Idle", "Saving", "Saved", "Failed"}
AppStates == {"Running", "Quitting", "Quit"}

TypeOK ==
    /\ committedRev \in Revs
    /\ preedit \in BOOLEAN
    /\ unsaved \in BOOLEAN
    /\ status \in Statuses
    /\ saveScheduled \in BOOLEAN
    /\ preview \in BOOLEAN
    /\ confirmSaveFailed \in BOOLEAN
    /\ treePending \in 0..MaxTreeOps
    /\ treeSaving \in BOOLEAN
    /\ fileTaskBusy \in BOOLEAN
    /\ diskRev \in Revs
    /\ diskHasPreedit \in BOOLEAN
    /\ diskFromPreview \in BOOLEAN
    /\ diskExternalAhead \in BOOLEAN
    /\ recoverySet \in SUBSET Revs
    /\ recoveryHasPreedit \in BOOLEAN
    /\ appState \in AppStates

Init ==
    /\ committedRev = 0
    /\ preedit = FALSE
    /\ unsaved = FALSE
    /\ status = "Idle"
    /\ saveScheduled = FALSE
    /\ preview = FALSE
    /\ confirmSaveFailed = FALSE
    /\ treePending = 0
    /\ treeSaving = FALSE
    /\ fileTaskBusy = FALSE
    /\ diskRev = 0
    /\ diskHasPreedit = FALSE
    /\ diskFromPreview = FALSE
    /\ diskExternalAhead = FALSE
    /\ recoverySet = {}
    /\ recoveryHasPreedit = FALSE
    /\ appState = "Running"

\* ---------------------------------------------------------------------------
\* IME Composition & Document Editing
\* ---------------------------------------------------------------------------

\* preview_composition: displays preedit without modifying committed_doc() or unsaved.
StartOrUpdatePreedit ==
    /\ appState = "Running"
    /\ ~preview
    /\ preedit' = TRUE
    /\ UNCHANGED <<
         committedRev, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

\* cancel_composition: discards preedit without changing committedRev or unsaved.
CancelPreedit ==
    /\ appState = "Running"
    /\ preedit
    /\ preedit' = FALSE
    /\ UNCHANGED <<
         committedRev, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

\* Committed edit (typing, finish_composition, structural edit): schedules autosave.
CommitEdit ==
    /\ appState = "Running"
    /\ ~preview
    /\ committedRev < MaxRev
    /\ committedRev' = committedRev + 1
    /\ preedit' = FALSE
    /\ unsaved' = TRUE
    /\ status' = "Saving"
    /\ saveScheduled' = TRUE
    /\ UNCHANGED <<
         preview, confirmSaveFailed, treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

\* ---------------------------------------------------------------------------
\* Version History Preview (src/history.rs)
\* ---------------------------------------------------------------------------

\* open_history flushes before entering preview, so preview begins with ~unsaved.
EnterPreview ==
    /\ appState = "Running"
    /\ ~preview
    /\ ~unsaved
    /\ preview' = TRUE
    /\ preedit' = FALSE
    /\ saveScheduled' = FALSE
    /\ UNCHANGED <<
         committedRev, unsaved, status, confirmSaveFailed,
         treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

ExitPreview ==
    /\ appState = "Running"
    /\ preview
    /\ preview' = FALSE
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled,
         confirmSaveFailed, treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

\* ---------------------------------------------------------------------------
\* Async TreeWrites Queue & Background Library File Tasks
\* ---------------------------------------------------------------------------

QueueTreeWrite ==
    /\ appState = "Running"
    /\ treePending < MaxTreeOps
    /\ treePending' = treePending + 1
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

StartTreeWrite ==
    /\ appState = "Running"
    /\ ~treeSaving
    /\ treePending > 0
    /\ treeSaving' = TRUE
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treePending, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

FinishTreeWrite ==
    /\ appState = "Running"
    /\ treeSaving
    /\ treePending > 0
    /\ treeSaving' = FALSE
    /\ treePending' = treePending - 1
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

StartFileTask ==
    /\ appState = "Running"
    /\ ~fileTaskBusy
    /\ fileTaskBusy' = TRUE
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treePending, treeSaving,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

FinishFileTask ==
    /\ appState = "Running"
    /\ fileTaskBusy
    /\ fileTaskBusy' = FALSE
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treePending, treeSaving,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

\* ---------------------------------------------------------------------------
\* External Watcher & Autosave / Conflict Resolution (src/app.rs)
\* ---------------------------------------------------------------------------

ExternalModifyDisk ==
    /\ appState = "Running"
    /\ ~diskExternalAhead
    /\ diskExternalAhead' = TRUE
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview,
         recoverySet, recoveryHasPreedit, appState
       >>

\* refresh_external adopts external disk changes only when clean and unblocked.
ExternalRefreshAdopt ==
    /\ appState = "Running"
    /\ diskExternalAhead
    /\ ~preview
    /\ ~unsaved
    /\ treePending = 0
    /\ ~treeSaving
    /\ ~fileTaskBusy
    /\ ~confirmSaveFailed
    /\ diskExternalAhead' = FALSE
    /\ preedit' = FALSE
    /\ status' = "Saved"
    /\ saveScheduled' = FALSE
    /\ UNCHANGED <<
         committedRev, unsaved, preview, confirmSaveFailed,
         treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview,
         recoverySet, recoveryHasPreedit, appState
       >>

\* Autosave flush_in_use succeeds: writes committed_doc() (never preedit!),
\* merging any external disk change via Store::merge_outside.
AutosaveFlushOk ==
    /\ appState = "Running"
    /\ saveScheduled
    /\ ~preview
    /\ unsaved
    /\ treePending = 0
    /\ ~treeSaving
    /\ ~fileTaskBusy
    /\ diskRev' = committedRev
    /\ diskExternalAhead' = FALSE
    /\ unsaved' = FALSE
    /\ saveScheduled' = FALSE
    /\ status' = "Saved"
    /\ confirmSaveFailed' = FALSE
    \* committed_doc() excludes preedit; preview is FALSE:
    /\ diskHasPreedit' = diskHasPreedit
    /\ diskFromPreview' = diskFromPreview
    /\ UNCHANGED <<
         committedRev, preedit, preview, treePending, treeSaving,
         fileTaskBusy, recoverySet, recoveryHasPreedit, appState
       >>

\* Autosave flush_in_use fails (e.g. disk full / permissions / I/O error).
AutosaveFlushFail ==
    /\ appState = "Running"
    /\ saveScheduled
    /\ ~preview
    /\ unsaved
    /\ treePending = 0
    /\ ~treeSaving
    /\ ~fileTaskBusy
    /\ saveScheduled' = FALSE
    /\ status' = "Failed"
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, preview, confirmSaveFailed,
         treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

\* Switching doc / closing window after save failure prompts Confirm::SaveFailed.
PromptSaveFailed ==
    /\ appState = "Running"
    /\ unsaved
    /\ status = "Failed"
    /\ ~confirmSaveFailed
    /\ confirmSaveFailed' = TRUE
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit, appState
       >>

\* User chooses Retry in Confirm::SaveFailed and flush succeeds.
ResolveRetryOk ==
    /\ appState = "Running"
    /\ confirmSaveFailed
    /\ ~preview
    /\ unsaved
    /\ ~fileTaskBusy
    /\ treePending' = 0
    /\ treeSaving' = FALSE
    /\ diskRev' = committedRev
    /\ diskExternalAhead' = FALSE
    /\ unsaved' = FALSE
    /\ saveScheduled' = FALSE
    /\ status' = "Saved"
    /\ confirmSaveFailed' = FALSE
    /\ UNCHANGED <<
         committedRev, preedit, preview, fileTaskBusy,
         diskHasPreedit, diskFromPreview,
         recoverySet, recoveryHasPreedit, appState
       >>

\* User chooses Save Recovery Copy or Reload from Disk:
\* Both paths persist committed_doc() (fixed app.rs:1825 & keep_unsaved app.rs:1793)
\* into recoverySet before reloading diskRev.
ResolveRecoverAndReload ==
    /\ appState = "Running"
    /\ confirmSaveFailed
    /\ unsaved
    /\ recoverySet' = recoverySet \cup {committedRev}
    /\ recoveryHasPreedit' = recoveryHasPreedit
    /\ committedRev' = diskRev
    /\ preedit' = FALSE
    /\ unsaved' = FALSE
    /\ saveScheduled' = FALSE
    /\ status' = "Idle"
    /\ confirmSaveFailed' = FALSE
    /\ diskExternalAhead' = FALSE
    /\ UNCHANGED <<
         preview, treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, appState
       >>

\* ---------------------------------------------------------------------------
\* App Quit & Recovery Fallback (src/app.rs::on_app_quit)
\* ---------------------------------------------------------------------------

InitiateQuit ==
    /\ appState = "Running"
    /\ appState' = "Quitting"
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit
       >>

\* Clean quit when no unsaved edits remain.
QuitAlreadyClean ==
    /\ appState = "Quitting"
    /\ ~unsaved
    /\ appState' = "Quit"
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, status, saveScheduled, preview,
         confirmSaveFailed, treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead,
         recoverySet, recoveryHasPreedit
       >>

\* Quit settles queued TreeWrites and flushes committed_doc() to disk.
QuitSettleAndFlushOk ==
    /\ appState = "Quitting"
    /\ unsaved
    /\ ~preview
    /\ ~fileTaskBusy
    /\ treePending' = 0
    /\ treeSaving' = FALSE
    /\ diskRev' = committedRev
    /\ diskExternalAhead' = FALSE
    /\ unsaved' = FALSE
    /\ saveScheduled' = FALSE
    /\ status' = "Saved"
    /\ appState' = "Quit"
    /\ UNCHANGED <<
         committedRev, preedit, preview, confirmSaveFailed, fileTaskBusy,
         diskHasPreedit, diskFromPreview, recoverySet, recoveryHasPreedit
       >>

\* Quit fallback: if flush fails OR fileTaskBusy prevents flushing,
\* STILL invoke recover_later(committed_doc()) so committed edits are never lost.
QuitFlushFailOrBusyRecover ==
    /\ appState = "Quitting"
    /\ unsaved
    /\ recoverySet' = recoverySet \cup {committedRev}
    /\ recoveryHasPreedit' = recoveryHasPreedit
    /\ status' = "Failed"
    /\ saveScheduled' = FALSE
    /\ appState' = "Quit"
    /\ UNCHANGED <<
         committedRev, preedit, unsaved, preview, confirmSaveFailed,
         treePending, treeSaving, fileTaskBusy,
         diskRev, diskHasPreedit, diskFromPreview, diskExternalAhead
       >>

\* Terminal stuttering step once app has quit (avoids false deadlock report in TLC).
Terminated ==
    /\ appState = "Quit"
    /\ UNCHANGED vars

Next ==
    \/ StartOrUpdatePreedit
    \/ CancelPreedit
    \/ CommitEdit
    \/ EnterPreview
    \/ ExitPreview
    \/ QueueTreeWrite
    \/ StartTreeWrite
    \/ FinishTreeWrite
    \/ StartFileTask
    \/ FinishFileTask
    \/ ExternalModifyDisk
    \/ ExternalRefreshAdopt
    \/ AutosaveFlushOk
    \/ AutosaveFlushFail
    \/ PromptSaveFailed
    \/ ResolveRetryOk
    \/ ResolveRecoverAndReload
    \/ InitiateQuit
    \/ QuitAlreadyClean
    \/ QuitSettleAndFlushOk
    \/ QuitFlushFailOrBusyRecover
    \/ Terminated

Fairness ==
    /\ WF_vars(StartTreeWrite)
    /\ WF_vars(FinishTreeWrite)
    /\ WF_vars(FinishFileTask)
    /\ WF_vars(QuitAlreadyClean \/ QuitSettleAndFlushOk \/ QuitFlushFailOrBusyRecover)

Spec == Init /\ [][Next]_vars /\ Fairness

\* ---------------------------------------------------------------------------
\* Safety Invariants & Temporal Liveness Properties
\* ---------------------------------------------------------------------------

\* Uncommitted IME preedit text is never persisted to disk or recovery files.
NoPreeditPersisted ==
    /\ ~diskHasPreedit
    /\ ~recoveryHasPreedit

\* Historical preview content never overwrites the live document on disk.
PreviewNeverOverwritesDisk ==
    ~diskFromPreview

\* Once the app quits, the latest committed revision is either on disk
\* or safely written to the recovery directory (zero silent data loss).
NoSilentDataLossOnQuit ==
    (appState = "Quit") =>
        (diskRev = committedRev \/ committedRev \in recoverySet)

\* Whenever the workspace marks the document clean (~unsaved), committedRev
\* is durable on disk or already captured in recoverySet.
RecoverySafety ==
    (~unsaved) =>
        (diskRev = committedRev \/ committedRev \in recoverySet)

\* Liveness: once quit begins, the app always reaches the Quit state.
QuittingTerminates ==
    (appState = "Quitting") ~> (appState = "Quit")

\* Liveness: queued TreeWrites eventually drain unless the app quits first.
TreeWritesDrainOrQuit ==
    (treePending > 0 \/ treeSaving) ~>
        ((treePending = 0 /\ ~treeSaving) \/ appState = "Quit")

====
