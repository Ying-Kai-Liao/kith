#!/usr/bin/env bash
# Model-checks a connect card's settle against a disconnect of the app, a no and the deadline (ConnectSettle.tla) with
# TLC. Same tools, same cache as verification/threads/run.sh (which this asks where Java and the pinned tla2tools.jar are).
#
#   verification/connect-settle/run.sh          every row of checks.tsv: variant x property, expected pass/fail
#   verification/connect-settle/run.sh --list   the rows
#   verification/connect-settle/run.sh --show VARIANT PROPERTY   one row, with TLC's full output (the counterexample)
#
# Exit 0 only when every row came out as checks.tsv expects.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# variant -> "UseClaim ClaimNotOwed MarkGranting CheckAtGrant Compensate DurableG0 RefuseOwed CrashPossible"
# design: cards/connect.rs as agreed (architect 2026-12-18). refuse-only: what removal.rs gives with no settle rules.
switches() {
  case $1 in
    design)           echo "TRUE TRUE TRUE TRUE TRUE TRUE TRUE TRUE" ;;
    compensate-only)  echo "TRUE TRUE TRUE FALSE TRUE TRUE TRUE TRUE" ;;
    no-claim)         echo "FALSE TRUE TRUE TRUE TRUE TRUE TRUE TRUE" ;;
    claim-while-owed) echo "TRUE FALSE TRUE TRUE TRUE TRUE TRUE TRUE" ;;
    no-granting-mark) echo "TRUE TRUE FALSE TRUE TRUE TRUE TRUE TRUE" ;;
    no-compensate)    echo "TRUE TRUE TRUE TRUE FALSE TRUE TRUE TRUE" ;;
    no-durable)       echo "TRUE TRUE TRUE TRUE TRUE FALSE TRUE TRUE" ;;
    check-only)       echo "TRUE TRUE TRUE TRUE FALSE FALSE TRUE TRUE" ;;
    refuse-only)      echo "TRUE FALSE FALSE FALSE FALSE FALSE TRUE TRUE" ;;
    *) echo "run.sh: unknown variant $1" >&2; exit 2 ;;
  esac
}

if [[ ${1:-} == --list ]]; then grep -v '^#' "$HERE/checks.tsv"; exit 0; fi

{ read -r JAVA; read -r JAR; } < <("$HERE/../threads/run.sh" --tools)

one() {   # one VARIANT KIND NAME WANT
  local work out res
  work=$(mktemp -d "${TMPDIR:-/tmp}/kith-verify-connect.XXXXXX")
  read -r claim notowed marking check comp durable refuse crash < <(switches "$1")
  mkdir -p "$work/tmp"
  {
    echo "CONSTANTS"
    echo "UseClaim = $claim"
    echo "ClaimNotOwed = $notowed"
    echo "MarkGranting = $marking"
    echo "CheckAtGrant = $check"
    echo "Compensate = $comp"
    echo "DurableG0 = $durable"
    echo "RefuseOwed = $refuse"
    echo "CrashPossible = $crash"
    echo "MaxTries = 2"
    echo "MaxRetries = 1"
    echo "SPECIFICATION Spec"
    echo "$2 $3"
  } > "$work/ConnectSettle.cfg"
  out=$( ( cd "$HERE" && "$JAVA" -Djava.io.tmpdir="$work/tmp" -XX:+UseParallelGC -Xmx512m -cp "$JAR" tlc2.TLC -workers 1 \
      -deadlock -metadir "$work/states" -config "$work/ConnectSettle.cfg" ConnectSettle.tla 2>&1 ) || true )
  rm -rf "$work"
  [[ -n ${SHOW:-} ]] && echo "$out"
  if grep -q 'No error has been found' <<<"$out"; then res=pass
  elif grep -Eq 'Invariant .* is violated|Action property .* is violated|Temporal properties were violated' <<<"$out"; then res=fail
  else res=error; echo "$out" | tail -5 >&2; fi
  local states; states=$(sed -n 's/^[0-9]* states generated, \([0-9]*\) distinct states found.*/\1/p' <<<"$out" | head -1)
  printf '%-17s %-10s %-20s %-5s %-5s %s\n' "$1" "$2" "$3" "$4" "$res" "${states:--}"
  [[ $res == "$4" ]]
}

if [[ ${1:-} == --show ]]; then
  row=$(grep -v '^#' "$HERE/checks.tsv" | awk -F'\t' -v v="${2:-}" -v p="${3:-}" '$1 == v && $3 == p' | head -1)
  [[ -n $row ]] || { echo "run.sh: no row $2 $3 in checks.tsv" >&2; exit 2; }
  IFS=$'\t' read -r v k p want <<<"$row"
  SHOW=1 one "$v" "$k" "$p" "$want"; exit
fi

bad=0
printf '%-17s %-10s %-20s %-5s %-5s %s\n' VARIANT KIND PROPERTY WANT GOT STATES
while IFS=$'\t' read -r v k p want; do
  one "$v" "$k" "$p" "$want" || bad=1
done < <(grep -v '^#' "$HERE/checks.tsv" | grep -v '^$')
if (( bad )); then echo "RESULT: differs from checks.tsv"; exit 1; fi
echo "RESULT: every row as expected"
