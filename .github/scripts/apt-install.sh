#!/usr/bin/env bash
# apt-get install on a GitHub Ubuntu runner, after dropping the image's packages.microsoft.com source. Nothing here
# installs from it, and its InRelease has answered 403 ("no longer signed") on ubuntu 26.04, which fails apt-get update
# and with it the job (CI flake F36, 7+ hits 2026-12-11..14).
#
#   .github/scripts/apt-install.sh PACKAGE...
set -euo pipefail
# grep exits 1 when no source names it (an image without it): under pipefail that must not end the script.
{ grep -rlZ 'packages\.microsoft\.com' /etc/apt/sources.list.d/ 2>/dev/null || true; } | xargs -0 -r sudo rm -f --
sudo apt-get update
sudo apt-get install -y --no-install-recommends "$@"
