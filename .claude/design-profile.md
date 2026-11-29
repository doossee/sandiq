# Design profile: Sandiq

Format: `ui-rules/profile.md` of the fntasy-studio `design` plugin. Every line is marked **found** (with the file),
**told** (by the owner) or **assumed**.

## Product
Password manager: one KeePass file (KDBX 4), synced through the owner's private GitHub repository; desktop app,
CLI and a browser extension. Main reason it exists: find and copy a password in a second from anywhere.
— **found** `README.md`; "quick access is the main reason" — **told** (spec 4.2).

## People and tasks
One role for now: the owner and developers like them — **told**.
- Find and copy a password, login or 2FA code with the quick search (⌥Space → type → Enter / ⌘Enter / ⌘T) —
  many times a day. — **told** (spec 4.2)
- Look up an entry in the main window (fields, notes, attachments, history) — a few times a day. — **assumed**
- Add or edit an entry, generate a password — weekly. — **assumed**
- Unlock (master password or Touch ID) — several times a day (auto-lock after 10 min). — **found** `crates/sandiq-core/src/config.rs`
- Sync, backup to a USB stick (weekly reminder), connect GitHub, pair a browser — rarely. — **found** `app/src/components/Settings.svelte`
- Risky: delete an entry (to the bin for 30 days, then for good), restore an old version over the current one,
  change the master password, unpair a browser, sign out of GitHub, import a file. — **found** components + spec

## Audience experience
Confident macOS and terminal users, developers. Daily products: macOS system apps, a browser (Chrome), a terminal,
GitHub, Telegram; many come from KeePassXC. — **told** (role) / product list **assumed**.

## Devices and conditions
macOS desktop first, keyboard and trackpad, keyboard-first in the quick search. Linux builds later. — **told** (spec 2.4)
Windows: main 980 × 640, minimum 720 × 480; quick search 640 × 420, no frame, always on top, closes on blur.
— **found** `app/src-tauri/tauri.conf.json`. Review widths: 720, 980 and 1280 for the main window; 640 for quick search.
No phones (the mobile story is KeePassDX / KeePassium on the same file). — **told** (spec 2.4)

## Languages and locales
Russian only, strings in the components; `lang="ru"`. — **found** `app/index.html`, `app/src/**/*.svelte`.
English planned next. — **assumed**. Dates `ru-RU` locale. — **found** `EntryView.svelte`

## Accessibility target
WCAG 2.2 AA. — **assumed** (default; nothing in CI). Screen reader: VoiceOver. — **assumed**

## Platforms and design system
Tauri 2 webview (WebKit on macOS) + Svelte 5. — **found** `app/package.json`, `app/src-tauri/Cargo.toml`
Own components, no library: Welcome, Unlock, Main (list + detail), EntryView, EntryEdit, Generator, Settings,
GitHubConnect, PairingDialog, NewPasswordDialog, Quick. — **found** `app/src/`
Fonts: system stack (`-apple-system`, `BlinkMacSystemFont`, `Segoe UI`, `Roboto`), mono `ui-monospace, SF Mono, Menlo`.
Body 14 px, line-height 1.45. Themes: light and dark, following the system (`prefers-color-scheme`); no in-app switch.
— **found** `app/src/styles.css`

| Role | Light | Dark | Source |
|---|---|---|---|
| background | #f6f7f9 | #15171b | `styles.css --bg` |
| surface | #ffffff | #1d2026 | `--panel` |
| surface 2 | #f0f2f5 | #252931 | `--panel-2` |
| text | #1c1f24 | #e8eaed | `--text` |
| secondary text | #6a717c | #9aa1ab | `--muted` |
| border | #dde1e6 | #333842 | `--border` |
| accent / button | #2b5ea8 on #fff | #5b8fd8 on #0e1116 | `--accent`, `--accent-text` |
| accent soft (selection) | #e6eef9 | #23324a | `--accent-soft` |
| danger | #b3261e | #f2827a | `--danger` |
| warning surface | #fff4d6 | #3a3320 | `--warn-soft` |
| focus ring | #6a9be0 | #7aa7e6 | `--focus` |

Radius 8 / 6 px. No spacing scale. — **found** `styles.css`

Open contrast issues (measured on the tokens, WCAG 1.4.3 / 1.4.11):
- secondary text on surface 2, light: 4.39 : 1 (needs 4.5);
- text-field border on surface: 1.31 : 1 light, 1.39 : 1 dark (needs 3 : 1 for the field boundary);
- focus ring on surface, light: 2.85 : 1 (needs 3 : 1).

## Brand
Name Sandiq (Uzbek for "chest"). App icon: white keyhole on a blue rounded square. Nothing is fixed: the icon and the
blue may change. — **told**; icon **found** `app/src-tauri/icons/app-icon.png`

## Taste
"A quiet utility, like macOS system apps: neutral background, colour only for meaning, familiar controls, moderate
density." — **told**. On the five axes (mapping **assumed**): calm 1 · dense 3 · strict 3 · brand-led 1 · conventional 2.
References (principles, not looks) — **assumed**: macOS system utilities (sidebar + detail, keyboard everywhere, native
feel); KeePassXC (what many users come from: list of entries, details on the right); terminal tools (speed, no decoration).

## Team principles
- Quick access is the main reason Sandiq exists. — **told** (spec 4.2)
- Fill and copy only on a user action; nothing secret on screen or disk unless asked. — **told** (spec 4.5, 5)

## Decisions already taken
- Quick search keys: ⌥Space opens; Enter copies the password, ⌘Enter the login, ⌘T the 2FA code. — **told** (spec 4.2)
- Clipboard is cleared after 30 s, only if it still holds what Sandiq copied. — **told** (spec 4.2)
- Auto-lock after 10 minutes, on sleep and screen lock. — **told** (spec 4.1)
- Deleting moves to the bin for 30 days. — **told** (spec 4.3)
- Main window close hides to the menu bar. — **found** `app/src-tauri/src/lib.rs`
- Russian UI first. — **found**

## Thresholds
- `text.body-web` = 13–14 px (desktop app; the macOS body size is 13 pt). — **assumed**
- `act.target-web` = 28 px for pointer controls in the main window (desktop, trackpad; WCAG 2.5.8's 24 px stays the floor). — **assumed**
- `data.row-height` = 40 px for the entry list. — default

## Out of scope
The browser extension's popup and in-page UI (separate review); the CLI; system dialogs (file pickers, Touch ID sheet).
— **assumed**
