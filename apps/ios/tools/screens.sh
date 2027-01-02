#!/bin/bash
# Boots one iPhone simulator, installs the Dev debug build and screenshots every launch mode in light and dark.
# CI only (.github/workflows/screens.yml); run from the repo root after the build.
# Usage: apps/ios/tools/screens.sh <derived-data-dir> <out-dir> [shard] [shards]
# A mode is shot when its index in `modes` % shards == shard (default 0 of 1: every mode).
# Env: SCREENS = mode names (space or comma separated, "demo-" prefix optional; empty = every mode),
#      APPEARANCE = light (default) | dark | both.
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
# The first keyboard of a fresh simulator shows a "Speed up your typing" intro that covers the screen; mark it seen.
for key in DidShowContinuousPathIntroduction KeyboardDidShowProductivityTutorial DidShowGestureKeyboardIntroduction; do
  xcrun simctl spawn "$udid" defaults write com.apple.keyboard.preferences "$key" -bool true || true
done
xcrun simctl spawn "$udid" defaults write com.apple.keyboard.preferences KeyboardContinuousPathEnabled -bool false || true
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
  "components-pages|-kithComponentGallery -kithGallerySection pages"
  "demo-crew|-kithDemoScreens crew"
  "demo-you|-kithDemoScreens you"
  "demo-you-scrolled|-kithDemoScreens you-scrolled"
  "demo-you-computer|-kithDemoScreens you-computer"
  "demo-you-switch|-kithDemoScreens you-switch"
  "demo-you-switch-add|-kithDemoScreens you-switch-add"
  "demo-you-signout|-kithDemoScreens you-signout"
  "demo-you-bots|-kithDemoScreens you-bots"
  "demo-you-name|-kithDemoScreens you-name"
  "demo-you-noname|-kithDemoScreens you-noname"
  "demo-you-name-edit|-kithDemoScreens you-name-edit"
  "demo-you-name-failed|-kithDemoScreens you-name-failed"
  "demo-invitee-you-noname|-kithDemoScreens invitee-you-noname"
  "demo-invitee-you|-kithDemoScreens invitee-you"
  "demo-invitee-you-sharer|-kithDemoScreens invitee-you-sharer"
  "demo-invitee-leave-confirm|-kithDemoScreens invitee-leave-confirm"
  "demo-invitee-leave-leaving|-kithDemoScreens invitee-leave-leaving"
  "demo-invitee-leave-failed|-kithDemoScreens invitee-leave-failed"
  "demo-invitee-leave-partial|-kithDemoScreens invitee-leave-partial"
  "demo-invitee-leave-toast|-kithDemoScreens invitee-leave-toast"
  "demo-invitee-accounts-none|-kithDemoScreens invitee-accounts-none"
  "demo-invitee-accounts-connect|-kithDemoScreens invitee-accounts-connect"
  "demo-invitee-accounts-waiting|-kithDemoScreens invitee-accounts-waiting"
  "demo-invitee-accounts-toolong|-kithDemoScreens invitee-accounts-toolong"
  "demo-invitee-accounts-done|-kithDemoScreens invitee-accounts-done"
  "demo-invitee-accounts-done-refused|-kithDemoScreens invitee-accounts-done-refused"
  "demo-invitee-accounts-done-none|-kithDemoScreens invitee-accounts-done-none"
  "demo-invitee-accounts-failed|-kithDemoScreens invitee-accounts-failed"
  "demo-invitee-accounts-row-failed|-kithDemoScreens invitee-accounts-row-failed"
  "demo-invitee-accounts-connecting|-kithDemoScreens invitee-accounts-connecting"
  "demo-invitee-accounts-connected|-kithDemoScreens invitee-accounts-connected"
  "demo-invitee-accounts-signedout|-kithDemoScreens invitee-accounts-signedout"
  "demo-invitee-accounts-page-connecting|-kithDemoScreens invitee-accounts-page-connecting"
  "demo-invitee-accounts-page-failed|-kithDemoScreens invitee-accounts-page-failed"
  "demo-invitee-accounts-page-missing|-kithDemoScreens invitee-accounts-page-missing"
  "demo-invitee-accounts-page-off|-kithDemoScreens invitee-accounts-page-off"
  "demo-invitee-accounts-you-connecting|-kithDemoScreens invitee-accounts-you-connecting"
  "demo-invitee-accounts-you-signedout|-kithDemoScreens invitee-accounts-you-signedout"
  "demo-invitee-accounts-you-off|-kithDemoScreens invitee-accounts-you-off"
  "demo-invitee-accounts-off|-kithDemoScreens invitee-accounts-off"
  "demo-invitee-accounts-page|-kithDemoScreens invitee-accounts-page"
  "demo-invitee-accounts-page-signedout|-kithDemoScreens invitee-accounts-page-signedout"
  "demo-invitee-accounts-you|-kithDemoScreens invitee-accounts-you"
  "demo-share-accounts-off|-kithDemoScreens share-accounts-off"
  "demo-share-accounts-on|-kithDemoScreens share-accounts-on"
  "demo-share-accounts-page|-kithDemoScreens share-accounts-page"
  "demo-share-accounts-confirm|-kithDemoScreens share-accounts-confirm"
  "demo-share-accounts-failed|-kithDemoScreens share-accounts-failed"
  "demo-share-routines-off|-kithDemoScreens share-routines-off"
  "demo-share-routines-on|-kithDemoScreens share-routines-on"
  "demo-share-routines-page|-kithDemoScreens share-routines-page"
  "demo-share-routines-page-off|-kithDemoScreens share-routines-page-off"
  "demo-share-routines-failed|-kithDemoScreens share-routines-failed"
  "demo-share-routines-stop|-kithDemoScreens share-routines-stop"
  "demo-share-routines-large|-kithDemoScreens share-routines-page-off -UIPreferredContentSizeCategoryName UICTContentSizeCategoryAccessibilityL"
  "demo-person-accounts|-kithDemoScreens person-accounts"
  "demo-person-mute|-kithDemoScreens person-mute"
  "demo-person-muted|-kithDemoScreens person-muted"
  "demo-person-name|-kithDemoScreens person-name"
  "demo-person-name-guest|-kithDemoScreens person-name-guest"
  "demo-page-kit|-kithDemoScreens page-kit"
  "demo-page-host-a|-kithDemoScreens page-host-a"
  "demo-page-host-b|-kithDemoScreens page-host-b"
  "demo-page-host-c|-kithDemoScreens page-host-c"
  "demo-page-host-diagram|-kithDemoScreens page-host-diagram"
  "demo-inner-page|-kithDemoScreens inner-page"
  "demo-inner-page-root|-kithDemoScreens inner-page-root"
  "demo-inner-page-one|-kithDemoScreens inner-page-one"
  "demo-inner-page-thing|-kithDemoScreens inner-page-thing"
  "demo-inner-page-times|-kithDemoScreens inner-page-times"
  "demo-inner-page-states|-kithDemoScreens inner-page-states"
  "demo-usage|-kithDemoScreens usage"
  "demo-done-marks|-kithDemoScreens done-marks"
  "demo-limit-cards|-kithDemoScreens limit-cards"
  "demo-connect-signin|-kithDemoScreens connect-signin"
  "demo-connect-grant|-kithDemoScreens connect-grant"
  "demo-connect-connecting|-kithDemoScreens connect-connecting"
  "demo-connect-connected|-kithDemoScreens connect-connected"
  "demo-connect-failed|-kithDemoScreens connect-failed"
  "demo-connect-notnow|-kithDemoScreens connect-notnow"
  "demo-follow-up-chip|-kithDemoScreens follow-up-chip"
  "demo-routines|-kithDemoScreens routines"
  "demo-routine-one|-kithDemoScreens routines -kithRoutine morning-brief"
  "demo-routine-paused|-kithDemoScreens routines -kithRoutine weekly-review"
  "demo-routine-failed|-kithDemoScreens routines -kithRoutine backup-check"
  "demo-routine-event|-kithDemoScreens routines -kithRoutine deploy-check"
  "demo-routine-paused-row|-kithDemoScreens routines -kithRoutine paused-row"
  "demo-routine-event-runs|-kithDemoScreens routines -kithRoutine deploy-check -kithRoutineScroll end"
  "demo-routine-bottom|-kithDemoScreens routines -kithRoutine backup-check -kithRoutineScroll end"
  "demo-routine-new|-kithDemoScreens routines -kithRoutine new"
  "demo-routine-when|-kithDemoScreens routines -kithRoutine when"
  "demo-reply-group-new-session|-kithDemoScreens reply-group-new-session"
  "demo-crew-typing|-kithDemoScreens crew-typing"
  "demo-crew-people|-kithDemoScreens crew-people"
  "demo-feed|-kithDemoScreens feed"
  "demo-chat|-kithDemoScreens chat"
  "demo-feed-page|-kithDemoScreens feed-page"
  "demo-feed-page-noshot|-kithDemoScreens feed-page-noshot"
  "demo-feed-page-failed|-kithDemoScreens feed-page-failed"
  "demo-feed-open-message|-kithDemoScreens feed-open-message"
  "demo-feed-message-gone|-kithDemoScreens feed-message-gone"
  "demo-feed-open-room|-kithDemoScreens feed-open-room"
  "demo-feed-link|-kithDemoScreens feed-link"
  "demo-feed-blocks|-kithDemoScreens feed-blocks"
  "demo-asks-feed|-kithDemoScreens asks-feed"
  "demo-asks-sheet|-kithDemoScreens asks-sheet"
  "demo-asks-invite|-kithDemoScreens asks-invite"
  "demo-invitee-group|-kithDemoScreens invitee-group"
  "demo-invitee-group-add|-kithDemoScreens invitee-group-add"
  "demo-invitee-group-invite|-kithDemoScreens invitee-group-invite"
  "demo-invitee-group-asked|-kithDemoScreens invitee-group-asked"
  "demo-invitee-group-unsent|-kithDemoScreens invitee-group-unsent"
  "demo-invitee-welcome-group|-kithDemoScreens invitee-welcome-group"
  "demo-invitee-welcome-agent|-kithDemoScreens invitee-welcome-agent"
  "demo-invitee-invite|-kithDemoScreens invitee-invite"
  "demo-invitee-name|-kithDemoScreens invitee-name"
  "demo-invitee-name-filled|-kithDemoScreens invitee-name-filled"
  "demo-invitee-name-skip|-kithDemoScreens invitee-name-skip"
  "demo-invitee-name-no-photos|-kithDemoScreens invitee-name-no-photos"
  "demo-invitee-wait|-kithDemoScreens invitee-wait"
  "demo-invitee-used|-kithDemoScreens invitee-used"
  "demo-invitee-used-in|-kithDemoScreens invitee-used-in"
  "demo-invitee-used-other|-kithDemoScreens invitee-used-other"
  "demo-invitee-signin-error|-kithDemoScreens invitee-signin-error"
  "demo-room-invite|-kithDemoScreens room-invite"
  "demo-room-people|-kithDemoScreens room-people"
  "demo-room-people-info|-kithDemoScreens room-people-info"
  "demo-room-people-list|-kithDemoScreens room-people-list"
  "demo-room-people-reply|-kithDemoScreens room-people-reply"
  "demo-room-people-notice|-kithDemoScreens room-people-notice"
  "demo-room-people-notice-after|-kithDemoScreens room-people-notice-after"
  "demo-invitee-group-people|-kithDemoScreens invitee-group-people"
  "demo-invitee-group-people-info|-kithDemoScreens invitee-group-people-info"
  "demo-invitee-group-people-card|-kithDemoScreens invitee-group-people-card"
  "demo-invitee-group-people-list|-kithDemoScreens invitee-group-people-list"
  "demo-invitee-group-people-alerts|-kithDemoScreens invitee-group-people-alerts"
  "demo-invitee-group-people-info-muted|-kithDemoScreens invitee-group-people-info-muted"
  "demo-invitee-group-people-notice|-kithDemoScreens invitee-group-people-notice"
  "demo-invitee-group-people-notice-after|-kithDemoScreens invitee-group-people-notice-after"
  "demo-asks-key|-kithDemoScreens asks-key"
  "demo-asks-chat|-kithDemoScreens asks-chat"
  "demo-task-owner|-kithDemoScreens task-owner"
  "demo-task-owner-open|-kithDemoScreens task-owner-open"
  "demo-task-invitee|-kithDemoScreens task-invitee"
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
  "demo-machine|-kithDemoScreens machine"
  "demo-widgets|-kithDemoScreens widgets"
  "demo-widgets-scrolled|-kithDemoScreens widgets-scrolled"
  "demo-agent|-kithDemoScreens agent"
  "demo-agent-memory|-kithDemoScreens agent-memory"
  "demo-agent-memory-history|-kithDemoScreens agent-memory-history"
  "demo-person-memory|-kithDemoScreens person-memory"
  "demo-person-memory-empty|-kithDemoScreens person-memory-empty"
  "demo-agent-settings|-kithDemoScreens agent-settings"
  "demo-agent-advanced|-kithDemoScreens agent-advanced"
  "demo-agent-permissions|-kithDemoScreens agent-permissions"
  "demo-agent-keys|-kithDemoScreens agent-keys"
  "demo-agent-keys-give|-kithDemoScreens agent-keys-give"
  "demo-agent-keys-new|-kithDemoScreens agent-keys-new"
  "demo-agent-topics|-kithDemoScreens agent-topics"
  "demo-agent-people|-kithDemoScreens agent-people"
  "demo-agent-routines|-kithDemoScreens agent-routines"
  "demo-keys-access|-kithDemoScreens keys-access"
  "demo-keys-key|-kithDemoScreens keys-key"
  "demo-keys-replace|-kithDemoScreens keys-replace"
  "demo-keys-states|-kithDemoScreens keys-states"
  "demo-keys-board|-kithDemoScreens keys-board"
  "demo-keys-list|-kithDemoScreens keys-list"
  "demo-keys-empty|-kithDemoScreens keys-empty"
  "demo-keys-error|-kithDemoScreens keys-error"
  "demo-keys-accounts|-kithDemoScreens keys-accounts"
  "demo-keys-connector|-kithDemoScreens keys-connector"
  "demo-keys-connector-signedout|-kithDemoScreens keys-connector-signedout"
  "demo-keys-connector-oauth|-kithDemoScreens keys-connector-oauth"
  "demo-keys-keychain|-kithDemoScreens keys-keychain"
  "demo-keys-onepassword|-kithDemoScreens keys-onepassword"
  "demo-keys-managers|-kithDemoScreens keys-managers"
  "demo-keys-claude|-kithDemoScreens keys-claude"
  "demo-keys-service|-kithDemoScreens keys-service"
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
  "demo-agent-end|-kithDemoScreens agent-end"
  "demo-agent-hidden|-kithDemoScreens agent-hidden"
  "demo-agent-delete-confirm|-kithDemoScreens agent-delete-confirm"
  "demo-room-turns|-kithDemoScreens room-turns"
  "demo-room-working|-kithDemoScreens room-working"
  "demo-room-stopped|-kithDemoScreens room-stopped"
  "demo-room-spent|-kithDemoScreens room-spent"
  "demo-room-add|-kithDemoScreens room-add"
  "demo-room-grok|-kithDemoScreens room-grok"
  "demo-room-info|-kithDemoScreens room-info"
  "demo-room-project|-kithDemoScreens room-project"
  "demo-room-project-none|-kithDemoScreens room-project-none"
  "demo-room-project-sheet|-kithDemoScreens room-project-sheet"
  "demo-room-project-confirm|-kithDemoScreens room-project-confirm"
  "demo-room-project-info|-kithDemoScreens room-project-info"
  "demo-group-editor-people|-kithDemoScreens room-editor-people"
  "demo-group-new|-kithDemoScreens room-new"
  "demo-group-new-picked|-kithDemoScreens room-new-picked"
  "demo-call|-kithDemoScreens call"
  "demo-incoming-call|-kithDemoScreens incoming-call"
  "demo-people-menu|-kithDemoScreens people-menu"
  "demo-people-scan|-kithDemoScreens people-scan"
  "demo-room-info-bot|-kithDemoScreens room-info-bot"
  "demo-people-code|-kithDemoScreens people-code"
  "demo-people-code-photo|-kithDemoScreens people-code-photo"
  "demo-people-confirm|-kithDemoScreens people-confirm"
  "demo-people-added-chat|-kithDemoScreens people-added-chat"
  "demo-people-added-banner|-kithDemoScreens people-added-banner"
  "demo-people-added-line|-kithDemoScreens people-added-line"
  "demo-people-added-line-nameless|-kithDemoScreens people-added-line-nameless"
  "demo-people-share-sheet|-kithDemoScreens people-share-sheet"
  "demo-people-share-removed|-kithDemoScreens people-share-removed"
  "demo-people-share-deleted|-kithDemoScreens people-share-deleted"
  "demo-people-share-outbox-removed|-kithDemoScreens people-share-outbox-removed"
  "demo-people-share-agent|-kithDemoScreens share-sheet"
  "demo-people-share-new|-kithDemoScreens share-link"
  "demo-people-share-owner|-kithDemoScreens people-share-owner"
  "demo-people-share-opened|-kithDemoScreens people-share-opened"
  "demo-people-share-receiver|-kithDemoScreens people-share-receiver"
  "demo-people-share-stopped|-kithDemoScreens people-share-stopped"
  "demo-people-share-outbox|-kithDemoScreens people-share-outbox"
  "demo-people-share-outbox-why|-kithDemoScreens people-share-outbox-why"
  "demo-people-share-person|-kithDemoScreens people-share-person"
  "demo-person-removed|-kithDemoScreens person-removed"
  "demo-person|-kithDemoScreens person"
  "demo-person-pushed|-kithDemoScreens person-pushed"
  "demo-share-ext-pick-link|-kithDemoScreens share-ext-pick-link"
  "demo-share-ext-pick-photo|-kithDemoScreens share-ext-pick-photo"
  "demo-share-ext-pick-photos|-kithDemoScreens share-ext-pick-photos"
  "demo-share-ext-pick-video|-kithDemoScreens share-ext-pick-video"
  "demo-share-ext-pick-mixed|-kithDemoScreens share-ext-pick-mixed"
  "demo-share-ext-to-link|-kithDemoScreens share-ext-to-link"
  "demo-share-ext-to-photo|-kithDemoScreens share-ext-to-photo"
  "demo-share-ext-to-photos|-kithDemoScreens share-ext-to-photos"
  "demo-share-ext-to-video|-kithDemoScreens share-ext-to-video"
  "demo-share-ext-to-mixed|-kithDemoScreens share-ext-to-mixed"
  "demo-share-ext-to-macs|-kithDemoScreens share-ext-to-macs-link"
  "demo-share-ext-pick-big|-kithDemoScreens share-ext-pick-big"
  "notif-preprompt|-kithDemoScreens notif-preprompt"
  "pairing-welcome|-kithDemoScreens pairing-welcome"
  "pairing-scan|-kithDemoScreens pairing-scan"
  "pairing-install|-kithDemoScreens pairing-install"
  "pairing-success|-kithDemoScreens pairing-success"
  "pairing-error|-kithDemoScreens pairing-error"
  "demo-you-display|-kithDemoScreens you-display"
  "demo-you-voice|-kithDemoScreens you-voice"
  "demo-you-voice-live|-kithDemoScreens you-voice-live"
  "demo-you-privacy|-kithDemoScreens you-privacy"
  "demo-you-hidden|-kithDemoScreens you-hidden"
  "demo-you-hidden-empty|-kithDemoScreens you-hidden-empty"
  "demo-you-about|-kithDemoScreens you-about"
  "demo-computers-bottom|-kithDemoScreens computers-bottom"
  "demo-reply-agent-composer|-kithDemoScreens reply-agent-composer"
  "demo-reply-agent-sent|-kithDemoScreens reply-agent-sent"
  "demo-reply-agent-sent-long|-kithDemoScreens reply-agent-sent-long"
  "demo-reply-group-composer|-kithDemoScreens reply-group-composer"
  "demo-reply-group-sent|-kithDemoScreens reply-group-sent"
  "demo-reply-member-group-composer|-kithDemoScreens reply-member-group-composer"
  "demo-reply-member-group-sent|-kithDemoScreens reply-member-group-sent"
  "demo-reply-person-sent|-kithDemoScreens reply-person-sent"
  "demo-reply-person-composer|-kithDemoScreens reply-person-composer"
  "demo-computer-one|-kithDemoScreens computer-one"
  "demo-computer-one-bottom|-kithDemoScreens computer-one-bottom"
  "demo-computer-busy|-kithDemoScreens computer-busy"
  "demo-computer-offline|-kithDemoScreens computer-offline"
  "demo-computer-denied|-kithDemoScreens computer-denied"
  "demo-computer-rename|-kithDemoScreens computer-rename"
  "demo-feed-page-reader|-kithDemoScreens feed-page-reader"
  "demo-add-mac|-kithDemoScreens add-mac"
  "demo-add-mac-paste|-kithDemoScreens add-mac-paste"
  "demo-add-mac-error|-kithDemoScreens add-mac-error"
  "demo-bots-list|-kithDemoScreens bots-settings"
  "demo-bots-empty|-kithDemoScreens bots-empty"
  "demo-bots-page|-kithDemoScreens bots-page"
  "demo-bots-detail|-kithDemoScreens bots-detail"
  "demo-agent-accounts|-kithDemoScreens agent-accounts"
  "demo-agent-backups|-kithDemoScreens agent-backups"
  "demo-agent-advanced-more|-kithDemoScreens agent-advanced-more"
  "demo-work-project|-kithDemoScreens work-project"
  "demo-work-project-search|-kithDemoScreens work-project-search"
  "demo-extensions-end|-kithDemoScreens extensions-end"
  "demo-chat-apps|-kithDemoScreens chat-apps"
  "demo-you-notifications|-kithDemoScreens you-notifications"
  "demo-you-notifications-off|-kithDemoScreens you-notifications-off"
  "demo-you-extensions|-kithDemoScreens you-extensions"
  "demo-contact-sheet|-kithDemoScreens contact-sheet"
  "demo-contact-sheet-long|-kithDemoScreens contact-sheet-long"
  "demo-catch-up-offer|-kithDemoScreens catch-up-offer"
  "demo-catch-up-writing|-kithDemoScreens catch-up-writing"
  "demo-catch-up-written|-kithDemoScreens catch-up-written"
  "demo-catch-up-failed|-kithDemoScreens catch-up-failed"
  "demo-catch-up-written-xxl|-kithDemoScreens catch-up-written-xxl"
)

# Selection: names to shoot (empty = all). An unknown name fails loudly, listing the valid ones.
want=" "
for tok in $(echo "${SCREENS:-}" | tr ',' ' '); do
  found=""
  for m in "${modes[@]}"; do
    n="${m%%|*}"
    if [ "$n" = "$tok" ] || [ "$n" = "demo-$tok" ]; then found="$n"; break; fi
  done
  if [ -z "$found" ]; then
    echo "::error::unknown screen '$tok'. Valid names:" >&2
    for m in "${modes[@]}"; do echo "  ${m%%|*}" >&2; done
    exit 1
  fi
  want="$want$found "
done
selected() { [ "$want" = " " ] || [[ "$want" == *" $1 "* ]]; }

case "${APPEARANCE:-light}" in
  light) appearances=(light) ;;
  dark) appearances=(dark) ;;
  both) appearances=(light dark) ;;
  *) echo "::error::APPEARANCE must be light, dark or both" >&2; exit 1 ;;
esac

mine=0
for i in "${!modes[@]}"; do [ $((i % shards)) -eq "$shard" ] && mine=$((mine + 1)); done
echo "shard $shard of $shards: $mine of ${#modes[@]} modes"

# A shot is blank when everything below the status bar is one colour: the app had not drawn yet (a blank was ~76 KB, a
# real shot is 130 KB+). Big files are real; small ones are decoded (stdlib only) and checked pixel by pixel, so a genuinely
# plain screen is not mistaken for a blank. A page host shot (second argument "page") is always decoded and is also blank
# when the middle of the screen is one colour: its nav bar alone makes the file big, and a web view not yet painted is white
# under it (seen on CI as a 106 KB "ready" shot). Exit 0 = blank.
is_blank() {
  [ "${2:-}" = page ] || { [ "$(stat -f %z "$1")" -ge 100000 ] && return 1; }
  python3 - "$1" "${2:-}" <<'PY'
import struct, sys, zlib
b = open(sys.argv[1], "rb").read()
pos, idat, w, h = 8, b"", 0, 0
while pos < len(b):
    n, t = struct.unpack(">I4s", b[pos:pos + 8])
    d = b[pos + 8:pos + 8 + n]
    if t == b"IHDR":
        w, h, depth, ctype = struct.unpack(">IIBB", d[:10])
    elif t == b"IDAT":
        idat += d
    pos += 12 + n
bpp = {2: 3, 6: 4}.get(ctype, 4) * (depth // 8)
raw, stride, prev, rows = zlib.decompress(idat), w * bpp, bytearray(w * bpp), []
for y in range(h):
    f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
    if f == 0:
        pass
    elif f == 2:
        line = bytearray((line[i] + prev[i]) & 255 for i in range(stride))
    else:
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            c = prev[i - bpp] if i >= bpp else 0
            if f == 1: p = a
            elif f == 3: p = (a + prev[i]) >> 1
            else:
                pa, pb, pc = abs(prev[i] - c), abs(a - c), abs(a + prev[i] - 2 * c)
                p = a if pa <= pb and pa <= pc else prev[i] if pb <= pc else c
            line[i] = (line[i] + p) & 255
    rows.append(bytes(line))
    prev = line
if len(sys.argv) > 2 and sys.argv[2] == "page":
    # The page sits in a card with margins, so look at the centre columns only.
    middle = set(r[w // 4 * bpp:3 * w // 4 * bpp] for r in rows[h // 3:2 * h // 3])
    if len(middle) == 1 and len(set(m[i:i + bpp] for m in middle for i in range(0, len(m), bpp))) == 1:
        sys.exit(0)
body = rows[h // 8:]  # skips the status bar and the clock
sys.exit(0 if len(set(body)) == 1 and len(set(body[0][i:i + bpp] for i in range(0, stride, bpp))) == 1 else 1)
PY
}

failed=()
# Ready = the first screenshot that is not blank, 5 s after launch (a blank retries every second for 16 polls, then relaunches).
# Measured on CI: waiting for two identical frames never settled on 46% of shots and each poll costs ~2.5 s, so it
# averaged 12.9 s/shot (15.4 s with 8 polls); the old fixed 5 s sleep plus 3 s blank retries was ~17 s.
shoot() { # name args appearance
  local name="$1" args="$2" appearance="$3" file="$out/ios-$1-$3.png" attempt waited
  local t0=$SECONDS t1 polls=0 check=""
  case "$name" in demo-page-host-*) check=page ;; esac
  for attempt in 1 2 3; do
    # shellcheck disable=SC2086
    xcrun simctl launch --terminate-running-process "$udid" "$bundle" $args >/dev/null
    t1=$SECONDS
    # A sheet the demo opens itself (after its own 1 s task delay and the slide-up) is not on screen at 5 s on a slow
    # cold run; the list behind it is a non-blank shot, so the capture loop would take it. Wait for the sheet first.
    # (The share extension's composer is such a sheet too.)
    case "$name" in
      demo-routine-*|demo-share-ext-*|demo-people-share-new|demo-people-share-agent|demo-people-share-sheet|demo-people-share-removed) sleep 12 ;;
      *) sleep 5 ;;
    esac
    # Overwrites the same file every time, so a retry never leaves a duplicate. If the app is still undrawn, keep
    # waiting before relaunching: the cause of the blanks was a capture before the first frame.
    for waited in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do
      polls=$((polls + 1))
      xcrun simctl io "$udid" screenshot "$file" 2>/dev/null || true
      if [ -f "$file" ] && ! is_blank "$file" "$check"; then
        echo "shot $name $appearance: first non-blank, $((SECONDS - t0))s this (launch $((t1 - t0))s), $polls polls"
        return 0
      fi
      sleep 1
    done
    echo "blank $name ($appearance), attempt $attempt: relaunching" >&2
  done
  rm -f "$file"
  echo "::error::blank shot $name ($appearance) after 3 launches" >&2
  failed+=("$name ($appearance)")
}

# Warm-up: the first launch of a cold simulator is the slowest; do it before anything is captured.
xcrun simctl launch "$udid" "$bundle" >/dev/null || true
sleep 8

for appearance in "${appearances[@]}"; do
  xcrun simctl ui "$udid" appearance "$appearance"
  # Let the switch settle: the first launch right after it can come up white.
  sleep 3
  for i in "${!modes[@]}"; do
    [ $((i % shards)) -eq "$shard" ] || continue
    mode="${modes[$i]}"
    selected "${mode%%|*}" || continue
    shoot "${mode%%|*}" "${mode#*|}" "$appearance"
    # A dark shot byte-identical to its light shot means the simulator did not apply the appearance (seen on one
    # run: every dark shot of the You sheet came out light). Switch again and reshoot once; warn if it persists.
    light="$out/ios-${mode%%|*}-light.png"; dark="$out/ios-${mode%%|*}-dark.png"
    if [ "$appearance" = dark ] && [ -f "$light" ] && [ -f "$dark" ] && cmp -s "$light" "$dark"; then
      echo "dark shot ${mode%%|*} equals its light shot: switching appearance again" >&2
      xcrun simctl ui "$udid" appearance light; sleep 2
      xcrun simctl ui "$udid" appearance dark; sleep 3
      shoot "${mode%%|*}" "${mode#*|}" dark
      if cmp -s "$light" "$dark"; then echo "::warning::dark shot ${mode%%|*} is byte-identical to its light shot"; fi
    fi
  done
done

if [ "${#failed[@]}" -gt 0 ]; then
  echo "blank shots: ${failed[*]}" >&2
  exit 1
fi
