#!/usr/bin/env bash
# The model-check pass keys and drift report for CI (.github/workflows/ci.yml), from verification/model-keys.tsv.
#
#   verification/model-keys.sh keys PREFIX           one line per marker, for $GITHUB_OUTPUT: <marker>_key=PREFIX-<marker>-<hash>
#                                                    (marker with - as _); hash = sha256 of `git ls-files -s` over its inputs
#   verification/model-keys.sh hash MARKER           just the hash
#   verification/model-keys.sh drift BASE MODEL...   runs verification/MODEL/drift.sh for each MODEL (a folder name) and reports
#                                                    covered code changed since SYNC. With MODEL_DRIFT_STRICT=1 (a pull
#                                                    request) a change (git diff BASE...HEAD, a move counted as delete and
#                                                    add) that touches a covered file which differs between SYNC and HEAD
#                                                    (SYNC moved or not: a SYNC moved before a later edit does not cover
#                                                    it), or that leaves SYNC where BASE had it and deletes or moves away
#                                                    one BASE covered along with its FILES line, is an ::error and exit 1,
#                                                    unless a line starting "model unchanged: MODEL[, MODEL]" in a commit
#                                                    message in BASE..HEAD or in the PR body (PR_BODY, as it was at the last
#                                                    push) names the model.
#                                                    Otherwise covered drift is a ::warning. A drift.sh that cannot run
#                                                    (exit 2) is an ::error, exit 1.
#
# The hash reads the index (what is committed or staged), so a CI checkout hashes exactly its commit.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
ROOT=$(git -C "$HERE" rev-parse --show-toplevel)
TSV=$HERE/model-keys.tsv

rows() { grep -v '^#' "$TSV" | grep -v '^$'; }
sha256() { if command -v sha256sum >/dev/null; then sha256sum | cut -d' ' -f1; else shasum -a 256 | cut -d' ' -f1; fi; }

hash_of() {   # hash_of MARKER
  local inputs listed
  inputs=$(rows | awk -F'\t' -v m="$1" '$1 == m { print $3 }')
  [[ -n $inputs ]] || { echo "model-keys.sh: no marker $1 in model-keys.tsv" >&2; exit 2; }
  # shellcheck disable=SC2086  # the inputs are space-separated pathspecs
  listed=$(git -C "$ROOT" ls-files -s -- $inputs ':(exclude)verification/*/drift.sh')
  [[ -n $listed ]] || { echo "model-keys.sh: the inputs of $1 match no file: $inputs" >&2; exit 2; }
  printf '%s\n' "$listed" | sha256
}

# files_in < a drift.sh -> the paths in its FILES list, one per line
files_in() { sed -n '/^FILES=(/,/^)/p' | sed '1d;$d' | sed -E 's/#.*//' | awk 'NF { print $1 }'; }

# covered_hits ENTRIES < touched paths -> the touched paths those FILES entries cover: an entry is a file, a folder (ends
# in /) or a glob, as drift.sh's own git diff reads them
covered_hits() {
  local t f
  while IFS= read -r t; do
    [[ -n $t ]] || continue
    while IFS= read -r f; do
      [[ -n $f ]] || continue
      # shellcheck disable=SC2053  # f is a pattern on purpose
      if [[ $t == "$f" || ( $f == */ && $t == "$f"* ) || $t == $f ]]; then echo "$t"; break; fi
    done <<<"$1"
  done
}

# listed < lines -> "a, b, c"
listed() { grep . | paste -sd, - | sed 's/,/, /g' || true; }

# sync_at REV MODEL -> the SYNC in verification/MODEL/drift.sh at REV (empty when the file is new)
sync_at() { git -C "$ROOT" show "$1:verification/$2/drift.sh" 2>/dev/null | sed -n 's/^SYNC=\([0-9a-f]*\).*/\1/p'; }

drift() {
  local base=$1; shift
  local zero=0000000000000000000000000000000000000000 touched="" bad=0 m out code sync skill hit dropped fault msgs waivers stale t
  if [[ -z $base || $base == "$zero" ]] || ! git -C "$ROOT" cat-file -e "$base^{commit}" 2>/dev/null; then
    base=$(git -C "$ROOT" merge-base origin/main HEAD 2>/dev/null || true)
  fi
  # --no-renames: a covered file moved elsewhere must show under its old path too
  [[ -z $base ]] || touched=$(git -C "$ROOT" diff --no-renames --name-only "$base...HEAD")
  # A waiver names its models: a batch PR carries every member's commits, so one change's waiver must not speak for
  # another model. It starts its line, so this gate's own error text quoted in a PR body is not one. The messages are
  # read whole first: grep -q in a pipe stops at the first hit, and pipefail loses it.
  msgs=${PR_BODY:-}$'\n'$([[ -z $base ]] || git -C "$ROOT" log --format=%B "$base..HEAD")
  waivers=$(tr '[:upper:]' '[:lower:]' <<<"$msgs" | tr -d '\r' | grep -oE '^model unchanged: *[a-z0-9-]+( *, *[a-z0-9-]+)*' \
    | sed 's/^model unchanged://' | tr ',' '\n' | tr -d ' ' || true)
  summary=${GITHUB_STEP_SUMMARY:-/dev/null}
  for m in "$@"; do
    [[ -x $HERE/$m/drift.sh ]] || { echo "::error title=model drift::no verification/$m/drift.sh"; bad=1; continue; }
    skill=$(rows | awk -F'\t' -v d="verification/$m" '{ split($3, i, " ") } i[1] == d { print $2; exit }')
    code=0; out=$("$HERE/$m/drift.sh" 2>&1) || code=$?
    if (( code > 1 )); then echo "::error title=model drift::$m: drift.sh could not run (exit $code): $out"; bad=1; continue; fi
    sync=$(sed -n 's/^SYNC=\([0-9a-f]*\).*/\1/p' "$HERE/$m/drift.sh")
    hit=$(covered_hits "$(files_in <"$HERE/$m/drift.sh")" <<<"$touched")
    # touched paths BASE covered and this FILES list no longer does: drift.sh cannot see them, so they count even at exit 0
    dropped=""
    if [[ -n $base ]] && git -C "$ROOT" cat-file -e "$base:verification/$m/drift.sh" 2>/dev/null; then
      dropped=$(covered_hits "$(git -C "$ROOT" show "$base:verification/$m/drift.sh" | files_in)" <<<"$touched" \
        | grep -Fxv -f <(printf '%s\n' "$hit") || true)
    fi
    fault=""
    if [[ ${MODEL_DRIFT_STRICT:-} == 1 && -n $base ]] && ! grep -qxF "$m" <<<"$waivers"; then
      # a touched covered file counts when it differs between SYNC and HEAD, whether or not this change moved SYNC; a dropped
      # one only when SYNC stayed (a moved SYNC is the re-read that dropped it)
      stale=$(while IFS= read -r t; do
        [[ -z $t ]] || git -C "$ROOT" diff --quiet "$sync" HEAD -- "$t" 2>/dev/null || echo "$t"
      done <<<"$hit")
      [[ $sync == "$(sync_at "$base" "$m")" ]] || dropped=""
      fault=$(printf '%s\n%s\n' "$stale" "$dropped" | listed)
    fi
    if [[ -n $fault ]]; then
      echo "::error title=model drift::$m: this change touched covered code ($fault) that differs from SYNC ${sync:0:9}. Re-read verification/$m against the code, run its run.sh, move SYNC in drift.sh (CLAUDE.md, TLA+ models). If the model still describes the code, put \"model unchanged: $m\" and why in a commit message and push (an empty commit works; re-running this job does not re-read an edited PR body). That speaks for this change only: SYNC stays behind."
      bad=1
    fi
    if (( code == 0 )); then
      echo "$m: no covered file differs from SYNC ${sync:0:9}"
      printf '### %s\nNo covered file differs from SYNC `%s`.\n\n' "$m" "${sync:0:9}" >>"$summary"
    else
      hit=$(listed <<<"$hit")
      [[ -n $fault ]] || echo "::warning title=model drift::$m: covered code changed since SYNC ${sync:0:9}; re-read the model and bump SYNC${skill:+ (CI job $skill)}. This change touched: ${hit:-none of them}"
      printf '### %s\nCovered code changed since SYNC `%s`. This change touched: %s\n\n```\n%s\n```\n\n' \
        "$m" "${sync:0:9}" "${hit:-none of them}" "$out" >>"$summary"
      echo "$out"
    fi
  done
  return "$bad"
}

case "${1:-}" in
  keys) [[ -n ${2:-} ]] || { echo "model-keys.sh: keys wants PREFIX" >&2; exit 2; }
        rows | while IFS=$'\t' read -r m _; do echo "${m//-/_}_key=$2-$m-$(hash_of "$m")"; done ;;
  hash) hash_of "${2:?model-keys.sh: hash wants MARKER}" ;;
  drift) shift; drift "$@" ;;
  *) sed -n '2,18p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
