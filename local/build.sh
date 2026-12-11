#!/usr/bin/env bash
# Builds the prod-channel OpenCode desktop app for macOS arm64 from this checkout or worktree, unsigned
# (ad-hoc), without the auto-updater feed. The bundled CLI/server is the official upstream release binary
# for the checkout's version, downloaded from GitHub and checked against the release's SHA256SUMS and the
# upstream Developer ID team.
#
# Usage: local/build.sh            (run from anywhere inside the checkout)
# Output: packages/desktop/dist/mac-arm64/OpenCode.app
#
# Never installs, launches or quits anything, and never touches ~/Library or ~/.local/share.
set -euo pipefail

UPSTREAM_REPO="anomalyco/opencode"
UPSTREAM_TEAM_ID="5NZ4Q7NXJ4"
APP_ID="ai.opencode.desktop"

fail() {
  echo "build.sh: $*" >&2
  exit 1
}

[[ "$(uname -s)" == "Darwin" && "$(uname -m)" == "arm64" ]] || fail "needs macOS on arm64"

for tool in bun curl shasum unzip codesign /usr/libexec/PlistBuddy git; do
  command -v "$tool" >/dev/null || fail "missing tool: $tool"
done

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

echo "==> electron-builder (mac arm64, --dir, ad-hoc)"
rm -rf dist
bunx electron-builder --mac --arm64 --dir -c.mac.identity=null --publish never --config electron-builder.config.ts

APP="$ROOT/packages/desktop/dist/mac-arm64/OpenCode.app"
PLIST="$APP/Contents/Info.plist"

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

echo
echo "OK: $APP"
echo "    $APP_ID $VERSION ($(git -C "$ROOT" rev-parse --short HEAD) on $(git -C "$ROOT" branch --show-current))"
echo "    Start: quit the installed OpenCode first, then: open \"$APP\""
