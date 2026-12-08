# CI speed

## Goal

Kai, 2026-12-07: "if it is CI, then update the CI and make is 10x faster thanks".

Faster here means shorter wall clock for a PR and for a batch, fewer reruns, and less macOS runner time (the scarce pool).

## Baseline (2026-12-03 to 2026-12-07)

Measured with `scripts/ci/measure/` (fetch.py reads runs through `gh api`; an.py, an2.py, an3.py print the tables). Times in minutes.

| What | Median | p90 |
| --- | --- | --- |
| ci.yml wall clock, batch run | 35 | 77 |
| ci.yml wall clock, pull request run | 3.7 | 45.5 |
| screens.yml wall clock, pull request | 99 | 241 |
| screens.yml wall clock, batch | 142 | 200 |
| macOS queue time (ci.yml batch) | 7.8 | 62 |
| macOS queue time (ci.yml pull request) | 5.8 | 77 |
| windows job run time (ci.yml) | 19 to 20 | 21 to 23 |
| windows-e2e.yml run time (every PR) | 15 | 18 |

Failures: 30% of batch runs fail (14 of 47), and 21% of batch branches ran more than once (a rerun, run_attempt above 1 on 10 of 48 batches).

macOS minutes by source (10,189 minutes in the five days):

| Source | Share |
| --- | --- |
| screens.yml (pull request, batch, dispatch) | 54% |
| ci.yml batch, ios and desktop | 20% |
| ci.yml main push, ios and desktop | 12% |
| ci.yml dispatch (ci:full), ios and desktop | 11% |

The Windows job was the critical path of a pull request run (19 to 20 minutes against about 12 for the longest Linux job). The repo Actions cache sat at 10.8 GB of the 10 GB limit: every pull request saved a ~320 MB npm cache under its own ref, which only that PR could read, and evicted the main Rust caches every job relies on.

## Packages

1. screens-on-demand: screens.yml stops running on every PR.
   - screens-fewer: a label runs once (no re-run on push), shoots only the screens named (`screens:` line in the PR body or the dispatch input), light by default.
2. drop-windows and cache hygiene: remove the Windows jobs and workflows; PR runs restore the npm cache but never save it.
3. main-push dedupe: a push to main re-runs ios and desktop the batch run just passed.
4. desktop job speed.
5. ios job speed and retry.
6. nextest retries: rerun a flaky test instead of failing the batch.
7. macos-fold: `procstart-macos` and the macOS leg of `core-keystore` are one job, `macos-checks`, on heavy runs only (batch, main, dispatch, `ci:full`); a plain PR run takes no macOS runner. `core-keystore` stays on Linux. The `keystore` filter now lists only kith-core's path-dependency closure. A macOS-only failure shows at batch time; dispatch `ci.yml` mode=full to see it earlier.
8. ios-pr-tests: a light pull request that changes iOS code (`ios_kit` filter: apps/ios, apps/shared, the Xcode project, the contract and fixtures the Kit tests read; not ci.yml) runs the `ios` job with only the Kit tests; the simulator build and unsigned archive stay heavy-only.

8. screens concurrency and merge skip (#1734, #1736): superseded screens runs cancel, and the merge job is skipped when nothing built.
9. narrower macOS filters (#1747): a change starts ios or desktop only when it touches their paths.
10. nextest retry (#1725), desktop `ci-app` profile (#1722), iOS Xcode compilation cache (#1744): shorter run time for the macOS jobs themselves.
11. drop Windows and cache hygiene (#1724), main-push dedupe (#1723), screens on demand (#1721): packages 1 to 3 as merged.
12. flake fixes (#1748, #1749, #1750, #1751): fewer failed and rerun batches. The last merged 2026-12-07 21:23 UTC, which starts the After window.
13. In the reviewer's queue, not measured: #1796 (Screens on one macOS runner, with a yield job) and #1806.

## After (preliminary)

**Window: 2026-12-07 21:23 UTC to 2026-12-08 00:06 UTC, about 2.7 hours.** It holds 9 completed batch runs (11 started; in-progress runs are excluded), 22 pull request runs, 4 main-push runs and 1 dispatch. That is under the 20 batch runs we want, so every number below is preliminary, and the p90 of 9 runs is close to the maximum. Re-measure once the window holds 20 batch runs, about 2026-12-10: `python3 scripts/ci/measure/fetch.py 2026-12-07T21:23:00Z "" after.json`, then `an.py`, `an2.py`, `an3.py` and `an4.py` on `after.json`. Times in minutes. Cancelled runs are counted apart from failures.

| What | Baseline median / p90 | After median / p90 |
| --- | --- | --- |
| ci.yml wall clock, batch run | 35 / 77 | 27.7 / 44.5 (n=9) |
| ci.yml wall clock, pull request run | 3.7 / 45.5 | 2.7 / 18.6 (n=22) |
| screens.yml wall clock, pull request | 99 / 241 | 90 (n=1; screens no longer runs on every PR) |
| screens.yml wall clock, batch | 142 / 200 | none in the window (screens is on demand); dispatch 41.5 / 59.3 (n=3) |
| macOS queue time (ci.yml batch, per macOS job) | 7.8 / 62 | 6.3 / 24.5 (n=20 jobs) |
| macOS queue time (ci.yml pull request) | 5.8 / 77 | no macOS job ran on a pull request (n=0) |
| windows job run time | 19 to 20 / 21 to 23 | removed |

Batch failures: 3 of 9 completed batch runs failed (33%, baseline 30%); none cancelled. Failed jobs: ios 2, host-crates 2, host-e2e (1/3) 1. Reruns: no batch run has `run_attempt` above 1 (baseline 21%); one batch branch got a second run instead (1 of 10). Pull request runs: 9 success, 4 failure, 9 cancelled (superseded by a push).

Per-job time on batch runs, macOS jobs (baseline in brackets):

| Job | Queue median / p90 | Run median / p90 |
| --- | --- | --- |
| ios (n=8) | 6.8 / 18.3 (6.3 / 50.0) | 24.4 / 27.1 (24.6 / 28.4) |
| desktop (n=8) | 11.4 / 25.6 (7.9 / 62.1) | 10.5 / 11.5 (30.1 / 33.8) |
| core-keystore (n=5) | 0.6 / 24.5 (0.0 / 28.4) | 1.3 / 1.7 (1.6 / 2.0) |
| macos-checks, the folded procstart and keystore macOS leg (n=3) | 0.6 / 6.8 | 1.5 / 1.9 |

macOS minutes by source in the window: 560 minutes in 2.7 hours. The baseline was 10,189 in five days, so this window is a burst of batches (about 3 times the baseline rate per hour), not a quiet stretch.

| Source | Share |
| --- | --- |
| screens.yml (dispatch 20%, pull request 14%) | 34% |
| ci.yml batch, ios and desktop | 45% |
| ci.yml main push, ios and desktop | 14% |
| ci.yml dispatch (ci:full) | 5% |
| macos-checks, core-keystore, procstart (all runs) | 2% |

What worked: desktop dropped from 30 to 10.5 minutes (the `ci-app` profile), pull request runs no longer use macOS, Windows is gone, and the macOS queue p90 fell from 62 to 24.5. What did not move: ios still runs 24 to 27 minutes, and the batch p90 is 44.5, not the 10 to 15 target.

### Where the remaining time goes

Slowest batch runs, from `an4.py` (critical path is the job that finished last):

| Run | Wall | Critical path | Queue | Run |
| --- | --- | --- | --- | --- |
| 5143 | 47.3 | ios | 19.7 | 27.2 |
| 5139 | 44.5 | ios | 17.1 | 27.1 |
| 5144 (failed) | 41.3 | desktop | 30.2 | 10.8 |
| 5140 | 36.8 | desktop | 25.6 | 10.8 |
| 5148 (failed) | 27.7 | desktop | 17.0 | 10.2 |

The five slowest runs lose 17 to 30 minutes waiting for a macOS runner, then run 10 to 27 minutes. In the fast runs (queue under 3 minutes) the wall clock is the ios run time, 24.6 to 27.7. So the floor today is the ios job at about 25 minutes, and the macOS queue is what lifts the p90 above it. No Linux job is the critical path in the slow runs.

## Self-hosted Mac runner (not approved)

Kai has not approved this. It is a hardware or cost decision, and CI must never run on Kai's own Mac (it overloaded on 2026-12-08). This section only gives numbers; no paid GitHub minutes are proposed.

From the same 9 batch runs (`an4.py`): the macOS jobs of one batch wait 22.7 minutes in total at the median (23.0 mean; the jobs wait in parallel, so this sums the waits of ios, desktop and the macOS checks). Removing the queue entirely moves the batch wall clock from 27.7 to 24.6 at the median and from 44.5 to 27.4 at p90. The baseline queue was larger (macOS queue p90 62 minutes), so the saving over a busy window like the baseline would be bigger than in this 2.7 hour sample.

| | Batch median | Batch p90 |
| --- | --- | --- |
| Today (GitHub-hosted macOS) | 27.7 | 44.5 |
| Same runs with zero macOS queue (the best a dedicated runner could do) | 24.6 | 27.4 |

A dedicated macOS runner removes up to about 17 of the 44.5 minutes at p90, and takes the batch ios and desktop jobs (45% of this window's macOS minutes) off the shared pool. It does not reach the 10 to 15 minute target by itself, because the ios job is about 24 minutes of run time; that needs a separate ios-job package (split or cache), not measured here. This is for Kai to decide, together with where the machine would live and who looks after it.
