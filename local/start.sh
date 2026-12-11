#!/bin/zsh
# Installs the newest local build to a fixed path and starts it. Run after quitting OpenCode.
# Linked as `opencode-app`. OPENCODE_APP_TARGET overrides the target (for testing; skips the start).
set -e
repo="${0:A:h:h}"
target="${OPENCODE_APP_TARGET:-$HOME/Applications/OpenCode Stefan.app}"
version() { /usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$1/Contents/Info.plist" }

# Highest version wins, then the most recently built one.
newest=$(git -C "$repo" worktree list --porcelain | sed -n 's/^worktree //p' | while read -r tree; do
  app="$tree/packages/desktop/dist/mac-arm64/OpenCode.app"
  [[ -f $app/Contents/Info.plist ]] && print -r -- "$(version $app)"$'\t'"$(stat -f %m $app)"$'\t'"$app"
done | sort -t$'\t' -k1,1V -k2,2n | tail -1 | cut -f3)
[[ -n $newest ]] || { print -u2 "Kein Build gefunden."; exit 1 }

if [[ -z $OPENCODE_APP_TARGET ]] && pgrep -qf '/Contents/MacOS/OpenCode$'; then
  print -u2 "OpenCode läuft noch. Bitte zuerst mit ⌘Q beenden."
  exit 1
fi

print "Installiere $(version $newest) aus $newest"
mkdir -p "${target:h}"
rm -rf "$target.new"
ditto "$newest" "$target.new"
rm -rf "$target"
mv "$target.new" "$target"

[[ -n $OPENCODE_APP_TARGET ]] || open "$target"
