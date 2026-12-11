#!/usr/bin/env bash
# Builds the prod-channel OpenCode desktop app for macOS arm64 from this checkout or worktree, signed with the
# user's Apple Development certificate (no hardened runtime, no notarization), without the auto-updater feed.
# A stable signing identity keeps the app's designated requirement the same across builds, so the keychain item
# "OpenCode Safe Storage" stays readable without a password prompt after each update. The bundled CLI/server is the official upstream release binary
# for the checkout's version, downloaded from GitHub and checked against the release's SHA256SUMS and the
# upstream Developer ID team.
#
# Usage: local/build.sh            (run from anywhere inside the checkout)
#        OPENCODE_SIGN_IDENTITY="Apple Development: …" local/build.sh   (another certificate)
# Output: packages/desktop/dist/mac-arm64/OpenCode.app
#
# Never installs, launches or quits anything, and never touches ~/Library or ~/.local/share.
set -euo pipefail

UPSTREAM_REPO="anomalyco/opencode"
UPSTREAM_TEAM_ID="5NZ4Q7NXJ4"
APP_ID="ai.opencode.desktop"
SIGN_IDENTITY="${OPENCODE_SIGN_IDENTITY:-Apple Development: apple@miedl.email (7KVZWRHAU5)}"
# codesign can wait on a keychain dialog for the private key; give up instead of hanging an unattended run.
SIGN_TIMEOUT=60

fail() {
  echo "build.sh: $*" >&2
  exit 1
}

[[ "$(uname -s)" == "Darwin" && "$(uname -m)" == "arm64" ]] || fail "needs macOS on arm64"

for tool in bun curl shasum unzip codesign security file /usr/libexec/PlistBuddy git; do
  command -v "$tool" >/dev/null || fail "missing tool: $tool"
done

security find-identity -v -p codesigning | grep -qF "\"$SIGN_IDENTITY\"" ||
  fail "signing identity not found in the keychain: $SIGN_IDENTITY (set OPENCODE_SIGN_IDENTITY or install the certificate)"

# Signs one path, failing instead of waiting forever when macOS asks for the private key.
sign() {
  codesign --force --sign "$SIGN_IDENTITY" --timestamp=none "$1" >/dev/null 2>&1 &
  local pid=$! waited=0

  while kill -0 "$pid" 2>/dev/null; do
    if ((waited >= SIGN_TIMEOUT)); then
      kill "$pid" 2>/dev/null || true
      fail "codesign waited ${SIGN_TIMEOUT}s on $1: macOS is probably asking for the key of \"$SIGN_IDENTITY\". Allow it with \"Immer erlauben\" and run again."
    fi
    sleep 1
    waited=$((waited + 1))
  done
  wait "$pid" || fail "codesign failed on $1"
}

ROOT="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
cd "$ROOT"

VERSION="$(bun -e 'console.log((await Bun.file("packages/desktop/package.json").json()).version)')"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "unexpected desktop version '$VERSION'"
TAG="v$VERSION"
echo "==> Building OpenCode $VERSION (prod, darwin-arm64) in $ROOT"

if pgrep -f "bun install" >/dev/null; then
  fail "another 'bun install' is running; wait for it to finish"
fi

echo "==> bun install"
bun install --frozen-lockfile

# --- Official CLI/server binary -------------------------------------------------------------------
STAGE="$ROOT/packages/cli/dist/cli-darwin-arm64"
MARKER="$STAGE/.local-build"

if [[ -e "$STAGE" && ! -e "$MARKER" ]]; then
  fail "$STAGE exists and was not created by this script (a real CLI build?); move it away first"
fi

WORK="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK"
  if [[ -e "$MARKER" ]]; then rm -rf "$STAGE"; fi
  rmdir "$ROOT/packages/cli/dist" 2>/dev/null || true
}
trap cleanup EXIT

BASE="https://github.com/$UPSTREAM_REPO/releases/download/$TAG"
echo "==> Downloading opencode-darwin-arm64.zip from $BASE"
curl -fsSL --retry 3 -o "$WORK/SHA256SUMS" "$BASE/SHA256SUMS"
curl -fsSL --retry 3 -o "$WORK/opencode-darwin-arm64.zip" "$BASE/opencode-darwin-arm64.zip"

(cd "$WORK" && grep ' opencode-darwin-arm64.zip$' SHA256SUMS | shasum -a 256 -c -) || fail "checksum mismatch"

# Cross-check with the digest GitHub records for the asset, when gh is available.
if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
  DIGEST="$(gh release view "$TAG" -R "$UPSTREAM_REPO" --json assets \
    -q '.assets[] | select(.name=="opencode-darwin-arm64.zip") | .digest')"
  LOCAL="sha256:$(shasum -a 256 "$WORK/opencode-darwin-arm64.zip" | cut -d' ' -f1)"
  [[ -z "$DIGEST" || "$DIGEST" == "$LOCAL" ]] || fail "GitHub asset digest $DIGEST != $LOCAL"
fi

unzip -q "$WORK/opencode-darwin-arm64.zip" -d "$WORK/x"
[[ -x "$WORK/x/opencode" ]] || fail "zip has no opencode binary"
codesign --verify --strict "$WORK/x/opencode" || fail "CLI signature invalid"
TEAM="$(codesign -dv "$WORK/x/opencode" 2>&1 | sed -n 's/^TeamIdentifier=//p')"
[[ "$TEAM" == "$UPSTREAM_TEAM_ID" ]] || fail "CLI signed by team '$TEAM', expected $UPSTREAM_TEAM_ID"
CLI_VERSION="$("$WORK/x/opencode" --version | awk '{print $NF}')"
[[ "$CLI_VERSION" == "v$VERSION" || "$CLI_VERSION" == "$VERSION" ]] || fail "CLI reports $CLI_VERSION, expected $VERSION"

# packages/desktop/script/build.ts takes a CLI from packages/cli/dist when one is there (the prod channel requires it).
mkdir -p "$STAGE/bin"
touch "$MARKER"
cp "$WORK/x/opencode" "$STAGE/bin/opencode"
printf '{"name":"@opencode/cli-darwin-arm64","version":"%s"}\n' "$VERSION" >"$STAGE/package.json"

# --- Desktop app ----------------------------------------------------------------------------------
cd packages/desktop
unset OPENCODE_TARGET OPENCODE_DESKTOP_APP
export OPENCODE_CHANNEL=prod

echo "==> electron-vite build"
bun run build

echo "==> electron-builder (mac arm64, --dir, unsigned)"
rm -rf dist
bunx electron-builder --mac --arm64 --dir -c.mac.identity=null --publish never --config electron-builder.config.ts

APP="$ROOT/packages/desktop/dist/mac-arm64/OpenCode.app"
PLIST="$APP/Contents/Info.plist"

# --- Sign -----------------------------------------------------------------------------------------
# Inside out: every loose Mach-O file (the bundled CLI, native modules, dylibs, helper executables), deepest first,
# then nested frameworks and helper apps, then the app. Without hardened runtime Electron needs no JIT entitlements.
echo "==> Signing with $SIGN_IDENTITY"
find "$APP/Contents" -type f | awk -F/ '{ print NF "\t" $0 }' | sort -rn | cut -f2- | while IFS= read -r file; do
  if file -b "$file" | grep -q '^Mach-O'; then sign "$file"; fi
done
find "$APP/Contents" -depth -type d \( -name '*.framework' -o -name '*.app' \) | while IFS= read -r bundle; do
  sign "$bundle"
done
sign "$APP"

# --- Verify ---------------------------------------------------------------------------------------
echo "==> Verifying"
[[ -d "$APP" ]] || fail "no app bundle at $APP"
[[ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$PLIST")" == "$APP_ID" ]] || fail "wrong bundle id"
[[ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$PLIST")" == "$VERSION" ]] || fail "wrong version"
# Without app-update.yml the updater stays off, so the build never replaces itself with the official release.
[[ ! -e "$APP/Contents/Resources/app-update.yml" ]] || fail "app-update.yml present: auto-updater would be on"
[[ "$(cat "$APP/Contents/Resources/opencode-cli.version")" == "$VERSION" ]] || fail "bundled CLI version file mismatch"
"$APP/Contents/Resources/opencode-cli" --version | grep -q "$VERSION" || fail "bundled CLI does not run"
codesign --verify --deep --strict "$APP" || fail "app signature invalid"
codesign --verify --strict "$APP/Contents/Resources/opencode-cli" || fail "bundled CLI signature invalid"
REQUIREMENT="$(codesign -d -r- "$APP" 2>&1 | sed -n 's/^designated => //p')"
[[ "$REQUIREMENT" == *"identifier \"$APP_ID\""* && "$REQUIREMENT" == *"certificate leaf"* ]] ||
  fail "unexpected designated requirement: $REQUIREMENT"
# Runs the signed Electron binary as plain Node: no window, no single-instance lock, no user data.
ELECTRON_RUN_AS_NODE=1 "$APP/Contents/MacOS/OpenCode" -e 'process.exit(process.versions.electron ? 0 : 1)' ||
  fail "signed Electron binary does not start"

echo
echo "OK: $APP"
echo "    $APP_ID $VERSION ($(git -C "$ROOT" rev-parse --short HEAD) on $(git -C "$ROOT" branch --show-current))"
echo "    Signed: $SIGN_IDENTITY"
echo "    Requirement: $REQUIREMENT"
echo "    Start: quit the installed OpenCode first, then: open \"$APP\""
