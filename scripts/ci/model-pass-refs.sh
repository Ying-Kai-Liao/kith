#!/usr/bin/env bash
# Main's full model passes as git refs, refs/model-pass/<key> (.github/workflows/ci.yml). The Actions cache markers are
# evicted once the repo's 10 GB cache fills, and an evicted marker re-runs a full model on unchanged inputs (writer-lock,
# ~48 min); a ref is never evicted. Only a push to main writes one (job model-pass-refs), so a ref is a pass on main.
#
#   scripts/ci/model-pass-refs.sh has KEYS-FILE   KEYS-FILE holds model-keys.sh's `<marker>_key=<key>` lines; prints
#                                                 `<marker>_main=true` for each key with a ref, and
#                                                 `<marker>_main_s<N>of<M>=true` for each shard key <key>-s<N>of<M> with one.
#                                                 A failed look-up prints nothing (the cache markers still count; a miss
#                                                 runs the full rows, never skips them).
#   scripts/ci/model-pass-refs.sh save KEY...     points refs/model-pass/KEY at $GITHUB_SHA ($GITHUB_REPOSITORY, GH_TOKEN
#                                                 with contents: write); a ref that already exists is left as it is.
set -uo pipefail

case "${1:-}" in
  has)
    refs=$(git ls-remote origin 'refs/model-pass/*') || { echo "::warning::model-pass-refs: git ls-remote failed; only the cache markers count" >&2; exit 0; }
    names=$(printf '%s\n' "$refs" | sed -n 's|^[0-9a-f]*[[:space:]]*refs/model-pass/||p')
    while IFS='=' read -r var key; do
      [[ $var == *_key && -n $key ]] || continue
      m=${var%_key}
      while IFS= read -r r; do
        [[ -n $r ]] || continue
        if [[ $r == "$key" ]]; then echo "${m}_main=true"
        elif [[ ${r:0:${#key}} == "$key" && ${r:${#key}} =~ ^-s([0-9]+)of([0-9]+)$ ]]; then
          echo "${m}_main_s${BASH_REMATCH[1]}of${BASH_REMATCH[2]}=true"
        fi
      done <<<"$names"
    done < "$2"
    ;;
  save)
    shift
    : "${GITHUB_REPOSITORY:?}" "${GITHUB_SHA:?}"
    failed=0
    for key in "$@"; do
      if out=$(gh api -X POST "repos/$GITHUB_REPOSITORY/git/refs" -f "ref=refs/model-pass/$key" -f "sha=$GITHUB_SHA" 2>&1); then
        echo "saved refs/model-pass/$key at $GITHUB_SHA"
      elif printf '%s\n' "$out" | grep -q 'Reference already exists'; then
        echo "kept refs/model-pass/$key (already there)"
      else
        echo "::error::model-pass-refs: could not save refs/model-pass/$key: $out"; failed=1
      fi
    done
    exit "$failed"
    ;;
  *) echo "usage: $0 has KEYS-FILE | save KEY..." >&2; exit 2 ;;
esac
