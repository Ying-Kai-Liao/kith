#!/usr/bin/env bash
# Model-checks agent follow-ups (FollowUps.tla) with TLC. Same tools, same cache as verification/threads/run.sh (which this
# asks where Java and the pinned tla2tools.jar are).
#
#   verification/follow-ups/run.sh          every row of checks.tsv: variant x property, expected pass/fail
#   verification/follow-ups/run.sh --list   the rows
#   verification/follow-ups/run.sh --show VARIANT PROPERTY   one row, with TLC's full output (the counterexample)
#
# Exit 0 only when every row came out as checks.tsv expects.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# variant -> "AnyCaller TrustClaim DropFirst LaunchChecks MatchPowers Settle EndedSweep MarkById ChannelRoom LiveHold SlotCheck"
# `fixed` is the code. ChannelRoom is FALSE there (checks.tsv, Known gaps).
switches() {
  case $1 in
    fixed) echo "FALSE FALSE TRUE TRUE TRUE TRUE TRUE TRUE FALSE TRUE TRUE" ;;
    # the guard the code does not have yet: with it only the owner's own run creates
    channel-room) echo "FALSE FALSE TRUE TRUE TRUE TRUE TRUE TRUE TRUE TRUE TRUE" ;;
    # (ChannelRoom TRUE: without it the property fails whether or not other callers are refused)
    any-caller) echo "TRUE FALSE TRUE TRUE TRUE TRUE TRUE TRUE TRUE TRUE TRUE" ;;
    trust-claim) echo "FALSE TRUE TRUE TRUE TRUE TRUE TRUE TRUE FALSE TRUE TRUE" ;;
    # both off: the launch check alone also keeps an edited job's engine from the powers (belt and braces)
    no-match) echo "FALSE FALSE TRUE FALSE FALSE TRUE TRUE TRUE FALSE TRUE TRUE" ;;
    end-first) echo "FALSE FALSE FALSE TRUE TRUE TRUE TRUE TRUE FALSE TRUE TRUE" ;;
    no-launch-check) echo "FALSE FALSE TRUE FALSE TRUE TRUE TRUE TRUE FALSE TRUE TRUE" ;;
    no-settle) echo "FALSE FALSE TRUE TRUE TRUE FALSE TRUE TRUE FALSE TRUE TRUE" ;;
    no-ended-sweep) echo "FALSE FALSE TRUE TRUE TRUE TRUE FALSE TRUE FALSE TRUE TRUE" ;;
    mark-by-job) echo "FALSE FALSE TRUE TRUE TRUE TRUE TRUE FALSE FALSE TRUE TRUE" ;;
    no-live-hold) echo "FALSE FALSE TRUE TRUE TRUE TRUE TRUE TRUE FALSE FALSE TRUE" ;;
    any-slot) echo "FALSE FALSE TRUE TRUE TRUE TRUE TRUE TRUE FALSE TRUE FALSE" ;;
    *) echo "run.sh: unknown variant $1" >&2; exit 2 ;;
  esac
}

if [[ ${1:-} == --list ]]; then grep -v '^#' "$HERE/checks.tsv"; exit 0; fi

{ read -r JAVA; read -r JAR; } < <("$HERE/../threads/run.sh" --tools)

one() {   # one VARIANT KIND NAME WANT
  local work out res
  work=$(mktemp -d "${TMPDIR:-/tmp}/kith-verify-follow-ups.XXXXXX")
  read -r any trust dropfirst launch match settle endedsweep byid chanroom livehold slotcheck < <(switches "$1")
  mkdir -p "$work/tmp"
  {
    echo "CONSTANTS"
    echo "AnyCaller = $any"
    echo "TrustClaim = $trust"
    echo "DropFirst = $dropfirst"
    echo "LaunchChecks = $launch"
    echo "MatchPowers = $match"
    echo "Settle = $settle"
    echo "EndedSweep = $endedsweep"
    echo "MarkById = $byid"
    echo "ChannelRoom = $chanroom"
    echo "LiveHold = $livehold"
    echo "SlotCheck = $slotcheck"
    echo "MaxEdits = 1"
    echo "SPECIFICATION Spec"
    echo "$2 $3"
  } > "$work/FollowUps.cfg"
  out=$( ( cd "$HERE" && "$JAVA" -Djava.io.tmpdir="$work/tmp" -XX:+UseParallelGC -Xmx512m -cp "$JAR" tlc2.TLC -workers 1 \
      -deadlock -metadir "$work/states" -config "$work/FollowUps.cfg" FollowUps.tla 2>&1 ) || true )
  rm -rf "$work"
  [[ -n ${SHOW:-} ]] && echo "$out"
  if grep -q 'No error has been found' <<<"$out"; then res=pass
  elif grep -Eq 'Invariant .* is violated|Action property .* is violated|Temporal properties were violated' <<<"$out"; then res=fail
  else res=error; echo "$out" | tail -5 >&2; fi
  local states; states=$(sed -n 's/^[0-9]* states generated, \([0-9]*\) distinct states found.*/\1/p' <<<"$out" | head -1)
  printf '%-16s %-10s %-26s %-5s %-5s %s\n' "$1" "$2" "$3" "$4" "$res" "${states:--}"
  [[ $res == "$4" ]]
}

if [[ ${1:-} == --show ]]; then
  row=$(grep -v '^#' "$HERE/checks.tsv" | awk -F'\t' -v v="${2:-}" -v p="${3:-}" '$1 == v && $3 == p' | head -1)
  [[ -n $row ]] || { echo "run.sh: no row $2 $3 in checks.tsv" >&2; exit 2; }
  IFS=$'\t' read -r v k p want <<<"$row"
  SHOW=1 one "$v" "$k" "$p" "$want"; exit
fi

bad=0
printf '%-16s %-10s %-26s %-5s %-5s %s\n' VARIANT KIND PROPERTY WANT GOT STATES
while IFS=$'\t' read -r v k p want; do
  one "$v" "$k" "$p" "$want" || bad=1
done < <(grep -v '^#' "$HERE/checks.tsv" | grep -v '^$')
if (( bad )); then echo "RESULT: differs from checks.tsv"; exit 1; fi
echo "RESULT: every row as expected"
