# Update the local build to a new upstream release

Instructions for an unattended agent. Input: a release tag `vX.Y.Z` of anomalyco/opencode.
Goal: the local patches rebased onto `vX.Y.Z` on a new branch `update-vX.Y.Z`, tested, and built with
`local/build.sh`. The user then tries the build and decides whether `sidebar-projekte` moves.

## Hard rules

- Never push (`fork` is the user's fork CybDis/opencode, `origin` is anomalyco/opencode; never point `origin` at the fork, it changes the OpenCode project ID).
- Never move, reset or rebase `sidebar-projekte`, and never edit the main checkout `/Volumes/SSD/dev/OpenCode`.
  Work only in the new worktree.
- Never write into /Applications yourself (the only install step is the one under "Install"), never launch, quit or restart OpenCode or its server,
  never touch `~/Library/Application Support/ai.opencode.desktop` or `~/.local/share/opencode`.
- Do not change git config (the `origin` fetch refspec is deliberately narrow; fetch explicitly as below).
- If unsure about a conflict, a dropped patch or a failing test: stop, leave the worktree as it is, and report.
  Keeping a patch is safer than dropping it; never resolve a conflict by discarding upstream code you don't understand.

## 1. Worktree and branch

```sh
TAG=vX.Y.Z
cd /Volumes/SSD/dev/OpenCode
git fetch origin tag "$TAG" --no-tags
git fetch origin +refs/heads/dev:refs/remotes/origin/dev   # only to compare against dev
OLD=$(git describe --tags --abbrev=0 --match 'v[0-9]*' sidebar-projekte)   # release the patches sit on
WT=/Volumes/SSD/dev/OpenCode-worktrees/update-$TAG
git worktree add -b "update-$TAG" "$WT" sidebar-projekte
cd "$WT"
git rebase --onto "$TAG" "$OLD"     # rerere is enabled and replays earlier resolutions
```

Stop if `update-$TAG` or the worktree path already exists (report; don't overwrite).

## 2. The local patches (oldest first) and when to drop them

All in `packages/app`. Check each against the new tag before keeping it (`git log $OLD..$TAG -- <paths>`, read the code).

| Commit subject | Drop when upstream … |
| --- | --- |
| `feat(app): hide archived sessions and add archive action in customized sidebar` | hides archived open tabs in the Customize sidebar *and* offers Archive in the right-click menu of a single tab/row *without a flag*, and has no 5/10 "Show more" limit. Upstream dev has `sidebar_multi_select` (#69476) with bulk Archive, but it is a feature flag, off in release builds — not a reason to drop. Partial overlap: keep only the missing parts; also keep `archived: false` in `home/sessions/index.ts` unless upstream filters archived sessions server-side there. |
| `docs: add sidebar scroll jump bug report` | always safe to keep (only `bugreports/`). |
| `fix(app): keep customized sidebar scroll position when its sections change` | passes `sections` lazily (getter) or otherwise keeps `TitlebarTabStrip` mounted; upstream PR from branch `fix-sidebar-scroll` / issue #69923 merged. Keep the e2e case if upstream has none. |
| `feat(app): fold subagent rows under their session in customized sidebar` | ships an equivalent subagent collapse. |
| `fix(app): close empty draft tabs once the window leaves them` | closes empty drafts itself. This one touches persistence (`persist-machine.ts`, `storage.ts`, `tabs.tsx`): resolve conflicts here with extra care; a draft with any content must never be discarded. |
| `feat(app): show a collapse chevron on customized sidebar group headers` | shows a chevron on group headers. |
| `feat(app): keep projects without sessions in the customized sidebar` and follow-ups | keeps used projects visible without session rows, including under status filters, and shows an empty-state message in expanded groups. |
| `chore: ...` (adds `local/`) | never. |

Drop a commit with `git rebase -i` (or skip it during the rebase with `git rebase --skip` when its conflict shows upstream covers it). Note every drop with the upstream commit that covers it.

Conflict hot spots: `shell/titlebar/{sidebar-customized,tab-strip,tab-nav,project-session-row,titlebar}.tsx`, `tab-nav.css`, `shell/tabs/tabs.tsx`, `runtime/i18n/en.ts` (re-add our keys, keep theirs), `e2e/regression/{multi-server,tabs,command-palette}.spec.ts`, `e2e/utils/app.ts`.

## 3. Install and checks

Run from the worktree. One `bun install` at a time (`pgrep -f "bun install"`).

```sh
bun install --frozen-lockfile
cd packages/app
bun typecheck
# Unit tests need the package's preloads; plain `bun test` fails with "Export named 'jsxDEV' not found" (not a regression).
bun test --conditions=browser --path-ignore-patterns='**/new-session/project/selector.test.tsx' \
  --preload ../ui/test/solid-jsx.ts --preload ./happydom.ts ./src
cd ../.. && bun run lint:changed "$TAG"      # 0 problems expected in our files (see below)
```

e2e (built mode, one free port; first run may need `bunx playwright install chromium`):

```sh
cd packages/app
PLAYWRIGHT_PORT=4310 bun run test:e2e:built -- e2e/regression/multi-server.spec.ts \
  e2e/regression/tabs.spec.ts e2e/regression/command-palette.spec.ts --retries=0 --workers=5
```

Must pass: every test whose title contains `customized sidebar`, `chevron folds`, `empty draft closes`,
`draft tabs as wide`, `bulk close`, `replaces commands without retaining`.

Known failures on macOS that also fail on unpatched v2.5.0 (macOS shortcuts send Meta, labels show ⌃/⌥) — ignore
if they also fail on the plain tag:
- multi-server.spec.ts: `settings opened from a remote session sweep…`, `adding a new server sets its own inbox cutoff…`, the four `auto-accept …` tests, `a project's auto-accept choice …`
- tabs.spec.ts: `keyboard navigation and numbered shortcuts…`, `switching session tabs restores the caret… (vertical|keyboard)`, `vertical tabs resize, scroll, show shortcut hints, and navigate`
- command-palette.spec.ts: `finds a setting and opens Settings…`; composer.spec.ts: `reveals a multiline paste in the middle…`; home.spec.ts: `Home keeps the session list in every interface mode`

Any other failure: check it against the plain tag (`git worktree add --detach /tmp/... "$TAG"`, same command). Fails there too → pre-existing, report it. Passes there → our regression: fix it or stop and report.

`lint:changed` also lints whole changed files: `e2e/utils/app.ts` has ~25 pre-existing warnings; only new ones in lines we changed count.

## 4. Build

```sh
local/build.sh
```

It downloads the official `opencode-darwin-arm64.zip` for the checkout's version from the GitHub release, verifies
SHA256SUMS, the GitHub digest and the upstream signing team, builds the prod-channel app without the updater feed,
signs it with the user's certificate "Apple Development: apple@miedl.email (7KVZWRHAU5)" (no hardened runtime, no
notarization), and prints the app path (`packages/desktop/dist/mac-arm64/OpenCode.app` in the worktree).
It must end with `OK:`. Same app id and data directory as the installed app, so the user's sessions and settings carry over;
the same certificate keeps the designated requirement stable, so the keychain item "OpenCode Safe Storage" stays readable.

Signing needs the certificate's private key. If macOS asks for it (a keychain dialog), `codesign` waits; `build.sh`
gives up after 60 s with "codesign waited … on …". In an unattended run (05:00) nobody can answer: do not retry, stop
and report in German that the user must run `local/build.sh` once by hand and click "Immer erlauben" in the dialog,
after which unattended builds sign without asking. A missing certificate fails at once with "signing identity not
found"; report it the same way. Never fall back to ad-hoc signing: it would bring back the keychain password prompt.

## 5. Report

Finish with a short report in German (a few lines):
- Tag, Branch, Worktree-Pfad, App-Pfad
- übernommene / weggelassene Patches (mit Grund und Upstream-Commit), aufgelöste Konflikte
- Testergebnisse (bestanden / bekannte vorbestehende Fehler / neue Fehler)
- offene Risiken, und dass `sidebar-projekte` unverändert ist und erst nach OK verschoben wird
  (`git -C /Volumes/SSD/dev/OpenCode reset --keep update-vX.Y.Z` macht der Nutzer bzw. nur auf Anweisung)

Then notify:

```sh
osascript -e 'display notification "Update vX.Y.Z: <Ergebnis in einem Satz>" with title "OpenCode lokaler Build"'
```

On abort, report what was done, where it stopped and why, and send the notification with "abgebrochen".

## Install

Only after the tests passed and `local/build.sh` ended with `OK:`, stage the build:

```
/Volumes/SSD/dev/OpenCode/local/opencode_install <worktree>/packages/desktop/dist/mac-arm64/OpenCode.app
```

A LaunchAgent runs the installer copy in `~/Library/Application Support/OpenCodeLocal` and replaces `/Applications/OpenCode.app` once the user quits OpenCode. If the installer script changes, refresh the copy from `local/opencode_install`. Say so in the report ("⌘Q und neu öffnen"), without paths.
