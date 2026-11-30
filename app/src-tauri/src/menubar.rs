//! The macOS menu bar: the standard app, Edit and Window menus plus Sandiq's own
//! commands, so every action can be found (and its key learned) from the menu.
//!
//! Items that act on the open window are sent to it as `vault://menu` events with
//! the action name; the page runs the same code as its keyboard shortcuts. The page
//! handles those keys itself first (WebKit offers ⌘-keys to the page before the
//! menu), so a shortcut never runs twice. Keys that also edit text (⌘⌫, ↵) are
//! deliberately not bound here.

use std::sync::Arc;

use serde_json::json;
use tauri::{
    menu::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    AppHandle, Emitter, Manager, Wry,
};

use crate::core::{Core, SyncSignal};

const PREFIX: &str = "m:";

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn item(app: &AppHandle, action: &str, text: &str, accel: Option<&str>) -> tauri::Result<MenuItem<Wry>> {
    MenuItem::with_id(app, format!("{PREFIX}{action}"), text, true, accel)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let sep = || PredefinedMenuItem::separator(app);

    let about = PredefinedMenuItem::about(
        app,
        Some("О программе Sandiq"),
        Some(AboutMetadata {
            name: Some("Sandiq".into()),
            version: Some(app.package_info().version.to_string()),
            comments: Some("Менеджер паролей: файл KeePass и синхронизация через ваш приватный репозиторий GitHub.".into()),
            ..Default::default()
        }),
    )?;
    let app_menu = Submenu::with_items(
        app,
        "Sandiq",
        true,
        &[
            &about,
            &sep()?,
            &item(app, "settings", "Настройки…", Some("CmdOrCtrl+,"))?,
            &sep()?,
            &item(app, "lock", "Заблокировать", Some("CmdOrCtrl+L"))?,
            &sep()?,
            &PredefinedMenuItem::services(app, Some("Службы"))?,
            &sep()?,
            &PredefinedMenuItem::hide(app, Some("Скрыть Sandiq"))?,
            &PredefinedMenuItem::hide_others(app, Some("Скрыть остальные"))?,
            &PredefinedMenuItem::show_all(app, Some("Показать все"))?,
            &sep()?,
            &PredefinedMenuItem::quit(app, Some("Завершить Sandiq"))?,
        ],
    )?;

    let file = Submenu::with_items(
        app,
        "Файл",
        true,
        &[
            &item(app, "new", "Новая запись", Some("CmdOrCtrl+N"))?,
            &item(app, "quick", "Быстрый поиск (⌥Space)", None)?,
            &item(app, "generator", "Генератор паролей…", None)?,
            &sep()?,
            &item(app, "sync", "Синхронизировать сейчас", None)?,
            &item(app, "backup", "Сохранить копию на флешку…", None)?,
            &sep()?,
            &PredefinedMenuItem::close_window(app, Some("Закрыть окно"))?,
        ],
    )?;

    // the standard Edit menu: without it ⌘C, ⌘V, ⌘Z do nothing in text fields
    let edit = Submenu::with_items(
        app,
        "Правка",
        true,
        &[
            &PredefinedMenuItem::undo(app, Some("Отменить"))?,
            &PredefinedMenuItem::redo(app, Some("Повторить"))?,
            &sep()?,
            &PredefinedMenuItem::cut(app, Some("Вырезать"))?,
            &PredefinedMenuItem::copy(app, Some("Скопировать"))?,
            &PredefinedMenuItem::paste(app, Some("Вставить"))?,
            &PredefinedMenuItem::select_all(app, Some("Выбрать всё"))?,
            &sep()?,
            &item(app, "find", "Найти…", Some("CmdOrCtrl+F"))?,
        ],
    )?;

    let entry = Submenu::with_items(
        app,
        "Запись",
        true,
        &[
            &item(app, "copy-password", "Скопировать пароль  (↵ в списке)", None)?,
            &item(app, "copy-username", "Скопировать логин", Some("CmdOrCtrl+Enter"))?,
            &item(app, "copy-totp", "Скопировать код 2FA", Some("CmdOrCtrl+T"))?,
            &sep()?,
            &item(app, "edit", "Изменить", Some("CmdOrCtrl+E"))?,
            &item(app, "delete", "Удалить  (⌘⌫ в списке)", None)?,
        ],
    )?;

    let view = Submenu::with_items(
        app,
        "Вид",
        true,
        &[
            &item(app, "sidebar", "Показать или скрыть разделы", Some("Ctrl+CmdOrCtrl+S"))?,
            &sep()?,
            &item(app, "cat-all", "Все", Some("CmdOrCtrl+1"))?,
            &item(app, "cat-otp", "Коды 2FA", Some("CmdOrCtrl+2"))?,
            &item(app, "cat-files", "С вложениями", Some("CmdOrCtrl+3"))?,
            &item(app, "cat-bin", "Удалённые", Some("CmdOrCtrl+4"))?,
            &sep()?,
            &PredefinedMenuItem::fullscreen(app, Some("Во весь экран"))?,
        ],
    )?;

    let window = Submenu::with_items(
        app,
        "Окно",
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some("Свернуть"))?,
            &PredefinedMenuItem::maximize(app, Some("Изменить масштаб"))?,
            &sep()?,
            &item(app, "open", "Sandiq", None)?,
        ],
    )?;
    #[cfg(target_os = "macos")]
    window.set_as_windows_menu_for_nsapp()?;

    Menu::with_items(app, &[&app_menu, &file, &edit, &entry, &view, &window])
}

/// Runs a menu-bar command. Tray items have their own ids and are ignored here.
pub fn handle(app: &AppHandle, event: &MenuEvent) {
    let Some(action) = event.id().as_ref().strip_prefix(PREFIX) else { return };
    let core = app.state::<Arc<Core>>();
    match action {
        "lock" => {
            // the open main window decides: unsaved edits get the usual question
            let main_visible = app
                .get_webview_window("main")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            if main_visible && core.is_unlocked() {
                let _ = app.emit_to("main", "vault://lock-request", json!({}));
            } else {
                core.lock("manual");
            }
        }
        "quick" => crate::toggle_quick(app),
        "sync" => core.signal(SyncSignal::Now),
        "open" => crate::show_main(app),
        _ => {
            crate::show_main(app);
            if core.is_unlocked() {
                let _ = app.emit_to("main", "vault://menu", json!({ "action": action }));
            } else {
                // the unlock screen is showing: it is the answer to any command
                let _ = app.emit_to("main", "vault://unlock-request", json!({}));
            }
        }
    }
}
