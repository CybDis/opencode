#!/bin/zsh
# Replaces /Applications/OpenCode.app with a local build, only while that app is not running.
#   install.sh <build.app>   stage a verified build
#   install.sh               install the staged build if possible (run by the LaunchAgent every 10 s)
# The replaced app is kept as previous.app for rollback.
setopt err_exit
target=/Applications/OpenCode.app
dir="$HOME/Library/Application Support/OpenCodeLocal"
staged="$dir/staged.app"
version() { /usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$1/Contents/Info.plist" }
notify() { osascript -e "display notification \"$1\" with title \"OpenCode\"" }

if [[ -n $1 ]]; then
  [[ -d $1 ]] || { print -u2 "Kein Build: $1"; exit 1 }
  codesign --verify --deep "$1"
  if [[ -d $target && $(print -l $(version $target) $(version $1) | sort -V | tail -1) != $(version $1) ]]; then
    print -u2 "Build $(version $1) ist älter als die installierte Version $(version $target)."
    exit 1
  fi
  mkdir -p "$dir"
  rm -rf "$dir/incoming.app" "$staged"
  ditto "$1" "$dir/incoming.app"
  mv "$dir/incoming.app" "$staged"
  rm -f "$dir/failed"
  print "Bereitgelegt: $(version $staged). Wird installiert, sobald OpenCode beendet ist."
  exit 0
fi

[[ -d $staged && ! -e $dir/failed ]] || exit 0
pgrep -qf "^$target/Contents/MacOS/OpenCode" && exit 0

# Report a failure once instead of every 10 seconds; staging again retries.
failed() { touch "$dir/failed"; notify "Installation fehlgeschlagen. Details in $dir/install.log"; exit 1 }

rm -rf "$dir/previous.app"
if [[ -d $target ]]; then mv "$target" "$dir/previous.app" || failed; fi
if ! mv "$staged" "$target"; then
  mv "$dir/previous.app" "$target"
  failed
fi
print "$(date) installiert: $(version $target)"
notify "Version $(version $target) ist installiert"
