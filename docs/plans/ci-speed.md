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

## After

(To be filled in once the packages are merged: rerun `scripts/ci/measure/` and compare.)
