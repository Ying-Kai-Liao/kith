#!/usr/bin/env bash
# Which code the model covers has changed since the model was last confirmed to describe it?
#
#   verification/threads/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated Threads.tla / base.consts if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was confirmed to describe the files below: origin/main at #1922, the re-sync of 2026-12-11:
# every change to the files below since b7a965f99 (#1224) re-read (routines/ renamed detached/, the Windows takers W12-4, the
# work-key claim.attach of channel runs and channel wakes, team goal turns, launch-exec switched on). The model is unchanged:
# each new caller takes an existing step. What it leaves out is in the Known gaps note at the top of checks.tsv.
# Re-read 2026-12-13 at origin/main #1913: since dd3de6c5c only launch/exec.rs (codex's permit tool list gains
# feed_topics/feed_end), lifecycle/proc.rs (parked_to takes separate stdout and stderr pipes) and bin/kith (`kith feed
# topics|end` dispatch) changed; none touches a claim, a take or a release. Model unchanged.
# Re-read 2026-12-13 at b4faf65b4 (the host's turn sources, writer_turn.rs source_of): a turn's source is a label the model has no
# variable for (no step reads it for a conversation that is not a detached run's); the scripted cores' tests and core_writer.rs's
# doc comment changed, no step. Model unchanged; run.sh: every row as expected.
# Re-read 2026-12-13 at c0405c3b0 (a room turn's second turn, writer_turn.rs / turn.rs / core_writer.rs / writer.rs): a session this
# process made is not reloaded (newer_claim); a reload that ends on another session gives the claim up (Rel::Left, the HostGiveUp step)
# and the turn begins again, and turn.rs refuses a prompt on a session the claim does not name (new: HostPromptsOther, the broken
# form, and PromptedIsClaimed, variant core-prompt-unclaimed); a room end is the stop whichever path reaches it (the abandon's
# order, HostAbandon / HostKill / HostSettle) and the settle of the last end comes before the next start asks for a stub.
# The lost stop's resend is the liveness gap in checks.tsv. run.sh: every row as expected.
# Re-read 2026-12-14 at f8b7427af (the core's reaper, I3, and a room end's outcome): claims.rs gains reap_gone_turns (a running host
# turn claim whose stub and group stayed gone past a grace is ended, end_reason gone, a CAS on its pid and start), run by
# kill_resend settle on the daemon tick (kill_resend.rs joins FILES); stop_as takes the turn's outcome (hostclaim.stop's `outcome:
# done`, a finished room turn is done, not cancelled); report settles a late done / exit on a reaped claim; revoke_person cancels a
# turn left running under one. New in the model: the lost stop (hp endingLost, HostSettleLost, StubDiesAlone), CoreReap (judges the
# stub AND its group, ReapChecksGroup), Leaked / LeakIsReapable; rows core-lost-stop, core-reaper, broken-reap-stub-only. The turn's
# settle (late report, backstop) has no variable here: the model has no turn row. run.sh: every row as expected.
# Model change 2026-12-14, no covered file touched (SYNC stays): ReloadFresh and HostReloadFresh / HostPromptsFresh, the load under the claim that
# ends on a session the claim does not name (writer_turn.rs reload_under_claim, read at 6e3829a24): the claim is given up and the turn begins
# again on it; rows core-reload-fresh and broken-prompt-new-session. The binding of a room's conversation to that session is
# verification/rooms/RoomBind.tla.
# Model change 2026-12-24 at ddeeaa631 (a session wider than the agent's mode, session_mode.rs). Re-read: this change's own edits to
# queue.rs, session.rs, turn.rs, writer.rs, writer_turn.rs, core_writer.rs and warm_stub.rs; other changes to the covered files since
# f8b7427af were judged by their own pull requests. New in the model: HostReplaceStore / HostReplaceGiveUp (a load under the claim that
# is wider: the new session takes the old one's place with the claim held, then the turn begins on it; only for an engine that closes a
# session), HostReplaceEarly (broken: replaced before the claim), StartsLeft (a start that does not ask the host and names the session a
# chat left); rows core-replace-wider, core-replace-wider-no-warm, broken-replace-before-claim, core-stale-start. writer_turn.rs: a
# backup's session is loaded only when a warm process loads it again for a changed guest profile. run.sh: 145 rows, every row as expected.
# Re-read 2026-12-24 at 1adcbd056: turn.rs only moved a comment back above its line; agent/bot/session_mode.rs joins FILES (the model
# describes it). Model unchanged.
# Re-read 2026-12-24 at a031c2f43: a start refused as wider is final (queue.rs start_failed: not begun again, the drop note stays
# owed), and begin_prompt refuses a session closed to be judged again that no claim judged (the core stopped being the writer
# mid-start, a change of mode the model does not have). resume.rs: a comment. Whether a failed start runs again is already a
# free choice in the model, and notices are not modelled. Model unchanged.
# Re-read 2026-12-24 at 7c2091453, origin/main e06fcdc7d merged in: main changed launch/plan.rs (whose cost a room run nobody
# asked for is), bin/kith (what an unknown agent name says), bots.rs (unsend of a sent room message), core_front.rs (two core-call
# methods) and actors.rs / queue.rs (CancelGroup may end one person's room turns): none touches a claim, a take or a release, or
# adds a step. This change: a new session still wider than the agent's mode is refused for the owner too (session_mode.rs; the
# record of a session let go on wider is gone, so a wider load is always replaced), queue.rs words the notice, resume.rs ends the
# waiting message of a dropped turn. Model unchanged: HostReplaceStore / HostReplaceGiveUp do not tell the owner from a guest, and
# neither the refusal of the new session after it was stored (it is forgotten again) nor a message's status is modelled.
# run.sh: 145 rows, every row as expected.
# Re-read 2026-12-25 at c55ff9da8, origin/main 8f3faab75 merged in. Main: an isolated run continues only a session marked isolated
# (hq.rs; launch/plan.rs, exec.rs, session.rs, bin/kith), so a claimed turn there is refused or its start ends on a new session,
# which under a claim is HostReloadFresh; a person's stopped routine cancels its queued turn at claim (claims.rs, sched_run.rs),
# as a paused job's does; a restarted stub's guest grant is rebound (writer_turn.rs). None takes or releases a claim a new way.
# This change: the two merged into one start (an invited person's mode check is on the path that judges the mode), and a new
# session that is not kept puts the place's old id back (session_setup.rs). Model unchanged: it has no account or isolation,
# and a refusal after the new session was stored is still not modelled. run.sh: 145 rows, every row as expected.
SYNC=c55ff9da8c50ff969d2a68570745be33342be4bf

FILES=(
  kernel/bin/kith-sessions            # record, resolve (claim, hostBusy, live_pid), take_claim, claim/terminal, run
  kernel/bin/kith                     # --resume: resolve + r_sid; csid: claim / terminal before claude; exec run (the Rust `kernel threads run` when the program lists threads-run, else the Python); a one-shot to `kernel launch-exec` while switched; KITH_TURN_CLAIM only to the claim calls
  core/kernel/src/lifecycle/sweep.rs  # the Rust compact and end: Taker::take (lifecycle_owner) for the parked child's pid, still(), then it execs claude; end
  core/kernel/src/lifecycle/proc.rs   # parked(): the fork that is claude (or the stub), held before its exec; reap
  core/kernel/src/lifecycle/proc_win.rs # W12-4, Windows: parked() is a spawn of `kith kernel lifecycle parked` (waits for go, runs the program as its child, ends with its code): the claim names that pid; no stub lock yet
  core/winsys/src/procs.rs            # W12-4, Windows: the process list and TerminateProcess the claim sweep (end_holders) and the compaction timeout use
  kernel/bin/kith-wake                # deliver/drain: kith AGENT --resume SESSION (resolve claims), skip writer_live; take: host-door items
  serve/host/src/terminal/mod.rs      # Terminal.taking, HeldByWriter, TerminalBusy
  serve/host/src/terminal/registry.rs # liveness, started_as, terminate, pid_runs
  serve/host/src/terminal/sync.rs     # scan, sync_session, mapped, adopt, update_state, before_send, resolve, take_over
  serve/host/src/api/threads.rs       # resolveThread, takeOverThread
  serve/host/src/api/bots.rs          # send: terminal::before_send
  serve/host/src/agent/bot/queue.rs   # on_cmd: Cmd::Send, Cmd::WakeBatch, Cmd::ForgetLoaded; next_in_queue
  serve/host/src/agent/bot/turn.rs    # start_turn_inner: start_gate, claim_for_turn (the CAS), release_turn_claim
  serve/host/src/agent/bot/offturn.rs # adopt_off_turn: an agent that woke itself gets a turn behind start_gate + claim_for_turn
  serve/host/src/agent/bot/session.rs # forget_loaded
  serve/host/src/agent/bot/session_mode.rs # on_wider_load, wait_for_claim, leave_wider_session, let_go: a session wider than the agent's mode, judged before and under the claim, and the order its replacement takes the claim (HostReplaceStore, HostReplaceGiveUp)
  serve/host/src/api/botguests.rs     # ask: terminal::bot_gate (the bot's writer gate)
  serve/host/src/cards/resume.rs      # handle: a waiting message's wake re-runs the send gate (terminal_holds); bot_door: Cmd::WakeBatch; run_door: kith --resume
  serve/host/src/terminal/claim.rs    # the writer claim: take_as, holder, is_live, Kind::Bot, Kind::Other (unknown kinds are live)
  core/kernel/src/threads.rs          # the Rust twin of kith-sessions (A4-2): take_in, resolve, claim_live, sweep_persons
  core/kernel/src/threads/os.rs       # pid_runs / start time the twin judges a claim by
  core/kernel/src/threads/cli.rs      # R5: the verbs bin/kith calls (claim, terminal, proc exit 9, epoch, release SID, sweep, lock-alone), in both modes
  core/kernel/src/threads/resolve.rs  # R5: resolve: the claim first, then the host's busy answer (a modelled row); the agent sent with the claim
  core/kernel/src/threads/core.rs     # R5: Writer mode = the claims marker or the switch file (fail closed), the core's three ends
  core/kernel/src/threads/writer.rs   # R5: Taker: core_take (revokeSeen, held / waiting / takeover, lock-alone for the owner only), epoch, release, sweep, proc (never held when down)
  core/kernel/src/threads/spool.rs    # R5: record: the spool first, session.record, drain, the marker re-check
  core/kernel/src/threads/run.rs      # R5: `run`, the wrapper of an interactive launch: forks and waits (the shell's pid keeps the claim, claude is its child), the idle stop (rule 3), the post-exit steps in order: quit intent, release_claims, sleep sweep, take-over / resume note, wake_owed
  core/kernel/src/threads/runproc.rs  # R5: run's fork and exec (signals and mask reset, only fds 0-2 and the status pipe), TERM/HUP passed on, waitpid, detached helpers (setsid, null stdio)
  serve/host/src/threads_cmd.rs       # R5: the core client of the verbs (claim.* and session.record through core_call_within), the host's resolveThread
  serve/host/src/core_front.rs        # R5: core_call_dispatch / core_call_within: the daemon, else the embedded rows, with a deadline
  kernel/lib/core-switched.txt        # R5: the `threads` line is the switch of kith-sessions' verbs (one decision per launch in bin/kith)
  core/kernel/src/threads/registry.rs # the twin's registry reads and writes
  serve/host/src/hub/actors.rs        # working_lanes, Cmd::ForgetLoaded fan-out
  serve/host/src/terminal/core_writer.rs  # CoreWriter: begin (gate, settle, claim_next, take, redeem), finish, abandon, adopt
  serve/host/src/cards/resume/wake_clock.rs # WK4b: the wake clock and the run door by turn id: wake.tick, hostclaim.queued, may_use_checked at the door, the wakeRun claim before any process, redeemedBefore cancels
  serve/host/src/detached/run_door.rs # WK4b: claim_run_as, then the spawn; a claim refused as held is Later, nothing starts beside the writer
  serve/host/src/terminal/warm_stub.rs    # the host's resident stub: take / release / kill_group
  serve/host/src/agent/bot/writer.rs      # the actor's use of CoreWriter: orphaned begins, the mode
  serve/host/src/agent/bot/writer_turn.rs # End choice (Done / Died / Killed / OutOfUsage / Left), abandon + settle_gone, failover
  core/stub/src/resident.rs           # the stub's lock: take / release, nothing released on close; loaded / forgot markers
  core/stub/src/main.rs               # the one-shot take, then --lock-alone's clear before the engine
  core/stub/src/clear.rs              # L-clear: stale markers, a stub holding another key's lock (75), killpg + wait gone
  core/stub/src/loaded.rs             # the <key>.loaded/<stubpid>-<start> markers
  core/runtime/src/conversations/claims.rs   # claim_next, end_gone, reap_gone_turns (I3: a running host turn claim whose process and group stayed gone), stop_as (a room end's outcome), the one live row per conversation
  core/runtime/src/kill_resend.rs     # I3: the daemon's tick runs the reaper (settle: end_gone, reap_gone_turns) beside the kill re-send
  core/runtime/src/conversations/external.rs # claim.external / claim_terminal: blocked_in (warm process), takeover
  core/runtime/src/conversations/warm.rs     # warm_procs: kill_at, adopt
  core/runtime/src/conversations/reconcile.rs # steps 5 and 7: rule K (a core restart keeps the host's live claims), not modelled here (Claims4)
  core/runtime/src/cutover/modules/claims.rs # the claims step: the takers' tombstone, then the files re-read, then the marker and Switched (the switch moment)
  serve/host/src/terminal/core_holders.rs # Writer mode readers: writer_folders, terminal_claim (the take-over's claim), Stop by claim id
  serve/host/src/terminal/core_claims.rs  # take_over / live_settled: the Writer-mode take-over through the core row
  serve/host/src/detached/core_ask.rs  # the run door's ask kind: a --bg callee begun on a fresh session (outside the thread), its claim attached before the engine
  serve/host/src/cards/resume/channel_wake.rs # WK4c: a channel wake: the launch's writer claim on the thread's session (TermLaunch), then claim.attach on the work key
  serve/host/src/detached/core_runs.rs # the host runner: the core's queued turns begun by id on a fresh session (outside the thread)
  core/runtime/src/terminal.rs        # terminal.open: the --held claim and the stub's lock
  kernel/lib/kith_claims.py           # the kernel takers' route to the core claims
  kernel/lib/kith-core.sh             # kith_held_launch
  core/kernel/src/launch/exec.rs      # P1-12 R3a: a one-shot run in this process (`kernel launch-exec`): the order I1 epoch, plan (--resume's resolve takes the claim), proc (I5), then claim, permit, engine
  core/kernel/src/launch/start.rs     # R3a: the claim for this pid (claim_start, oneshot) before the engine, the guest's grants after it (I3), execve keeps the pid (I2); Windows spawns and waits
  core/kernel/src/launch/plan.rs      # R3a: the --resume claim's place in the order (the plan's sync hold, resolve, the account walk)
  core/kernel/src/launch/session.rs   # R3a: the session id (--session-id / --resume / a new uuid), the stub's lock key and --lock-alone
  core/runtime/src/conversations/sched_run.rs # claim.attach: the check-and-set a launch's claim makes first when handed KITH_TURN_CLAIM; its thread callers (the run door's wake on its own session; a channel run or wake on its work key) take the session's claim first, refused without it (:166)
  core/runtime/src/conversations/detached.rs  # a report never ends a detached run's claim while its group lives (wakeRun: a host claim on a thread's session)
  core/kernel/src/launch/terminal.rs  # R3b: the terminal's claim (kind terminal) for this pid, not for a resumed session, then `threads run` in process: claude is this pid's child under the stub (I2)
  core/kernel/src/launch/held.rs      # R3b: `kith_held_launch` in Rust: the resumed claim is given back, then terminal.open (I7); busy 75; exit 5 never repeated; the claim again on the direct fallback
  serve/host/src/launch_cmd.rs        # R3b: HeldPort maps the core-call ends (refused 4, lost 5, no daemon 3) that held.rs reads: exit 5 is never repeated
)
paths=()
for f in "${FILES[@]}"; do paths+=("${f%% *}"); done

root=$(git rev-parse --show-toplevel)
cd "$root"
git cat-file -e "$SYNC^{commit}" 2>/dev/null || { echo "drift.sh: $SYNC is not in this clone; git fetch origin" >&2; exit 2; }
if git diff --quiet "$SYNC" -- "${paths[@]}"; then
  echo "no covered file differs from $SYNC: the model still describes them"
else
  echo "covered files that differ from $SYNC (read each change; CLAUDE.md, TLA+ models):"
  git diff --stat "$SYNC" -- "${paths[@]}"
  echo
  echo "commits touching them since:"
  git log --oneline "$SYNC"..HEAD -- "${paths[@]}" || true
  exit 1
fi
