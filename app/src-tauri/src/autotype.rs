//! «Ввести в …»: ⇧⌥Space remembers the app in front, opens the search window
//! in typing mode, and the chosen entry is typed into that app as if on the
//! keyboard (sandiq-autotype). The secrets are read and typed here; the page
//! only names the entry and the field.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};
use sandiq_autotype::{Key, Target};

use crate::core::{Core, TypePart};

type R<T> = Result<T, String>;

/// ⇧⌥Space: ⌥Space (search and copy) with Shift.
pub fn shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::Space)
}

/// The app that gets the keystrokes, remembered when the shortcut is pressed.
#[derive(Default)]
pub struct TypeState(Mutex<Option<Target>>);

impl TypeState {
    fn target(&self) -> Option<Target> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The shortcut: remember the app in front (before Sandiq comes forward) and
/// open the search window for typing.
pub fn start(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("quick") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            return;
        }
    }
    let front = sandiq_autotype::front();
    let locked = !app.state::<Arc<Core>>().is_unlocked();
    // pressed again over Sandiq's own unlock window: the app that was in
    // front the first time is still where the login goes
    if front.is_some() || !locked || !crate::waiting_for_unlock(app, "type") {
        let state = app.state::<TypeState>();
        *state.0.lock().unwrap_or_else(|e| e.into_inner()) = front;
    }
    if locked {
        // the password first; the typing window opens by itself after
        crate::ask_unlock_for(app, "type");
        return;
    }
    crate::show_quick_mode(app, "type");
}

/// What the search window shows in typing mode: where the login goes, whether
/// Sandiq may type there, and the entries that fit that window.
#[tauri::command]
pub async fn type_target(app: AppHandle) -> R<Value> {
    let target = app.state::<TypeState>().target();
    let core = app.state::<Arc<Core>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let supported = sandiq_autotype::supported();
        let permitted = supported && sandiq_autotype::permitted(false);
        let Some(t) = target.filter(|_| supported) else {
            return json!({ "supported": supported, "permitted": permitted, "app": null, "site": null, "suggestions": [] });
        };
        let ctx = if permitted { sandiq_autotype::context(&t) } else { Default::default() };
        let site = ctx
            .url
            .as_deref()
            .and_then(sandiq_core::urlmatch::parse_page)
            .map(|o| o.host.trim_start_matches("www.").to_string());
        let suggestions = core.entries_for_window(ctx.title.as_deref(), ctx.url.as_deref());
        json!({ "supported": true, "permitted": permitted, "app": t.app, "site": site, "suggestions": suggestions })
    })
    .await
    .map_err(|e| e.to_string())
}

/// macOS: asks for the Accessibility permission (the system dialog adds
/// Sandiq to the list) and opens the settings page. Returns whether it is
/// already given.
#[tauri::command]
pub fn type_permission() -> bool {
    if sandiq_autotype::permitted(true) {
        return true;
    }
    sandiq_autotype::open_permission_settings();
    false
}

/// Types `what` of entry `id` ("login", "username", "password", "totp") into
/// the remembered app. The search window hides first; if typing fails it comes
/// back with the reason.
#[tauri::command]
pub async fn type_entry(app: AppHandle, id: String, what: String) -> R<()> {
    let core = app.state::<Arc<Core>>().inner().clone();
    core.touch();
    let target = app
        .state::<TypeState>()
        .target()
        .ok_or("не знаю, куда вводить: поставьте курсор в поле входа другого приложения и нажмите ⇧⌥Space")?;
    let parts = core.typing_parts(&id, &what)?;
    let quick = app.get_webview_window("quick");
    if let Some(w) = &quick {
        let _ = w.hide();
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let keys: Vec<Key> = parts
            .iter()
            .map(|p| match p {
                TypePart::Text(t) => Key::Text(t),
                TypePart::Tab => Key::Tab,
                TypePart::Enter => Key::Enter,
            })
            .collect();
        sandiq_autotype::type_keys(&target, &keys)
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Err(e) = result {
        // back, with the reason, and without starting over
        if let Some(w) = &quick {
            let _ = w.show();
            let _ = w.set_focus();
        }
        return Err(e.to_string());
    }
    Ok(())
}
