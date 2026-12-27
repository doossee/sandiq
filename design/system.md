# Sandiq — visual system v2

A macOS system app in the manner of Apple Passwords and System Settings. v1 (a quiet utility) is in `system-v1.md`.
The tokens live in `app/src/styles.css`; this file explains them.

## Principles
- **Look like the platform.** Translucent sidebar, toolbar merged with the title bar, glass capsules for toolbar
  buttons, grouped inset cards, sheets and centred alerts, switches and pop-up menus. On macOS the window itself
  draws the sidebar and quick-search materials (`tauri.conf.json`), the page stays transparent there.
- **Colour means something.** Neutral surfaces; accent for the one primary action and the focused selection; tiles
  and monograms are the only decoration.
- **Keyboard first, still visible.** Keys are printed once under the credentials card and in the quick-search footer.
- **AA everywhere.** Apple's system blue (#007aff) and secondary grey fail 4.5 : 1 on white; Sandiq uses darker or
  lighter versions (table below).

## Type
System font (SF Pro on macOS). caption 12/16 · body 13/18 · callout 14/20 (values in cards) · title3 17/22 (list
title, sheet titles) · title2 22/28 (entry title) · title1 26/32 (welcome). Weights 400 / 500 / 600 / 700.
Passwords and codes in `ui-monospace`.

## Space and shape
4 px grid. Controls 28 px; toolbar 52 px (traffic lights sit in the sidebar's top). Radii: 6 controls, 8 rows,
12 cards, 16 sheets and panels, pill for capsules, the unlock field and toasts. Monograms and app mark: 24 % squircle.

## Colour (light / dark)
| Role | Light | Dark |
|---|---|---|
| window | #ffffff | #1e1e20 |
| sidebar (opaque fallback) | #ececee | #29292b |
| card | #f5f5f7 | #2c2c2e |
| label / secondary label | #1d1d1f / #5c5c61 | #f5f5f7 / #a9a9b0 |
| separator | rgba(0,0,0,.1) | rgba(255,255,255,.1) |
| field border | #8a8a8f | #7c7c82 |
| accent fill / accent text / focus | #0066cc / #0066cc / #0066cc | #0a64d6 / #4da3ff / #4da3ff |
| danger / warning / success | #c4001a / #a05a00 / #1f7a35 | #ff6961 / #ffb340 / #4cd964 |
| glass (capsules, toasts, alerts) | rgba(250,250,252,.78) + blur 20–30 px | rgba(44,44,46,.78) + blur |

Category tiles: blue (all), orange (2FA codes), indigo (attachments), purple (weak and repeated passwords; only when
there are any), grey (deleted), green (backups). Monograms take
one of ten gradients from a hash of the site, so a site always has the same colour.

## Components
- **Sidebar:** categories with tiles and counts, groups (KeePass folders) as indented folder rows, backup card and
  sync line at the bottom. Floats as a glass panel over narrow windows (≤ 860 px).
- **List:** title of the category, search field (filled, no frame), rows with a 30 px monogram, title and login.
  Selection is grey; it turns accent while the list has focus, as in macOS.
- **Detail:** 64 px monogram and title; cards "Логин / Пароль / Код 2FA", "Сайты", "Другие поля", "Заметка",
  "Вложения", "История пароля" (opens a sheet). Copy and reveal are icon buttons at the row's end.
- **Edit:** the same cards with borderless inputs; the row shows the focus ring. Cancel and Save in the toolbar.
- **Sheets:** settings (tabs with tiles: Основные, Синхронизация, Мастер-пароль, Браузеры, Копии), generator,
  password history. **Alerts:** app mark, bold title, short text, two equal buttons, the safe one focused.
- **Tips:** one floating element for icon buttons; hoverable, Esc hides it, clicks on it do nothing.
- **Narrow window (≤ 860 px):** the sidebar floats as glass; its button carries a dot when the sidebar hides a
  problem (no network, sync error, backup due); Esc closes it, focus goes to the current section and back to the list.
- **Menus:** the macOS menu bar (Sandiq, Файл, Правка, Запись, Вид, Окно; `app/src-tauri/src/menubar.rs`) lists
  every command with its key; a list row has a native context menu (copy password / login / 2FA code / site,
  edit, delete; in the bin: restore, delete for good). The browser preview draws the same menu in HTML.
  The webview's own menu appears only in text fields.
- **Quick search:** Spotlight-like panel: 22 px query, rows with monograms, actions of the selected entry in the footer.
- **Unlock:** large app mark, reason, pill field with a round submit arrow inside, Touch ID as a round button.
