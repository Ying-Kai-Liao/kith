#!/usr/bin/env bash
# Model-checks team agents (Team.tla: the lead's lane, delivery, the sweep, Stop, a person joining, a host restart) with TLC.
# Same tools, same cache as verification/threads/run.sh (which this asks where Java and the pinned tla2tools.jar are).
#
#   verification/team/run.sh                       every row of checks.tsv: variant x property, expected pass/fail
#   verification/team/run.sh --list                the rows
#   verification/team/run.sh --show VARIANT PROP   one row, with TLC's full output (the counterexample)
#
# Exit 0 only when every row came out as checks.tsv expects. A row that changes is the signal to read the skill
# (.claude/skills/team-agents/SKILL.md), not to edit the table.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# run_tlc CFG PROPERTY -> TLC's output. PROPERTY "all" keeps the cfg's checks; a name keeps only that one.
run_tlc() {
  local work; work=$(mktemp -d "${TMPDIR:-/tmp}/kith-verify-team.XXXXXX")
  mkdir -p "$work/tmp"
  if [[ $2 == all ]]; then cp "$HERE/$1" "$work/Team.cfg"
  else
    local kind
    kind=$(awk -v n="$2" '$2 == n && ($1 == "INVARIANT" || $1 == "PROPERTY") { print $1; exit }' "$HERE/$1")
    [[ -n $kind ]] || { echo "run.sh: $1 does not check $2" >&2; rm -rf "$work"; return 2; }
    { grep -v '^\(INVARIANT\|PROPERTY\) ' "$HERE/$1"; echo "$kind $2"; } > "$work/Team.cfg"
  fi
  ( cd "$HERE" && "$JAVA" -Djava.io.tmpdir="$work/tmp" -XX:+UseParallelGC -Xmx512m -cp "$JAR" tlc2.TLC -workers 1 \
      -deadlock -metadir "$work/states" -config "$work/Team.cfg" Team.tla 2>&1 ) || true
  rm -rf "$work"
}

verdict() {   # reads TLC output; prints pass | fail | error
  local out; out=$(cat)
  if grep -q 'No error has been found' <<<"$out"; then echo pass
  elif grep -Eq 'Invariant .* is violated|Action property .* is violated|Temporal properties were violated' <<<"$out"; then echo fail
  else echo error; fi
}

if [[ ${1:-} == --list ]]; then grep -v '^#' "$HERE/checks.tsv" | grep -v '^$'; exit 0; fi

{ read -r JAVA; read -r JAR; } < <("$HERE/../threads/run.sh" --tools)

case "${1:-}" in
  --one)   # internal: one row, run in parallel (variant cfg property expected)
    shift
    out=$(run_tlc "$2" "$3"); res=$(verdict <<<"$out")
    states=$(sed -n 's/^[0-9]* states generated, \([0-9]*\) distinct states found.*/\1/p' <<<"$out" | head -1)
    [[ $res != error ]] || echo "run.sh: TLC gave no verdict for $1 $3: $(grep -m1 -i 'error\|exception' <<<"$out")" >&2
    echo "$1|$3|$4|$res|${states:--}"
    [[ $res == "$4" ]]
    exit $? ;;
  --show)
    cfg=$(awk -F'\t' -v v="${2:-}" -v p="${3:-}" '$1 == v && $3 == p { print $2 }' "$HERE/checks.tsv" | head -1)
    [[ -n $cfg ]] || { echo "run.sh: no row ${2:-} ${3:-} in checks.tsv" >&2; exit 2; }
    run_tlc "$cfg" "$3"; exit 0 ;;
esac

cores=$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)
jobs=$(( cores > 4 ? 4 : cores ))
res=$(mktemp "${TMPDIR:-/tmp}/kith-verify-team-res.XXXXXX")
start=$(date +%s)
grep -v '^#' "$HERE/checks.tsv" | grep -v '^$' \
  | tr '\t\n' '\0\0' \
  | xargs -0 -n 4 -P "$jobs" "${BASH_SOURCE[0]}" --one 2>&1 | tee "$res" || true   # tee: each row shows as it finishes

bad=0
printf '%-28s %-24s %-6s %-6s %s\n' VARIANT PROPERTY WANT GOT STATES
while IFS='|' read -r v p want got st; do
  mark=ok; [[ $want == "$got" ]] || { mark=MISMATCH; bad=1; }
  printf '%-28s %-24s %-6s %-6s %-9s %s\n' "$v" "$p" "$want" "$got" "$st" "$([[ $mark == ok ]] || echo "<-- $mark")"
done < <(grep '|' "$res" | sort)
rows=$(grep -v '^#' "$HERE/checks.tsv" | grep -vc '^$' || true)
got_rows=$(grep -c '|' "$res" || true)
[[ $got_rows -eq $rows ]] || { echo "run.sh: only $got_rows of $rows rows reported; see: run.sh --show VARIANT PROPERTY"; grep -v '|' "$res" || true; bad=1; }
rm -f "$res"
echo "$rows rows in $(( $(date +%s) - start ))s"
if (( bad )); then echo "RESULT: differs from checks.tsv"; exit 1; fi
echo "RESULT: every row as expected"
