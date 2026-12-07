#!/usr/bin/env bash
# Usage: main-proved.sh <owner/repo> <sha>   (run inside a full clone; needs GH_TOKEN with actions: read)
#
# Decides whether a push to main can skip the heavy tier of ci.yml because the merged batch PR's own `ci` run
# already proved the very same tree. Prints one line, "skip <why>" or "run <why>", and always exits 0: any doubt
# (not a merge, trees differ, no green heavy run, API error) prints "run ..." so the heavy tier runs as before.
#
# Skip only when all hold:
#  1. <sha> is a merge commit and its second parent P has the same tree as <sha> (the merge added nothing);
#  2. the push did not touch an input of a heavy job's cache key (CACHE_INPUTS), so main still saves fresh caches;
#  3. ci.yml has a completed, successful run for head_sha P that was heavy: a pull_request run whose head branch is
#     flow/batch-* (the only PRs that are heavy without a label), or a push run. A dispatch run is not trusted: its
#     mode input (check, model) can skip the heavy jobs and the runs API does not show it.
#     The runs API returns each run at its latest attempt, so a green rerun counts and a red first attempt does not.
set -u
repo=${1:?repo}
sha=${2:?sha}

run() { echo "run $*"; exit 0; }

parents=$(git rev-list --parents -n 1 "$sha" 2>/dev/null) || run "cannot read $sha"
set -- $parents
[ $# -eq 3 ] || run "not a merge commit"
p1=$2
p2=$3
[ "$(git rev-parse "$sha^{tree}")" = "$(git rev-parse "$p2^{tree}")" ] || run "merge tree differs from its second parent $p2"

# Cargo.toml and .cargo/config* feed rust-cache's key; ci.yml itself changes how the jobs run.
CACHE_INPUTS='(^|/)(Cargo\.lock|Cargo\.toml|Package\.swift|Package\.resolved|package-lock\.json|rust-toolchain\.toml)$|(^|/)\.cargo/config|^\.github/workflows/ci\.yml$'
changed=$(git diff --name-only "$p1" "$sha") || run "cannot diff $p1..$sha"
hit=$(printf '%s\n' "$changed" | grep -E "$CACHE_INPUTS" | head -1)
[ -z "$hit" ] || run "cache-key input changed ($hit), main saves caches"

out=$(gh api "repos/$repo/actions/workflows/ci.yml/runs?head_sha=$p2&status=completed&per_page=100" \
  --jq '[.workflow_runs[] | select(.conclusion == "success") | select((.event == "pull_request" and (.head_branch | startswith("flow/batch-"))) or .event == "push") | .html_url] | first // ""' 2>/dev/null) \
  || run "API error"
[ -n "$out" ] || run "no green heavy ci run for $p2"
# Only a run URL of this repo is proof; anything else (a stray message) is not.
printf '%s' "$out" | grep -Eq "^https://github\.com/$repo/actions/runs/[0-9]+$" || run "unexpected API answer"
echo "skip proved by $out (tree identical to $p2)"
