# Sandiq

Password manager: one KeePass file (KDBX 4) synced through the owner's private GitHub repository. People's
passwords are in it, so correctness and security come before convenience.

| Where | What |
|---|---|
| `crates/sandiq-core` | the vault: KDBX, merge, git sync, search, import |
| `crates/sandiq-cli` | the `sandiq` command and its agent |
| `crates/sandiq-bridge`, `extension/` | the browser extension and its link to the app |
| `crates/sandiq-macos` | Touch ID, Windows Hello, sleep and screen lock |
| `crates/sandiq-autotype` | typing a login into another app |
| `app/src-tauri` | the desktop app; its logic, without windows, is in `src/core.rs` |
| `app/src` | the Svelte 5 UI |

## Never without the owner asking for it

- **A version bump on `main` is a release**: CI builds, signs and publishes it, installed apps offer it, and the
  extension goes to the Chrome Web Store. The owner asks for each one («Выпустить X»). `docs/updates.md`,
  `scripts/release/plan.sh` (lists the files that carry the version).
- Changes to the vault format, the cryptography or the KDF limits.
- A weaker check in exchange for convenience: the master password after a restart and every 7 days stays.

## Checks

```bash
cargo test --workspace --locked
cd app && npm ci && npm run check
npm run test:unlock                              # when the unlock screen asks for Touch ID
npm run build && npm run screens -- /tmp/shots   # every screen with a fake backend; fails on page errors
cd extension && npm ci && npm test && npm run e2e
```

- Linux packages for the app: see "Linux packages" in `.github/workflows/release.yml`.
- macOS and Windows code does not compile on Linux. Actions → Release → Run workflow on a branch builds and tests
  every platform and publishes nothing. No other workflow runs on pull requests.
- CI cannot show Touch ID, Windows Hello, sleep or the screen lock. Say so instead of calling them checked.

## Conventions

- Everything the user reads (UI, CLI output, README, docs, release notes) is in Russian; code, comments and commits
  are in English.
- Keys on screen go through `keys()` in `app/src/lib/platform.ts`; "Mac" in a text only when `isMac`.
- Secrets reach the web page only through `reveal_field` and `entry_for_edit`. Hold them in `Zeroizing`.
- A new command or `app_info` field also goes into `app/tests/mock-tauri.js`.
- Before changing the UI, read `.claude/design-profile.md` and `design/system.md`.
- A security-relevant change updates `docs/security-audit.md`, including what it does not protect from.
