#!/bin/bash
# Boots one iPhone simulator, installs the Dev debug build and screenshots every launch mode in light and dark.
# CI only (.github/workflows/screens.yml); run from the repo root after the build.
# Usage: apps/ios/tools/screens.sh <derived-data-dir> <out-dir> [shard] [shards]
# A mode is shot when its index in `modes` % shards == shard (default 0 of 1: every mode).
set -euo pipefail

dd="${1:?derived data dir}"
out="${2:?output dir}"
shard="${3:-0}"
shards="${4:-1}"
mkdir -p "$out"

app=$(find "$dd/Build/Products" -maxdepth 2 -name '*.app' -path '*DevDebug-iphonesimulator*' | head -n 1)
[ -n "$app" ] || { echo "no .app under $dd" >&2; exit 1; }
bundle=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Info.plist")

# A current iPhone: the newest "iPhone NN" that is not a Pro/Plus/Max/Air, else any iPhone.
udid=$(xcrun simctl list devices available -j | python3 -c '
import json, re, sys
devs = [d for runtime in json.load(sys.stdin)["devices"].values() for d in runtime if "iPhone" in d["name"]]
def rank(d):
    m = re.match(r"iPhone (\d+)$", d["name"])
    return (1, int(m.group(1))) if m else (0, 0)
print(max(devs, key=rank)["udid"])
')
echo "simulator $udid, app $bundle"
xcrun simctl boot "$udid" || true
xcrun simctl bootstatus "$udid" -b
xcrun simctl status_bar "$udid" override --time 9:41 --batteryState charged --batteryLevel 100 || true
xcrun simctl install "$udid" "$app"

# name|launch arguments. A new screen's mode is one more line here.
modes=(
  "tokens|-kithTokenGallery"
  "components|-kithComponentGallery"
  "components-bar|-kithComponentGallery -kithGallerySection bar"
  "components-avatars|-kithComponentGallery -kithGallerySection avatars"
  "components-rows|-kithComponentGallery -kithGallerySection rows"
  "components-thread|-kithComponentGallery -kithGallerySection thread"
  "components-cards|-kithComponentGallery -kithGallerySection cards"
  "components-dock|-kithComponentGallery -kithGallerySection dock"
  "demo-crew|-kithDemoScreens crew"
  "demo-you|-kithDemoScreens you"
  "demo-page-kit|-kithDemoScreens page-kit"
  "demo-usage|-kithDemoScreens usage"
  "demo-routines|-kithDemoScreens routines"
  "demo-crew-typing|-kithDemoScreens crew-typing"
  "demo-crew-people|-kithDemoScreens crew-people"
  "demo-feed|-kithDemoScreens feed"
  "demo-chat|-kithDemoScreens chat"
  "demo-asks-feed|-kithDemoScreens asks-feed"
  "demo-asks-sheet|-kithDemoScreens asks-sheet"
  "demo-asks-invite|-kithDemoScreens asks-invite"
  "demo-invitee-group-add|-kithDemoScreens invitee-group-add"
  "demo-invitee-group-invite|-kithDemoScreens invitee-group-invite"
  "demo-invitee-group-asked|-kithDemoScreens invitee-group-asked"
  "demo-room-invite|-kithDemoScreens room-invite"
  "demo-asks-key|-kithDemoScreens asks-key"
  "demo-asks-chat|-kithDemoScreens asks-chat"
  "demo-asks-work|-kithDemoScreens asks-work"
  "demo-invitee-work|-kithDemoScreens invitee-work"
  "demo-invitee-work-empty|-kithDemoScreens invitee-work-empty"
  "demo-invitee-work-unreachable|-kithDemoScreens invitee-work-unreachable"
  "demo-work-bound|-kithDemoScreens work-bound"
  "demo-work-release|-kithDemoScreens work-release"
  "demo-work-release-end|-kithDemoScreens work-release-end"
  "demo-asks-answered|-kithDemoScreens asks-answered"
  "demo-asks-empty|-kithDemoScreens asks-empty"
  "demo-asks-empty-work|-kithDemoScreens asks-empty-work"
  "demo-asks-invitee|-kithDemoScreens asks-invitee"
  "demo-asks-key-keyboard|-kithDemoScreens asks-key-keyboard"
  "demo-news|-kithDemoScreens news"
  "demo-fold|-kithDemoScreens fold"
  "demo-settings|-kithDemoScreens settings"
  "demo-computers|-kithDemoScreens computers"
  "demo-account|-kithDemoScreens account"
  "demo-account-devices|-kithDemoScreens account-devices"
  "demo-settings-problem|-kithDemoScreens problem"
  "demo-widgets|-kithDemoScreens widgets"
  "demo-agent|-kithDemoScreens agent"
  "demo-agent-memory|-kithDemoScreens agent-memory"
  "demo-agent-settings|-kithDemoScreens agent-settings"
  "demo-agent-advanced|-kithDemoScreens agent-advanced"
  "demo-agent-permissions|-kithDemoScreens agent-permissions"
  "demo-agent-keys|-kithDemoScreens agent-keys"
  "demo-keys-access|-kithDemoScreens keys-access"
  "demo-keys-key|-kithDemoScreens keys-key"
  "demo-keys-replace|-kithDemoScreens keys-replace"
  "demo-keys-states|-kithDemoScreens keys-states"
  "demo-keys-board|-kithDemoScreens keys-board"
  "demo-keys-list|-kithDemoScreens keys-list"
  "demo-keys-accounts|-kithDemoScreens keys-accounts"
  "demo-keys-connector|-kithDemoScreens keys-connector"
  "demo-keys-connector-signedout|-kithDemoScreens keys-connector-signedout"
  "demo-extensions|-kithDemoScreens extensions"
  "demo-extensions-installed|-kithDemoScreens installed"
  "demo-extensions-skills|-kithDemoScreens extensions-skills"
  "demo-extensions-connectors|-kithDemoScreens extensions-connectors"
  "demo-who-can-use|-kithDemoScreens who-can-use"
  "demo-composio-apps|-kithDemoScreens composio-apps"
  "demo-composio-connect|-kithDemoScreens composio-connect"
  "demo-composio-connect-fields|-kithDemoScreens composio-connect-fields"
  "demo-composio-connected|-kithDemoScreens composio-connected"
  "demo-composio-manage|-kithDemoScreens composio-manage"
  "demo-composio-manage-signedout|-kithDemoScreens composio-manage-signedout"
  "demo-agent-connectors|-kithDemoScreens agent-connectors"
  "demo-room-turns|-kithDemoScreens room-turns"
  "demo-room-working|-kithDemoScreens room-working"
  "demo-room-stopped|-kithDemoScreens room-stopped"
  "demo-room-spent|-kithDemoScreens room-spent"
  "demo-room-add|-kithDemoScreens room-add"
  "demo-room-grok|-kithDemoScreens room-grok"
  "demo-room-info|-kithDemoScreens room-info"
  "demo-call|-kithDemoScreens call"
  "demo-incoming-call|-kithDemoScreens incoming-call"
  "pairing-welcome|-kithDemoScreens pairing-welcome"
  "pairing-scan|-kithDemoScreens pairing-scan"
  "pairing-install|-kithDemoScreens pairing-install"
  "pairing-success|-kithDemoScreens pairing-success"
  "pairing-error|-kithDemoScreens pairing-error"
)

mine=0
for i in "${!modes[@]}"; do [ $((i % shards)) -eq "$shard" ] && mine=$((mine + 1)); done
echo "shard $shard of $shards: $mine of ${#modes[@]} modes"

for appearance in light dark; do
  xcrun simctl ui "$udid" appearance "$appearance"
  for i in "${!modes[@]}"; do
    [ $((i % shards)) -eq "$shard" ] || continue
    mode="${modes[$i]}"
    name="${mode%%|*}"
    args="${mode#*|}"
    xcrun simctl terminate "$udid" "$bundle" 2>/dev/null || true
    # shellcheck disable=SC2086
    xcrun simctl launch "$udid" "$bundle" $args >/dev/null
    sleep 5
    xcrun simctl io "$udid" screenshot "$out/ios-$name-$appearance.png"
  done
done
