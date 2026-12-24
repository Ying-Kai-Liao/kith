---- MODULE Fire ----
\* The schedule fire protocol (M4-3). Written by a stand-in (rust-m3-fire-model), then reviewed by the architect (PR #751,
\* head ffb3bf3c: "approve after the MUSTs"); this version applies that review. Each of the
\* architect's M4-3 requirements names the row of checks.tsv that fails without it.
\*
\* The design (architect, 2026-11-04; docs/plans/core-design.md section 9). Job definitions live in <agent>/jobs.json,
\* which the core indexes. Run state is in core.db: sched_tick (the watermark `wm`), sched_fires (unique per job and
\* slot) and the turns of the conversations module (parked turns, deadline: M3-2, m0080_conversations.rs). A fire is ONE
\* transaction: (1) insert into sched_fires, (2) re-check `may` for the job's person, (3) skip if the job's previous turn
\* has not finished (today's kith-sched rule, kernel/bin/kith-sched ~:417), (4) enqueue_turn(source 'schedule', person,
\* deadline = the job's next slot). q218: a scheduled run that finds its conversation held parks as busy and expires at
\* its deadline, so two runs never stack up late. Run now / a webhook use the same `fire` with an ad hoc slot
\* (`manual:<id>`, `event:<id>`), but a BUSY ad hoc fire writes no key and tells its caller (busy / retry-later); a retry
\* of a decided id answers the recorded outcome. The tick's catch-up: after a missed slot, run once if the miss is under
\* a window; every slot the watermark passes without a fire gets a `skipped:missed` row.
\*
\* Model action -> code (M4-3 and M4-5a are on rust-rebuild: core/runtime/src/schedules/fire.rs, and the turn rules in
\* core/runtime/src/conversations/claims.rs):
\*   TickFresh, TickStale   schedules::tick: read the clock, read sched_tick, pick the slot, fire, write sched_tick.
\*                          TickStale is the clock read before the transaction (or a second tick that read it earlier).
\*   AdHocFire              schedules::fire for `manual:<id>` (run now) and `event:<id>` (webhook; payload not modelled),
\*                          and the answer to the caller (`ans`): busy, a recorded outcome, or the new outcome
\*   FireOne                the body of the one transaction (insert fire, re-check person and definition, skip rule,
\*                          enqueue_turn). `Shape` splits it in the two-step variants; `TickFirst` saves the watermark first.
\*   FireB                  the second half of a split fire (broken variants only)
\*   Edit, CancelPaused     the core re-indexing <agent>/jobs.json (pause, unpause, new person): the commit is the index
\*                          row; a pause cancels the job's turns in the same transaction (`PauseLater`: a second one)
\*   RevokeAuth, Grant      the person's access changing in the authority tables (M2)
\*   RevokePerson           claims.rs revoke_person: cancels the person's unfinished turns and bumps revoke_epoch, AFTER the authority revoke
\*   Claim, Expire, Start,  M3-2's turn rules: claim (with the may check) or park on a held conversation, re-probe,
\*   Finish                 expire at the deadline, spawn, end
\*   Crash, Restart         the core dying and coming back. Rule K (reconcile.rs, design 2026-11-16-core-queued-runner): a core
\*                          restart keeps the serve host's live claims, so a claimed or running turn stays as it is
\*   HostAdopt              the host's OWN restart (conversations/warm.rs adopt, hostclaim.adopt): a claim never redeemed ends and
\*                          its turn is queued again (requeue_turn: cancelled instead when the job is paused); a bot run's claim
\*                          goes to `ending` (its process is killed) and its turn is queued again (the runner then cancels it as
\*                          redeemed). A cron job's attached run (Cron, AdoptMode "c": kind `external` since claim.attach) is
\*                          left alone; end_gone fails its turn once the process is gone, never requeued
\*   Claim                  who claims: the host's runner (serve/host/src/detached/core_runs.rs take). A routine's turn begins on
\*                          the owner's bot (another person's is cancelled: RunnerGiveUp); a cron job's turn, any person's,
\*                          is claimed by core_cron.rs (sched_run::claim_run) and Start is `kith-sched run-turn` attaching
\*                          (claim.attach, the check-and-set: a claim a pause, revoke or adopt ended can never be attached,
\*                          HostRuns.tla row hr-no-cas). Who runs the turn across host and core restarts is HostRuns.tla
\*   (the M4-5 switch)      kith-sched and the host handing their jobs to this core, and the rollback, are Handover.tla: rows
\*                          h-no-lock (H1, tick.lock), h-no-anchor and h-wm-back (H2), h-no-h3 (H3), h-perjob-as-written,
\*                          h-global-rewind, h-bare, h-nolast (H4), h-old-nowait (gate condition 6, an old-code tick)
\*   Hold, Release          the conversation held by someone else (a terminal, another run) and let go
\*   Advance                time; one tick of the model is one unit of the clock, and it runs while the core is down
\*   (interval mode)        IntervalMode: the job is an interval trigger (row 1; core/runtime/src/schedules/chain.rs, fire.rs counts_from
\*                          and plan). The slots are the clock minutes 1..MaxNow and the ones a job has are the CHAIN base + k*every:
\*                          base is the newest timed row's slot (any outcome), else 0 (the job's first_seen); the tick fires the latest
\*                          chain point due and writes ONE skipped:missed row for the latest of the others. `every` is part of the
\*                          definition (an edit may change it) and is stored on each row. IntervalRead = "txn": the base and the
\*                          interval are read inside the fire's transaction (fire.rs claim_tx; chain.rs answers Stale for a slot off the
\*                          chain, which the next tick plans again, the same effect as planning in the transaction). "before": the
\*                          tick plans from the base and interval it read BEFORE the transaction (PlanRead; a core crash loses the
\*                          plan) and FirePlan fires that plan with no re-check: the shape of counts_from on core.conn() at fire.rs
\*                          :807 and claim_tx at :937 without chain.rs. Rows int, int-stale, int-no-unique.
\* (hook mode)         Row 2 (core/runtime/src/schedules/hook_keys.rs, hooks.rs, fire.rs deadline_of): a job that has only a webhook or event
\*                          trigger (`NoTimed`: the tick has nothing to plan for it and fires nothing, but still moves the watermark; the
\*                          job has no timed slots). Its ad hoc deadline is the earlier of the next slot after the clock and the clock + TTL,
\*                          and with no timed trigger just clock + TTL (deadline_of); `TtlFromSlot` is the broken one that counts from the
\*                          slot (an ad hoc fire's slot time is 0), so a late delivery is dead on arrival (row hook-dl-slot). `Rotate`: the owner
\*                          can rotate the hook's key once (schedule.key --rotate, kv 0 -> 1); a delivery the cloud queued under the old key
\*                          is answered `unauthorized`, final, and writes no row (`deliver` refuses before the fire), and is never accepted
\*                          however often it is retried: that is the documented rule that rotating drops queued deliveries (row hook-rotate:
\*                          `HookRuns` fails, `AnswerIsRecorded` holds because `unauthorized` is not an answer the table records).
\*   (a person's job)       Routine: the job is one a guest asked for (design 2026-12-23-guest-routines; schedules/person.rs). `sh` is
\*                          their share in the authority tables: the switch, the share's number, and how many times the owner has
\*                          changed either. ShareAct is one owner write (off, on, unshare, share again with a new number); in the
\*                          same transaction authority/routines.rs stop_lost cancels the pair's unfinished turns when the right is
\*                          lost (ShareStop; conversations/share_off.rs). The job stores the number it was put under (def.sn); the
\*                          fire (fire.rs step 4, person::gate) skips it unless the switch is on (ShareGate) and the number is the
\*                          current one (ShareStamp). An Edit is a put (the current number, only while on) or an edit that keeps it.
\*                          turn.sn is the number the turn's definition was asked under, kept even when the broken variant does
\*                          not check it, so ShareHeld can say what must hold. Rows share, share-no-gate, share-no-stop, share-no-stamp.
\* Modelled time: slots are at P, 2P .. NS*P (interval mode: 1 .. MaxNow); the clock `now` runs 0..MaxNow. A job has one person, one definition
\* (paused, person, ver: the index row). Not modelled: cron arithmetic, the payload of a webhook, the 6 h
\* "still running" window of today's code (a turn here is unfinished until it ends or expires), the delivery of a
\* turn's output, generation fencing of the claim (M3-2's model), several jobs (each job is independent: the key is
\* (agent, job, slot)), a stale second core: two ticks racing are two interleaved transactions on one core.db, and the
\* run-now / webhook TTL outside hook mode (there the base TTL, MaxNow + P, is never reached: the deadline of an ad hoc fire is the
\* next slot after the clock), a fire that errors (its transaction rolls back, e.g. enqueue_turn refused while the agent is being
\* renamed, claims.rs moving_from: the watermark holds and the slot is fired again next tick, a `skipped:error` row after
\* STUCK_TICKS failing ticks; here that is a tick not taken), and a tick that finds the agents folder not mounted (fire.rs
\* `unmounted`: it fires nothing and holds the watermark, so here it is a tick not taken; the later tick's catch-up window and
\* skipped:missed rows are this model's late tick).
EXTENDS Naturals, FiniteSets

CONSTANTS NS,            \* timed slots 1..NS, slot k at time P*k
          P,             \* the clock distance between two slots
          Catch,         \* catch-up window: a missed slot is run only when now - slot < Catch
          MaxEdits,      \* edits of the job (pause, unpause, change person)
          MaxRevs,       \* authority revokes per person (0: no revoke or grant at all)
          MaxTurns,      \* turn rows available (the model is bounded; a fire with no free row is not enabled)
          AdHoc,         \* ad hoc slots, numbers above NS: 7 = manual:<id> or event:<id> (same code path; may be retried)
          Unique,        \* TRUE: sched_fires is unique per (job, slot) (the design)
          SweepInFire,   \* TRUE: the fire transaction expires turns past their deadline before the skip check
          SkipPrev,      \* TRUE: step 3, skip when the previous turn is unfinished
          ManualSkips,   \* TRUE: run now and webhooks obey the skip rule too
          BusyTakesNoKey,\* TRUE: a busy run-now / webhook writes no sched_fires row and answers busy (retry-later)
          RecordSkips,   \* TRUE: a skipped fire keeps its sched_fires row with the reason
          MissedRows,    \* TRUE: a slot the watermark passes without a fire gets a skipped:missed row (requirement j)
          MayInTxn,      \* TRUE: the may check reads the authority inside the fire transaction (one database)
          EpochCheck,    \* TRUE: the fire carries revoke_seen and refuses (skipped:revoked) if a revoke committed since
          DefInTxn,      \* TRUE: the job definition (paused, person, ver) is read inside the fire transaction
          PauseCancels,  \* TRUE: pausing cancels the job's queued, parked and claimed turns
          PauseLater,    \* TRUE: that cancel is a second transaction after the index write (needs PauseCancels)
          RevokeCancels, \* TRUE: revoke_person cancels the person's unfinished turns (M3-2 rule 6)
          ClaimMay,      \* TRUE: a claim carries a may check and revoke_seen (claims.rs:32-37); FALSE: no may check at all
          DeadlineCheck, \* TRUE: a claim needs now < deadline
          DlFromSlot,    \* TRUE (broken): the deadline is the next slot after the SLOT time, not after the clock read
          Window,        \* TRUE: the catch-up window applies
          CatchMode,     \* "latest": one fire per tick, the latest due slot | "each": any due slot, one per tick
          Shape,         \* "one-txn" (the design) | "insert-first" | "enqueue-first" (two steps; Crash between)
          TickFirst,     \* TRUE (broken): the tick saves the watermark in one transaction and fires in the next
          HostBotOnly,   \* TRUE: turns are claimed by the host's runner (core_runs.rs): never a turn redeemed before (it is
                         \* cancelled, RunnerCancel), and for a routine (~Cron) only an owner turn that has a bot (another is
                         \* cancelled, RunnerGiveUp). The owner (person 1) has a bot, person 2 has none. FALSE: any claimer
          Cron,          \* TRUE: the job is kith-sched's, run by `kith-sched run-turn` for any person (package C, #1044): its
                         \* attached claim is `external` (adopt leaves it, a bad exit or end_gone fails it, no keep path).
                         \* FALSE: a host routine on the owner's bot (adopt requeues a running turn; the keep path)
          AdoptMode,     \* "today": the host's adopt requeues every claimed or running turn | "c" (package C): a claimed turn
                         \* (no process) is requeued, a running one keeps running (process alive) or ends, never retried
          ClaimPausedCheck, \* TRUE (package C): a claim of a schedule turn reads the job's paused row in its transaction and
                         \* cancels the turn when paused (`Fence::Paused`, claims.rs; `requeue_turn` cancels a paused job's turn too)
          KeepRebegin,   \* TRUE: a bot run that exits out of usage is put back (OutOfUsage) and its actor claims it again by its id
                         \* (Rebegin: the keep path, core_runs.rs "a requeue after a usage limit"), past the runner's redeemed check
          Holds,         \* TRUE: the conversation can be held by someone else
          AdHocLate,     \* TRUE: an ad hoc fire is possible at the last instant too (the webhook liveness row)
          Redeliver,     \* TRUE: an unaccepted ad hoc delivery is retried until accepted (strong fairness)
          TickGuard,     \* TRUE (liveness rows): time cannot pass an instant at which no tick ran while the core is up
          IntervalMode,  \* TRUE: the job is an interval trigger: timed slots are 1..MaxNow and the job's are the chain base + k*every
          Every,         \* the interval of the job at the start (clock units); an edit may change it to 2 or 3 (interval mode)
          IntervalRead,  \* "txn": the base and the interval are read inside the fire's transaction | "before": read when the tick plans
          NoTimed,       \* TRUE (row 2): the job has no timed trigger (webhook or event only): ticks fire nothing, the deadline is clock + TTL
          TTL,           \* the ad hoc deadline's cap in clock units; 0 = the base MaxNow + P (never reached, so every earlier row is as it was)
          TtlFromSlot,   \* TRUE (broken): an ad hoc deadline counts from the slot time (0) instead of the clock read
          Routine,       \* TRUE: the job is a person's, under their share
          MaxShareActs,  \* the owner's changes of that share
          ShareGate,     \* TRUE: the fire reads the switch and the share and skips (the design)
          ShareStop,     \* TRUE: the write that takes the right away cancels the pair's unfinished turns in its transaction
          ShareStamp,    \* TRUE: the job stores the share's number and the fire compares it
          Rotate         \* TRUE: the key can be rotated once, and a delivery queued under the old key is refused (unauthorized)

Persons == {1, 2}
HasBot(p) == p = 1
MaxNow == P * (NS + 1)
Timed == IF NoTimed THEN {} ELSE IF IntervalMode THEN 1..MaxNow ELSE 1..NS
Ttl == IF TTL = 0 THEN MaxNow + P ELSE TTL
Slots == Timed \cup AdHoc
Ids == 1..MaxTurns
NONE == 0
Unfin == {"queued", "claimed", "running", "parked"}
Pending == {"queued", "parked"}
Max(a, b) == IF a > b THEN a ELSE b
Min(a, b) == IF a < b THEN a ELSE b
SlotTime(s) == IF s \in Timed THEN (IF IntervalMode THEN s ELSE P * s) ELSE 0
EveryChoices == IF IntervalMode THEN {2, 3} ELSE {Every}
NextSlot(x) == (x \div P + 1) * P

NoTurn == [slot |-> NONE, person |-> 0, ver |-> 0, st |-> "none", dl |-> 0, rd |-> FALSE, sn |-> 0]
NoRow == [out |-> "none", n |-> 0, src |-> "none", ev |-> 0]
\* plans: the plans of interval ticks that read before their transaction (IntervalRead "before"), [b, e, n]: the base, the
\* interval and the clock the tick read. In memory: a crash loses them (Crash resets pend).
NoPend == [on |-> FALSE, kind |-> "none", id |-> 0, rec |-> NoTurn, slot |-> NONE, row |-> NoRow, n |-> 0, plans |-> {}]

VARIABLES now,      \* the clock
          wm,       \* sched_tick: the watermark, the latest clock any tick has covered
          up,       \* the core is running
          def,      \* the job's index row: [paused, person, ver, every]
          revoked,  \* [person -> the authority has revoked the person]
          repoch,   \* [person -> revoke_epoch: bumped by revoke_person]
          cut,      \* [person -> revoke_person has run for the current revoke]
          held,     \* the job's conversation is held by someone else
          fires,    \* sched_fires: [slot -> [out, n, src, ev]]; out "none" = no row; ev = the interval of the definition that wrote it
          turn,     \* turns of the job: [id -> [slot, person, ver, st, dl, rd]]; rd = redeemed (it has run: running_at set)
          ans,      \* [slot -> what the ad hoc caller was last told: none, busy, or the recorded outcome]
          pend,     \* a split fire between its two steps (broken variants)
          kv,       \* the key version (Rotate): the ad hoc delivery is signed with version 0
          defHist,  \* every definition the index has had (read only when DefInTxn is FALSE)
          revHist,  \* every (revoked, repoch) the authority has had (read only when MayInTxn is FALSE)
          sh        \* a person's share (Routine): [on, n (0: not shared), last (the newest number), acts]

vars == <<now, wm, up, def, revoked, repoch, cut, held, fires, turn, ans, pend, kv, defHist, revHist, sh>>
env == <<now, up, def, revoked, repoch, cut, held, kv, defHist, revHist, sh>>

Def0 == [paused |-> FALSE, person |-> 1, ver |-> 0, every |-> Every, sn |-> IF Routine THEN 1 ELSE 0]
Sh0 == [on |-> TRUE, n |-> 1, last |-> 1, acts |-> 0]
Rev0 == [p \in Persons |-> FALSE]
Ep0 == [p \in Persons |-> 0]
Auth0 == [rv |-> Rev0, ep |-> Ep0]

Init ==
  /\ now = 0 /\ wm = 0 /\ up = TRUE /\ def = Def0 /\ held = FALSE
  /\ revoked = Rev0 /\ repoch = Ep0 /\ cut = Rev0
  /\ fires = [s \in Slots |-> NoRow] /\ turn = [i \in Ids |-> NoTurn] /\ pend = NoPend
  /\ ans = [s \in Slots |-> "none"] /\ kv = 0
  /\ defHist = {Def0} /\ revHist = {Auth0} /\ sh = Sh0

\* ---- the fire transaction ----------------------------------------------------------------------------------------

DefChoices == IF DefInTxn THEN {def} ELSE defHist
AuthChoices == IF MayInTxn THEN {[rv |-> revoked, ep |-> repoch]} ELSE revHist

RowOf(o, n, src, ev) == [out |-> o, n |-> n, src |-> src, ev |-> ev]
\* The deadline is the first slot after the later of the slot and the read clock, so a caught-up fire, a run now and a
\* webhook (slot time 0) still have a future deadline (FiredIsLive; requirement 6).
\* An interval slot's deadline is the next chain point after it (deadline_of), at least after the clock read.
\* A run now or webhook fire (deadline_of, Kind::Manual | Event) gets the earlier of the next slot after the clock and the clock + TTL,
\* and the clock + TTL with no timed trigger. The broken forms count from the slot time (0).
AdHocDl(s, n) ==
  LET b == IF DlFromSlot \/ TtlFromSlot THEN SlotTime(s) ELSE Max(n, SlotTime(s))
  IN IF NoTimed THEN b + Ttl ELSE Min(NextSlot(b), b + Ttl)
NewTurn(s, n, d) == [slot |-> s, person |-> d.person, ver |-> d.ver, st |-> "queued", rd |-> FALSE, sn |-> d.sn,
                     dl |-> IF IntervalMode /\ s \in Timed THEN Max(s + d.every, n + 1)
                            ELSE IF s \in AdHoc THEN AdHocDl(s, n)
                            ELSE IF DlFromSlot THEN NextSlot(SlotTime(s)) ELSE NextSlot(Max(n, SlotTime(s)))]
SkipOn(s) == SkipPrev /\ (s \in Timed \/ ManualSkips)

Swept(n) == [i \in Ids |-> IF SweepInFire /\ turn[i].st \in Pending /\ turn[i].dl <= n
                           THEN [turn[i] EXCEPT !.st = "expired"] ELSE turn[i]]

\* routines_ok, read in the fire's own transaction.
ShareOk(x, d) == x.on /\ x.n # 0 /\ (~ShareStamp \/ d.sn = x.n)

\* What a fire for slot s decides, reading the clock n, the definition d and the authority a = [rv, ep].
Decision(s, n, d, a) ==
  LET sw == Swept(n)
      unfinished == {i \in Ids : sw[i].st \in Unfin}
  IN IF d.paused THEN "skip_paused"
     ELSE IF Routine /\ ShareGate /\ ~ShareOk(sh, d) THEN "skip_share"
     ELSE IF a.rv[d.person] \/ (EpochCheck /\ a.ep[d.person] # repoch[d.person]) THEN "skip_revoked"
     ELSE IF SkipOn(s) /\ unfinished # {} THEN "skip_prev"
     ELSE "fired"

\* One fire for slot s. A record of the new fires, turn and pend; ok = the step is enabled.
FireRes(s, n, d, a, src) ==
  LET sw == Swept(n)
      o == Decision(s, n, d, a)
      free == {i \in Ids : sw[i].st = "none"}
      id == CHOOSE i \in free : \A j \in free : i <= j
      same == [ok |-> TRUE, fires |-> fires, turn |-> turn, pend |-> pend]
      clr == [NoPend EXCEPT !.plans = pend.plans]     \* a fire keeps the interval plans of other ticks
  IN IF Unique /\ fires[s].out # "none"
       THEN same                                       \* the insert conflicts: nothing happens
     ELSE IF o = "skip_prev" /\ src = "adhoc" /\ BusyTakesNoKey
       THEN [same EXCEPT !.turn = sw]                  \* busy: no key, the caller is told
     ELSE IF o # "fired"
       THEN [ok |-> TRUE, fires |-> IF RecordSkips THEN [fires EXCEPT ![s] = RowOf(o, n, src, d.every)] ELSE fires,
             turn |-> sw, pend |-> clr]
     ELSE IF free = {}
       THEN [same EXCEPT !.ok = FALSE]
     ELSE IF Shape = "one-txn"
       THEN [ok |-> TRUE, fires |-> [fires EXCEPT ![s] = RowOf("fired", n, src, d.every)],
             turn |-> [sw EXCEPT ![id] = NewTurn(s, n, d)], pend |-> clr]
     ELSE IF Shape = "insert-first"
       THEN [ok |-> TRUE, fires |-> [fires EXCEPT ![s] = RowOf("fired", n, src, d.every)], turn |-> sw,
             pend |-> [NoPend EXCEPT !.on = TRUE, !.kind = "turn", !.rec = NewTurn(s, n, d), !.slot = s]]
     ELSE [ok |-> TRUE, fires |-> fires, turn |-> [sw EXCEPT ![id] = NewTurn(s, n, d)],
           pend |-> [NoPend EXCEPT !.on = TRUE, !.kind = "row", !.slot = s, !.row = RowOf("fired", n, src, d.every)]]

FireOne(s, n, d, a, src) ==
  LET R == FireRes(s, n, d, a, src)
  IN R.ok /\ fires' = R.fires /\ turn' = R.turn /\ pend' = R.pend

\* Second half of a split fire: the other write of insert-first / enqueue-first, or the fire after tick-first's watermark.
FireB ==
  /\ up /\ pend.on
  /\ IF pend.kind = "fire"
       THEN \E d \in DefChoices, a \in AuthChoices : FireOne(pend.slot, pend.n, d, a, "tick")
       ELSE /\ IF pend.kind = "turn"
                 THEN \E i \in Ids : turn[i].st = "none" /\ turn' = [turn EXCEPT ![i] = pend.rec] /\ fires' = fires
                 ELSE fires' = [fires EXCEPT ![pend.slot] = pend.row] /\ turn' = turn
            /\ pend' = NoPend
  /\ UNCHANGED <<wm, ans, env>>

\* Rows for the slots the watermark passes (lo, hi] without a fire: skipped:missed (requirement j).
WithMissed(f, lo, hi, fired, n) ==
  [j \in Slots |-> IF MissedRows /\ j \in Timed /\ j # fired /\ lo < SlotTime(j) /\ SlotTime(j) <= hi /\ f[j].out = "none"
                   THEN RowOf("skip_missed", n, "tick", 0) ELSE f[j]]

\* ---- interval mode (row 1) -----------------------------------------------------------------------------------------

\* The newest timed row's slot, whatever it decided (sync::last_timed_slot), else 0 (first_seen).
Newest(f) == LET T == {k \in Timed : f[k].out # "none"} IN IF T = {} THEN 0 ELSE CHOOSE m \in T : \A j \in T : j <= m
MaxOf(S) == CHOOSE m \in S : \A j \in S : j <= m
\* The chain from base b, every e, up to the clock n.
Pts(b, e, n) == {k \in Timed : k > b /\ k <= n /\ (k - b) % e = 0}
\* What `plan` decides: the latest point fires when it is inside the window; the span's one missed row is keyed at the latest
\* point that does not fire.
IPlan(b, e, n) ==
  LET pts == Pts(b, e, n)
      L == IF pts = {} THEN NONE ELSE MaxOf(pts)
      inwin == L # NONE /\ (~Window \/ n - L < Catch)
      rest == IF L = NONE THEN {} ELSE pts \ {L}
  IN [fire |-> IF inwin THEN L ELSE NONE,
      miss |-> IF L = NONE THEN NONE
               ELSE IF ~inwin THEN L
               ELSE IF rest = {} THEN NONE ELSE MaxOf(rest)]
NoPlan == [b |-> 0, e |-> 0, n |-> 0]   \* e = 0 is no plan: a real one reads 2 or 3
WithMiss(f, m, n, ev) == IF m = NONE \/ f[m].out # "none" THEN f ELSE [f EXCEPT ![m] = RowOf("skip_missed", n, "tick", ev)]

\* The tick's transaction. "txn": the base and the interval are read here (pb, pe unused). "before": they are the plan's (pb, pe),
\* read earlier, and `drop` is that plan, which the fire consumes.
IntervalTick(n, pb, pe, drop) ==
  /\ up /\ ~pend.on
  /\ \E d \in DefChoices, a \in AuthChoices :
       LET b == IF IntervalRead = "txn" THEN Newest(fires) ELSE pb
           e == IF IntervalRead = "txn" THEN d.every ELSE pe
           pl == IPlan(b, e, n)
           R == FireRes(pl.fire, n, d, a, "tick")
           gone == [pend EXCEPT !.plans = pend.plans \ {drop}]
       IN /\ wm' = Max(wm, n)
          /\ IF pl.fire = NONE
               THEN /\ fires' = WithMiss(fires, pl.miss, n, d.every) /\ turn' = turn /\ pend' = gone
               ELSE /\ R.ok /\ fires' = WithMiss(R.fires, pl.miss, n, d.every) /\ turn' = R.turn
                    /\ pend' = [R.pend EXCEPT !.plans = R.pend.plans \ {drop}]
  /\ UNCHANGED <<ans, env>>

\* "before": the tick reads the base and the interval now and plans; it fires them later, in its own transaction.
PlanRead(n) ==
  /\ up /\ ~pend.on /\ Cardinality(pend.plans) < 2
  /\ pend' = [pend EXCEPT !.plans = pend.plans \cup {[b |-> Newest(fires), e |-> def.every, n |-> n]}]
  /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, held, fires, turn, ans, defHist, revHist, kv, sh>>

FirePlan == \E p \in pend.plans : IntervalTick(p.n, p.b, p.e, p)

IBefore == IntervalMode /\ IntervalRead = "before"

\* The tick: the clock read is n (n < now when the read was taken before the transaction). The watermark is read in the
\* transaction. Catch-up: the due slots are those after the watermark, up to n, inside the window.
GridTick(n) ==
  /\ up /\ ~pend.on
  /\ IF NoTimed
       THEN /\ wm' = Max(wm, n) /\ UNCHANGED <<fires, turn, pend>>   \* no timed trigger: nothing to plan, the watermark still moves
     ELSE \E d \in DefChoices, a \in AuthChoices :
       LET due == {k \in Timed : wm < P * k /\ P * k <= n /\ (~Window \/ n - P * k < Catch)}
       IN IF due = {}
            THEN /\ wm' = Max(wm, n) /\ fires' = WithMissed(fires, wm, Max(wm, n), NONE, n)
                 /\ UNCHANGED <<turn, pend, kv, sh>>
            ELSE \E k \in (IF CatchMode = "latest" THEN {CHOOSE m \in due : \A j \in due : j <= m} ELSE due) :
                   LET nw == IF CatchMode = "latest" THEN Max(wm, n) ELSE Max(wm, P * k)
                       R == FireRes(k, n, d, a, "tick")
                   IN /\ wm' = nw
                      /\ IF TickFirst
                           THEN /\ fires' = WithMissed(fires, wm, nw, k, n) /\ turn' = turn
                                /\ pend' = [NoPend EXCEPT !.on = TRUE, !.kind = "fire", !.slot = k, !.n = n]
                           ELSE /\ R.ok /\ fires' = WithMissed(R.fires, wm, nw, k, n)
                                /\ turn' = R.turn /\ pend' = R.pend
  /\ UNCHANGED <<ans, env>>

TickAt(n) == IF IntervalMode THEN IntervalTick(n, 0, 0, NoPlan) ELSE GridTick(n)

TickFresh == IF IBefore THEN PlanRead(now) ELSE TickAt(now)
TickStale == now > 0 /\ IF IBefore THEN PlanRead(now - 1) ELSE TickAt(now - 1)   \* one unit stale is enough to race; a wider range only adds states

\* Run now / a webhook delivery (or its retry). The caller is told: a recorded outcome for a decided id, busy (retry-later)
\* when the previous run is unfinished, else the outcome the fire just wrote.
AdHocFire ==
  /\ up /\ ~pend.on /\ (AdHocLate \/ now < MaxNow)
  /\ \E s \in AdHoc, d \in DefChoices, a \in AuthChoices :
       IF kv # 0   \* the delivery was queued while key 0 was current; a rotation has replaced it
         THEN /\ ans' = [ans EXCEPT ![s] = "unauthorized"]     \* signed with a key since rotated: refused before the fire, nothing written
              /\ UNCHANGED <<fires, turn, pend>>
         ELSE /\ FireOne(s, now, d, a, "adhoc")
              /\ ans' = [ans EXCEPT ![s] = IF Unique /\ fires[s].out # "none" THEN fires[s].out
                                           ELSE IF Decision(s, now, d, a) = "skip_prev" THEN "busy"
                                           ELSE Decision(s, now, d, a)]
  /\ UNCHANGED <<wm, env>>

\* schedule.key --rotate: one new key for the hook (every job that shares it, in one transaction: hook_keys.rs group_key).
Rotation ==
  /\ Rotate /\ up /\ kv < 1
  /\ kv' = kv + 1
  /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, held, fires, turn, ans, pend, defHist, revHist, sh>>

\* ---- the owner, the authority and the core ------------------------------------------------------------------------

CancelAll(st) == [i \in Ids |-> IF turn[i].st \in st THEN [turn[i] EXCEPT !.st = "cancelled"] ELSE turn[i]]

\* One owner write to the person's share, and stop_lost in the same transaction: the right is lost when the number that
\* was on is off or gone.
ShareAct ==
  /\ Routine /\ up /\ sh.acts < MaxShareActs
  /\ \E x \in (IF sh.n = 0
                THEN {[sh EXCEPT !.n = sh.last + 1, !.last = sh.last + 1, !.on = FALSE]}       \* shared again: a new number, off
                ELSE {[sh EXCEPT !.on = ~sh.on], [sh EXCEPT !.n = 0, !.on = FALSE]}) :         \* the switch; unshared
       /\ sh' = [x EXCEPT !.acts = sh.acts + 1]
       /\ turn' = IF ShareStop /\ sh.on /\ ~(x.on /\ x.n = sh.n) THEN CancelAll(Unfin) ELSE turn
  /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, held, fires, ans, pend, defHist, revHist, kv>>

Edit ==
  /\ up /\ def.ver < MaxEdits
  /\ \E p \in Persons, b \in BOOLEAN, e \in EveryChoices, k \in {def.sn} \cup (IF Routine /\ sh.on THEN {sh.n} ELSE {}) :
       LET d2 == [paused |-> b, person |-> p, ver |-> def.ver + 1, every |-> e, sn |-> k]
       IN /\ def' = d2
          /\ defHist' = IF DefInTxn THEN defHist ELSE defHist \cup {d2}
          /\ turn' = IF PauseCancels /\ ~PauseLater /\ b THEN CancelAll(Pending \cup {"claimed"}) ELSE turn
  /\ UNCHANGED <<now, wm, up, revoked, repoch, cut, held, fires, ans, pend, revHist, kv, sh>>

\* PauseLater: the cancel of a pause is its own transaction (broken variant).
CancelPaused ==
  /\ up /\ PauseCancels /\ PauseLater /\ def.paused
  /\ \E i \in Ids : turn[i].st \in Pending \cup {"claimed"}
  /\ turn' = CancelAll(Pending \cup {"claimed"})
  /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, held, fires, ans, pend, defHist, revHist, kv, sh>>

\* The authority revoke (M2): visible to every may check from here on. revoke_epoch does not move yet.
RevokeAuth(p) ==
  /\ up /\ ~revoked[p] /\ repoch[p] < MaxRevs
  /\ LET r2 == [revoked EXCEPT ![p] = TRUE]
     IN /\ revoked' = r2 /\ cut' = [cut EXCEPT ![p] = FALSE]
        /\ revHist' = IF MayInTxn THEN revHist ELSE revHist \cup {[rv |-> r2, ep |-> repoch]}
  /\ UNCHANGED <<now, wm, up, def, repoch, held, fires, turn, ans, pend, defHist, kv, sh>>

\* claims.rs revoke_person, in its own transaction after the authority revoke: it cancels the person's unfinished turns
\* and bumps revoke_epoch, so a fire or claim that checked may before it commits is refused (revoke_seen).
RevokePerson(p) ==
  /\ up /\ revoked[p] /\ ~cut[p]
  /\ cut' = [cut EXCEPT ![p] = TRUE]
  /\ LET e2 == [repoch EXCEPT ![p] = repoch[p] + 1]
     IN /\ repoch' = e2
        /\ revHist' = IF MayInTxn THEN revHist ELSE revHist \cup {[rv |-> revoked, ep |-> e2]}
  /\ turn' = IF RevokeCancels
               THEN [i \in Ids |-> IF turn[i].person = p /\ turn[i].st \in Unfin
                                   THEN [turn[i] EXCEPT !.st = "cancelled"] ELSE turn[i]]
               ELSE turn
  /\ UNCHANGED <<now, wm, up, def, revoked, held, fires, ans, pend, defHist, kv, sh>>

Grant(p) ==
  /\ up /\ revoked[p] /\ cut[p]
  /\ LET r2 == [revoked EXCEPT ![p] = FALSE]
     IN /\ revoked' = r2 /\ cut' = [cut EXCEPT ![p] = FALSE]
        /\ revHist' = IF MayInTxn THEN revHist ELSE revHist \cup {[rv |-> r2, ep |-> repoch]}
  /\ UNCHANGED <<now, wm, up, def, repoch, held, fires, turn, ans, pend, defHist, kv, sh>>

\* Rule K: the host's claims (claimed, or running with a live process) are left alone by a core restart.
Crash ==
  /\ up /\ up' = FALSE /\ pend' = NoPend
  /\ UNCHANGED <<now, wm, def, revoked, repoch, cut, held, fires, turn, ans, defHist, revHist, kv, sh>>

\* The host starting again (warm.rs adopt), whether the core is restarting or not. Needs the core up (adopt is a core
\* call). A claim with no process ends and its turn is put back (requeue_turn, which cancels a paused job's turn: the
\* paused rule of package C, so under ClaimPausedCheck). A bot run's running turn goes back too ("today", or any routine);
\* a cron job's attached run (Cron, "c") keeps running if its process is alive, else its turn ends (failed in code).
Requeued == IF ClaimPausedCheck /\ def.paused THEN "cancelled" ELSE "queued"
HostAdopt ==
  /\ up /\ \E i \in Ids : turn[i].st \in {"claimed", "running"}
  /\ IF AdoptMode = "today" \/ ~Cron
     THEN turn' = [i \in Ids |-> IF turn[i].st \in {"claimed", "running"} THEN [turn[i] EXCEPT !.st = Requeued] ELSE turn[i]]
     ELSE \E dead \in [Ids -> BOOLEAN] :
            turn' = [i \in Ids |-> IF turn[i].st = "claimed" THEN [turn[i] EXCEPT !.st = Requeued]
                                   ELSE IF turn[i].st = "running" /\ dead[i] THEN [turn[i] EXCEPT !.st = "cancelled"]
                                   ELSE turn[i]]
  /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, held, fires, ans, pend, defHist, revHist, kv, sh>>

Restart ==
  /\ ~up /\ up' = TRUE
  /\ UNCHANGED <<now, wm, def, revoked, repoch, cut, held, fires, turn, ans, pend, defHist, revHist, kv, sh>>

Hold == /\ Holds /\ ~held /\ held' = TRUE /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, fires, turn, ans, pend, defHist, revHist, kv, sh>>
Release == /\ held /\ held' = FALSE /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, fires, turn, ans, pend, defHist, revHist, kv, sh>>

\* Time runs while the core is down; with the guard it cannot pass an instant at which an up core ran no tick.
Advance ==
  /\ now < MaxNow
  /\ TickGuard => (up => wm >= now)
  /\ now' = now + 1
  /\ UNCHANGED <<wm, up, def, revoked, repoch, cut, held, fires, turn, ans, pend, defHist, revHist, kv, sh>>

\* ---- the turn lifecycle (M3-2: queued -> claimed -> running -> done, parked, expired) ------------------------------

TurnStep(i, new) ==
  /\ turn' = [turn EXCEPT ![i].st = new]
  /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, held, fires, ans, pend, defHist, revHist, kv, sh>>

\* A queued turn tries the conversation: held -> parked (lock_busy); free -> claimed. A parked turn is re-probed.
\* The claim's may check is the caller's, taken before the transaction (claims.rs:32-37): it may have read any past
\* authority snapshot, and the claim is refused only when revoke_epoch moved since (revoke_seen). So a claim whose may
\* check ran before the authority revoke still commits until revoke_person bumps the epoch; what stops a late claim is
\* the turn's state (revoke_person cancels the person's pending turns in the epoch's transaction).
ClaimMayOk(i) ==
  ~ClaimMay \/ \E a \in AuthChoices : ~a.rv[turn[i].person] /\ a.ep[turn[i].person] = repoch[turn[i].person]

Claim(i) ==
  /\ up /\ turn[i].st \in Pending
  /\ (~HostBotOnly \/ ((Cron \/ HasBot(turn[i].person)) /\ ~turn[i].rd))
  /\ (~DeadlineCheck \/ now < turn[i].dl)
  /\ IF ClaimPausedCheck /\ def.paused THEN TurnStep(i, "cancelled")
     ELSE IF held THEN turn[i].st = "queued" /\ TurnStep(i, "parked")
     ELSE ClaimMayOk(i) /\ TurnStep(i, "claimed")

\* The host's runner cancels a turn that was redeemed before ("interrupted", hostclaim.queued redeemedBefore): never re-run.
RunnerCancel(i) == /\ HostBotOnly /\ up /\ turn[i].st \in Pending /\ turn[i].rd /\ TurnStep(i, "cancelled")
\* A routine's turn for a person with no bot of the owner's here: give_up cancels it with the reason ("a routine runs for
\* the owner only", "no bot of the owner's here to run it").
RunnerGiveUp(i) == /\ HostBotOnly /\ ~Cron /\ up /\ turn[i].st \in Pending /\ ~HasBot(turn[i].person) /\ TurnStep(i, "cancelled")

\* The keep path (package C's brief: pause wins over it). The claim's exit report with out_of_usage puts a running turn back
\* (claims.rs apply -> requeue_turn, which cancels it instead when the job is paused: ClaimPausedCheck); the host's actor still
\* holds the item and claims the turn again by its id, which is not the runner's redeemed check but the same claim.
OutOfUsage(i) ==
  /\ KeepRebegin /\ ~Cron /\ up /\ HasBot(turn[i].person) /\ turn[i].st = "running"
  /\ IF ClaimPausedCheck /\ def.paused THEN TurnStep(i, "cancelled") ELSE TurnStep(i, "queued")
Rebegin(i) ==
  /\ KeepRebegin /\ ~Cron /\ up /\ HasBot(turn[i].person) /\ turn[i].st = "queued" /\ turn[i].rd /\ ~held
  /\ (~DeadlineCheck \/ now < turn[i].dl)
  /\ IF ClaimPausedCheck /\ def.paused THEN TurnStep(i, "cancelled")
     ELSE ClaimMayOk(i) /\ TurnStep(i, "claimed")

Expire(i) == /\ up /\ turn[i].st \in Pending /\ turn[i].dl <= now /\ TurnStep(i, "expired")
Start(i) == /\ up /\ turn[i].st = "claimed" /\ turn' = [turn EXCEPT ![i].st = "running", ![i].rd = TRUE]
  /\ UNCHANGED <<now, wm, up, def, revoked, repoch, cut, held, fires, ans, pend, defHist, revHist, kv, sh>>
Finish(i) == /\ up /\ turn[i].st = "running" /\ TurnStep(i, "done")

ClaimAny == \E i \in Ids : Claim(i)
ExpireAny == \E i \in Ids : Expire(i)
RunnerCancelAny == \E i \in Ids : RunnerCancel(i) \/ RunnerGiveUp(i)
KeepAny == \E i \in Ids : OutOfUsage(i) \/ Rebegin(i)
StartAny == \E i \in Ids : Start(i)
FinishAny == \E i \in Ids : Finish(i)

Next ==
  \/ TickFresh \/ TickStale \/ AdHocFire \/ Rotation \/ FireB \/ (IBefore /\ FirePlan)
  \/ ShareAct \/ Edit \/ CancelPaused \/ (\E p \in Persons : RevokeAuth(p) \/ RevokePerson(p) \/ Grant(p))
  \/ Crash \/ Restart \/ HostAdopt \/ Hold \/ Release \/ Advance
  \/ ClaimAny \/ ExpireAny \/ RunnerCancelAny \/ StartAny \/ FinishAny \/ KeepAny

\* The core may crash any number of times. A crash loop (claim -> crash -> restart -> claim ...) does not starve a turn:
\* strong fairness lets it run in the stretches where the core is up (the review replaced "crashes finitely often").
Fairness ==
  /\ WF_vars(Advance) /\ WF_vars(Restart) /\ WF_vars(FireB)
  /\ SF_vars(TickFresh) /\ SF_vars(ClaimAny) /\ SF_vars(ExpireAny) /\ SF_vars(StartAny) /\ SF_vars(FinishAny)
  /\ (Redeliver => SF_vars(AdHocFire))

Spec == Init /\ [][Next]_vars /\ Fairness

\* ---- properties --------------------------------------------------------------------------------------------------

Outcomes == {"fired", "skip_prev", "skip_paused", "skip_revoked", "skip_share"}

TypeOK ==
  /\ now \in 0..MaxNow /\ wm \in 0..MaxNow /\ up \in BOOLEAN /\ held \in BOOLEAN
  /\ def.ver \in 0..MaxEdits /\ def.every \in EveryChoices \cup {Every} /\ revoked \in [Persons -> BOOLEAN] /\ cut \in [Persons -> BOOLEAN]
  /\ repoch \in [Persons -> 0..MaxRevs]
  /\ \A s \in Slots : fires[s].out \in {"none", "skip_missed"} \cup Outcomes
  /\ \A s \in Slots : ans[s] \in {"none", "busy", "unauthorized"} \cup Outcomes
  /\ kv \in 0..1
  /\ \A i \in Ids : turn[i].st \in {"none", "queued", "claimed", "running", "parked", "done", "expired", "cancelled"}

TurnsOf(s) == {i \in Ids : turn[i].slot = s}

\* A slot fires at most once: one turn per slot. (Run now's `manual:<id>` and a webhook's `event:<id>` are slots too.)
AtMostOncePerSlot == \A s \in Slots : Cardinality(TurnsOf(s)) <= 1

\* At most one unfinished turn per job.
NoStacking == Cardinality({i \in Ids : turn[i].st \in Unfin}) <= 1

\* A fire row and its turn exist together: a crash between the insert and the enqueue cannot lose or double a fire.
\* (Outside a split fire's pending step, which only the two-step variants have.)
CrashSafe ==
  /\ \A s \in Slots : fires[s].out = "fired" => TurnsOf(s) # {} \/ (pend.on /\ pend.slot = s)
  /\ \A i \in Ids : turn[i].st # "none" => fires[turn[i].slot].out # "none" \/ (pend.on /\ pend.slot = turn[i].slot)

\* After revoke_person has run for a revoke, nothing of the person is queued, parked, claimed or running.
NoRunForRevoked == \A i \in Ids : turn[i].st # "none" => ((revoked[turn[i].person] /\ cut[turn[i].person]) => turn[i].st \notin Unfin)

\* A person's job: nothing of it is queued, parked, claimed or running while the switch is off, the share gone, or for a
\* share other than the one it was asked under.
ShareHeld == Routine => \A i \in Ids : turn[i].st \in Unfin => (sh.on /\ turn[i].sn = sh.n)

\* A catch-up never runs a slot older than the window.
CatchUpWindow == \A s \in Timed : (fires[s].out = "fired" /\ fires[s].src = "tick") => fires[s].n - SlotTime(s) < Catch

\* One fire per missed span: no two fires of one tick cover (the same clock reading, different slots).
CatchUpOnce ==
  \A s1, s2 \in Timed : (s1 # s2 /\ fires[s1].out = "fired" /\ fires[s2].out = "fired" /\ fires[s1].src = "tick"
                         /\ fires[s2].src = "tick") => fires[s1].n # fires[s2].n

\* Requirement (j): every slot at or before the watermark has a row (fired, skipped with its reason, or skipped:missed).
\* (Outside a split fire's pending step.)
\* (Not a property of interval mode: its slots are the chain points, not every minute.)
WatermarkRows == IntervalMode \/ pend.on \/ \A k \in Timed : P * k <= wm => fires[k].out # "none"

\* The answer to a run-now / webhook caller: a decided answer is the recorded outcome.
\* (`unauthorized` is no decision: nothing is recorded for it, and the sender is told it is final.)
AnswerIsRecorded == \A s \in AdHoc : ans[s] \notin {"none", "busy", "unauthorized"} => ans[s] = fires[s].out

\* Action properties: what a step may create or start.
\* (A fire that commits between the authority revoke and revoke_person is cancelled by revoke_person; after it, refused.)
NoFireForRevokedPerson ==
  [][\A i \in Ids : (turn[i].st = "none" /\ turn'[i].st # "none")
        => ~(revoked'[turn'[i].person] /\ cut'[turn'[i].person])]_vars
PausedNeverFires ==
  [][\A i \in Ids : (turn[i].st = "none" /\ turn'[i].st # "none") => ~def'.paused]_vars
EditUsesNewDefinition ==
  [][\A i \in Ids : (turn[i].st = "none" /\ turn'[i].st # "none")
        => (turn'[i].ver = def'.ver /\ turn'[i].person = def'.person)]_vars
\* The claim is the start: a turn is claimed only before its deadline.
DeadlineExpires ==
  [][\A i \in Ids : (turn[i].st # "claimed" /\ turn'[i].st = "claimed") => now' < turn'[i].dl]_vars
\* After a pause commits, no turn starts (claims) until the job is unpaused.
PausedNeverStarts ==
  [][\A i \in Ids : (turn[i].st # "claimed" /\ turn'[i].st = "claimed") => ~def'.paused]_vars
\* After revoke_person has run for a revoke, no turn of the person is claimed. (Between the authority revoke and
\* revoke_person a claim with a stale may check can still commit; revoke_person then cancels it, NoRunForRevoked.)
RevokedNeverStarts ==
  [][\A i \in Ids : (turn[i].st # "claimed" /\ turn'[i].st = "claimed")
        => ~(revoked'[turn'[i].person] /\ cut'[turn'[i].person])]_vars
\* A skip is recorded only when a live turn exists: not a parked turn past its deadline that no sweep has reached.
SkipIsJustified ==
  [][\A s \in Slots : (fires[s].out # "skip_prev" /\ fires'[s].out = "skip_prev")
       => \E i \in Ids : turn[i].st \in Unfin /\ ~(turn[i].st \in Pending /\ turn[i].dl <= fires'[s].n)]_vars
\* A new turn's deadline is after the clock its fire read: it is not dead on arrival (requirement 6).
FiredIsLive ==
  [][\A i \in Ids : (turn[i].st = "none" /\ turn'[i].st # "none") => turn'[i].dl > fires'[turn'[i].slot].n]_vars
\* A busy answer writes no key (requirement 8): the retry finds the id undecided.
BusyWritesNoKey ==
  [][\A s \in AdHoc : (ans'[s] = "busy" /\ ans[s] # "busy") => fires' = fires]_vars

\* Row 1 (interval mode): two fires of one job are at least one interval apart, the interval of the later one's definition. A
\* plan made for an interval that an edit has since changed, fired by the stale tick after another fired, breaks it.
OncePerPeriod == \A s1, s2 \in Timed : (s1 < s2 /\ fires[s1].out = "fired" /\ fires[s2].out = "fired") => s2 - s1 >= fires[s2].ev

\* Liveness: the last slot gets a row (fired or skipped with its reason) once its time is over; a turn whose deadline is
\* inside the model ends; every webhook delivery that is retried until accepted gets its turn (no revoke, no pause, no
\* hold: only the previous run can make it busy).
\* Interval mode: the latest chain point has a row, whatever it decided (the newest row is under one interval of the end).
DueGetsRow == IF IntervalMode THEN (now = MaxNow) ~> (\E k \in Timed : fires[k].out # "none" /\ MaxNow - k < def.every)
                              ELSE (now = MaxNow) ~> (fires[NS].out # "none")
TurnsEnd == \A i \in Ids : ((turn[i].st \in Unfin /\ turn[i].dl <= MaxNow) ~> (turn[i].st \notin Unfin))
HookRuns == \A s \in AdHoc : <>(fires[s].out = "fired")

\* Non-vacuity: each of these happens (the invariant FAILS).
NeverFired == \A s \in Slots : fires[s].out # "fired"
NeverIntervalFired == \A s1, s2 \in Timed : ~(s1 < s2 /\ fires[s1].out = "fired" /\ fires[s2].out = "fired")
NeverSkipPrev == \A s \in Slots : fires[s].out # "skip_prev"
NeverSkipPaused == \A s \in Slots : fires[s].out # "skip_paused"
NeverSkipRevoked == \A s \in Slots : fires[s].out # "skip_revoked"
NeverSkipMissed == \A s \in Slots : fires[s].out # "skip_missed"
NeverAdHocFired == \A s \in AdHoc : fires[s].out # "fired"
NeverBusy == \A s \in AdHoc : ans[s] # "busy"
NeverCaughtUp == \A s \in Timed : ~(fires[s].out = "fired" /\ fires[s].n > P * s)
NeverParked == \A i \in Ids : turn[i].st # "parked"
NeverExpired == \A i \in Ids : turn[i].st # "expired"
NeverDone == \A i \in Ids : turn[i].st # "done"
NeverCancelled == \A i \in Ids : turn[i].st # "cancelled"
NeverUnauthorized == \A s \in AdHoc : ans[s] # "unauthorized"
NeverSkipShare == \A s \in Slots : fires[s].out # "skip_share"
NeverSharedAgain == \A i \in Ids : turn[i].st # "none" => turn[i].sn = 1
NeverDown == up
====
