#!/bin/sh
# Fails when a packaged kith bin folder lacks a program every install needs beside kith: kith-stub (the conversation
# lock) and kith-holder (the process holder Writer mode connects to). kith-tts is optional (Apple silicon only).
#
#   scripts/check-bin-dir.sh <bin-dir> [extra-name...]     the release tarball's bin/, the Mac app's Resources/kith/bin
#
# Extra names are required too. The release tarball passes kith-shoot (the Feed's page-picture helper); the Mac app's CLI
# folder does not, because the app keeps kith-shoot in Resources/kith-shoot instead.
set -eu
[ $# -ge 1 ] || { sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
dir=$1; shift
missing=
for n in kith kith-stub kith-holder "$@"; do
  [ -f "$dir/$n" ] && [ -x "$dir/$n" ] || missing="$missing $n"
done
[ -z "$missing" ] || { echo "check-bin-dir: $dir lacks:$missing" >&2; exit 1; }
echo "check-bin-dir: $dir has kith, kith-stub, kith-holder${*:+ and $*}"
