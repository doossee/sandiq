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
Own components, no library: Welcome, Unlock, Main (sidebar + list + detail), EntryView, EntryEdit, Generator, Settings
(tabbed sheet), GitHubConnect, Dialog (alert and sheet), Avatar (monogram), PairingDialog, NewPasswordDialog, Quick, Icon.
— **found** `app/src/`
Visual system v2: `design/system.md` — a macOS system app in the manner of Apple Passwords: translucent sidebar with
coloured category tiles, monogram avatars, grouped inset cards with label/value rows, glass toolbar capsules, sheets and
centred alerts, switches and pop-up menus in settings. Type 12 / 13 / 14 / 17 / 22 / 26, 4 px grid, controls 28 px,
radii 6 / 8 / 12 / 16. — **found** `app/src/styles.css`
Native materials on macOS: main window with an overlay title bar and the `sidebar` vibrancy, quick search as a
transparent rounded `popover` panel. — **found** `app/src-tauri/tauri.conf.json`

| Role | Light | Dark | Token |
|---|---|---|---|
| window (list, detail) | #ffffff | #1e1e20 | `--window` |
| sidebar (opaque fallback; native material on macOS) | #ececee | #29292b | `--sidebar` |
| card | #f5f5f7 | #2c2c2e | `--card` |
| text | #1d1d1f | #f5f5f7 | `--label` |
| secondary text | #5c5c61 | #a9a9b0 | `--label-2` |
| separator | rgba(0,0,0,.1) | rgba(255,255,255,.1) | `--separator` |
| field border | #8a8a8f | #7c7c82 | `--control-border` |
| accent fill (primary, selection) | #0066cc | #0a64d6 | `--accent` |
| accent text, focus | #0066cc | #4da3ff | `--accent-text`, `--focus` |
| danger / warning / success | #c4001a / #a05a00 / #1f7a35 | #ff6961 / #ffb340 / #4cd964 | |

Apple's own system blue and grey labels fall below 4.5 : 1; these tokens are darker (light) or lighter (dark) versions
that pass AA. — **found** (contrast script, review after the redesign)
Known measurement artefact: fields wrapped in `.field` / `.u-field` / `.g-edit` rows draw their border and focus ring
on the wrapper, so `measure.mjs` reports "field boundary 0:1" and "no visible focus" for the bare input.

## Brand
Name Sandiq (Uzbek for "chest"). App icon: white keyhole on a blue rounded square. Nothing is fixed: the icon and the
blue may change. — **told**; icon **found** `app/src-tauri/icons/app-icon.png`

## Taste
"Like Apple Passwords: a more refined design that uses the new macOS design elements." — **told** (after the first
redesign, which was "a quiet utility like macOS system apps" — **told**). On the five axes (mapping **assumed**):
calm 1 · dense 2 · strict 2 · brand-led 1 · conventional 1 (platform-conventional: look and behave like a macOS app).
References: Apple Passwords and System Settings on current macOS (layout, grouped cards, sidebar tiles, sheets) —
**told**; KeePassXC (what many users come from) — **assumed**. Do not copy Apple's icons, app icon or wording.

## Team principles
- Quick access is the main reason Sandiq exists. — **told** (spec 4.2)
- Fill and copy only on a user action; nothing secret on screen or disk unless asked. — **told** (spec 4.5, 5)

## Decisions already taken
- The 2FA code is hidden like the password until «Показать»; it is not even asked from the vault before that.
  Copying (button, ⌘T, quick search) works without showing it. — **told**
- No favicons: entries get monogram avatars coloured from the site, because fetching icons would tell the network
  which sites the vault holds. — **assumed** (spec 5: nothing leaves the Mac except the encrypted file)
- Search searches every entry outside the bin, whatever sidebar category is selected (like Spotlight). — **assumed**
- Tips are one floating element (`app/src/lib/tips.ts`): they can be hovered and dismissed with Esc (WCAG 1.4.13),
  and a click that lands on a tip does nothing, so a tip lying over another button can never trigger it. — **found**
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
