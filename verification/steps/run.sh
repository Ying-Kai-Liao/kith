#!/usr/bin/env bash
# Model-checks the kernel's service steps and the steps broker (Steps.tla) with TLC. Same tools, same cache as
# verification/threads/run.sh (which this asks where Java and the pinned tla2tools.jar are).
#
#   verification/steps/run.sh          the `ci` rows of checks.tsv (seconds each)
#   verification/steps/run.sh --full   every row (the passing rows take minutes each and a few GB of disk)
#   verification/steps/run.sh --list   the rows
#   verification/steps/run.sh --show CFG   one row, with TLC's full output (the counterexample)
#
# Each row is one cfgs/<name>.cfg: the design switches, the bounds, and the invariants it checks.
# Exit 0 only when every row run came out as checks.tsv expects.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

rows() { grep -v '^#' "$HERE/checks.tsv" | grep -v '^$'; }
if [[ ${1:-} == --list ]]; then rows; exit 0; fi

{ read -r JAVA; read -r JAR; } < <("$HERE/../threads/run.sh" --tools)

one() {   # one CFG WANT
  local work out res states
  work=$(mktemp -d "${TMPDIR:-/tmp}/kith-verify-steps.XXXXXX")
  mkdir -p "$work/tmp"
  out=$( ( cd "$HERE" && "$JAVA" -Djava.io.tmpdir="$work/tmp" -XX:+UseParallelGC -Xmx2g -cp "$JAR" tlc2.TLC \
      -workers "${WORKERS:-2}" -deadlock -metadir "$work/states" -config "cfgs/$1.cfg" Steps.tla 2>&1 ) || true )
  rm -rf "$work"
  [[ -n ${SHOW:-} ]] && echo "$out"
  if grep -q 'No error has been found' <<<"$out"; then res=pass
  elif grep -Eq 'Invariant .* is violated' <<<"$out"; then res=fail
  else res=error; echo "$out" | tail -5 >&2; fi
  states=$(sed -n 's/^[0-9]* states generated, \([0-9]*\) distinct states found.*/\1/p' <<<"$out" | head -1)
  printf '%-20s %-5s %-5s %s\n' "$1" "$2" "$res" "${states:--}"
  [[ $res == "$2" ]]
}

if [[ ${1:-} == --show ]]; then
  row=$(rows | awk -F'\t' -v c="${2:-}" '$1 == c' | head -1)
  [[ -n $row ]] || { echo "run.sh: no row $2 in checks.tsv" >&2; exit 2; }
  IFS=$'\t' read -r c want _ <<<"$row"
  SHOW=1 one "$c" "$want"; exit
fi

full=0; [[ ${1:-} == --full ]] && full=1
bad=0
printf '%-20s %-5s %-5s %s\n' CFG WANT GOT STATES
while IFS=$'\t' read -r c want when; do
  [[ $when == ci || $full == 1 ]] || continue
  one "$c" "$want" || bad=1
done < <(rows)
if (( bad )); then echo "RESULT: differs from checks.tsv"; exit 1; fi
echo "RESULT: every row as expected"
