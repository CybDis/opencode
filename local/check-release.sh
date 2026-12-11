#!/bin/zsh
# Daily release check without AI. Wakes the "OpenCode-Update" session only for a new release.
# Usage: check-release.sh [--dry-run]
export PATH="/opt/homebrew/bin:$HOME/.opencode/bin:/usr/bin:/bin"
repo="${0:A:h:h}"
state="$repo/.git/opencode-update"   # session = target session ID, release = last tag handed over

notify() { osascript -e "display notification \"$1\" with title \"OpenCode-Update\"" }
fail() { notify "Prüfung fehlgeschlagen: $1"; print -u2 "$1"; exit 1 }

latest=$(gh api 'repos/anomalyco/opencode/releases?per_page=50' \
  -q '.[] | select(.prerelease == false and .draft == false) | .tag_name' |
  grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -1)
[[ -n $latest ]] || fail "Release-Liste nicht lesbar"

last=$(<"$state/release") || fail "Stand fehlt: $state/release"
session=$(<"$state/session") || fail "Sitzung fehlt: $state/session"

if [[ $latest == $last || $(print -l $last $latest | sort -V | tail -1) == $last ]]; then
  print "Nichts Neues ($last)"
  exit 0
fi
[[ $1 == --dry-run ]] && { print "Neu: $latest (bisher $last)"; exit 0 }

opencode api session.update --param sessionID=$session -d '{"archived":false}' >/dev/null ||
  fail "Sitzung nicht erreichbar"
opencode api session.prompt --param sessionID=$session \
  -d "{\"text\":\"Neues OpenCode-Release $latest (bisher $last). Führe das Update genau nach $repo/local/UPDATE.md aus.\"}" >/dev/null ||
  fail "Auftrag nicht zugestellt"

print $latest >"$state/release"
notify "Neues Release $latest – Update läuft"
