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
Both windows allow ⌘+ / ⌘− zoom (`zoomHotkeysEnabled`).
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
GitHubConnect, Dialog (shared accessible modal), PairingDialog, NewPasswordDialog, Quick, Icon (one 16 px stroke set).
— **found** `app/src/`
Visual system: `design/system.md` (roles, type 12 / 14 / 18 / 24, 4 px spacing, controls 28 px, fields 32 px,
radii 4 / 6 / 10). Fonts: system stack, mono `ui-monospace, SF Mono, Menlo`. Themes: light and dark, following the
system (`prefers-color-scheme`); no in-app switch. — **found** `app/src/styles.css`

| Role | Light | Dark | Token |
|---|---|---|---|
| content surface | #ffffff | #1c1d21 | `--surface-content` |
| sidebar / footer | #f4f5f7 | #232529 | `--surface-side` |
| hover / pressed | #e9ebef / #dfe2e7 | #2e3136 / #383b41 | `--surface-hover`, `--surface-pressed` |
| text | #1b1e23 | #e9ebee | `--text-primary` |
| secondary text | #5d6470 | #a4abb6 | `--text-secondary` |
| divider | #e2e4e8 | #34373d | `--line-divider` |
| field / control border | #848b96 | #737b87 | `--line-control` |
| accent fill (primary button, selected row) | #2a5db0 | #3b6fca | `--accent-fill` |
| accent text (links) | #2a5db0 | #8db4f2 | `--accent-text` |
| focus ring | #2a5db0 | #8db4f2 | `--focus` |
| danger / warning / success | #b42318 / #8a5300 / #22703a | #f59b92 / #e8b85c / #7fcf98 | `--danger`, `--warning`, `--success` |

Contrast: the three issues open before the redesign (secondary text on hover surface, field borders, focus ring) are
closed; `measure.mjs` finds 0 text-contrast failures at 320–1280 px in both themes. — **found** (review after the redesign)
Known measurement artefact: fields wrapped in `.field` (search, unlock, quick search) draw their border and focus ring
on the wrapper, so `measure.mjs` reports "field boundary 0:1" and "no visible focus" for the bare input.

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
- Hover tips stay pointer-transparent and are dismissed with Esc: a hoverable tip over the next row would take the
  click meant for that row's copy button (wrong secret copied). Trade-off against WCAG 1.4.13 "hoverable", taken on
  purpose by the implementer; the owner has not confirmed it yet. — **assumed**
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
