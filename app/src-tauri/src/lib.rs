//! Sandiq desktop app: windows, menu-bar icon, global shortcut, background
//! threads (auto-lock, sync, clipboard clearing) and the browser bridge.

mod autotype;
mod cli;
mod commands;
pub mod core;
mod menubar;
mod system;
mod update;
mod windows;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, RunEvent, WindowEvent,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use sandiq_core::{config::Paths, Vault};

use crate::core::{Core, SyncSignal};

/// Which global shortcuts this run of the app got. Another program may hold
/// one already (on Windows Alt+Space is PowerToys Run's): the app says so
/// instead of the key silently doing nothing.
#[derive(Default)]
pub struct Shortcuts {
    pub quick: bool,
    /// None: typing into other apps is not supported here
    pub typing: Option<bool>,
}

const QUICK_SHORTCUT: Shortcut = Shortcut {
    mods: Modifiers::ALT,
    key: Code::Space,
    id: 0,
};

/// Opens the main window (making it if it was closed).
pub fn show_main(app: &AppHandle) {
    windows::with(app, "main", windows::present);
}

/// Opens the main window and sends its page `event` once it listens.
pub fn show_main_with(app: &AppHandle, event: &'static str, payload: Value) {
    let app2 = app.clone();
    windows::with(app, "main", move |w| {
        windows::present(w);
        let _ = app2.emit_to("main", event, payload);
    });
}

/// A shortcut pressed while the vault is locked: what it asked for, so that
/// the search window opens by itself once the vault is open, whichever way it
/// was opened (password, Touch ID) and whatever the page does meanwhile.
#[derive(Default)]
pub struct Resume(Mutex<Option<Pending>>);

struct Pending {
    mode: &'static str,
    at: Instant,
    /// The main window was hidden before: shown only to ask for the password,
    /// it goes away again (and cannot take the keyboard from the search window).
    hide_main: bool,
}

/// After this long the shortcut is forgotten: opening the vault later is not
/// an answer to it.
const RESUME_FOR: Duration = Duration::from_secs(5 * 60);

/// The vault is locked: asks for the password in the main window and
/// remembers `mode` ("copy" ⌥Space, "type" ⇧⌥Space) for after.
pub fn ask_unlock_for(app: &AppHandle, mode: &'static str) {
    // no main window at all (closed) counts as hidden
    let hide_main = app
        .get_webview_window("main")
        .map(|w| !w.is_visible().unwrap_or(false) || w.is_minimized().unwrap_or(false))
        .unwrap_or(true);
    let resume = app.state::<Resume>();
    let mut pending = resume.0.lock().unwrap_or_else(|e| e.into_inner());
    // pressed again while still waiting: the main window was shown by us
    let hide_main = hide_main || pending.as_ref().is_some_and(|p| p.hide_main && p.at.elapsed() < RESUME_FOR);
    *pending = Some(Pending { mode, at: Instant::now(), hide_main });
    drop(pending);
    let source = if mode == "type" { "type" } else { "quick" };
    show_main_with(app, "vault://unlock-request", json!({ "source": source }));
}

/// A shortcut asked for `mode` and is still waiting for the vault to open.
pub fn waiting_for_unlock(app: &AppHandle, mode: &str) -> bool {
    let resume = app.state::<Resume>();
    let pending = resume.0.lock().unwrap_or_else(|e| e.into_inner());
    pending.as_ref().is_some_and(|p| p.mode == mode && p.at.elapsed() < RESUME_FOR)
}

/// The shortcut is no longer waiting (the main window was closed).
pub fn forget_unlock_request(app: &AppHandle) {
    *app.state::<Resume>().0.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Called after the vault was opened: what a shortcut asked for happens now.
pub fn resume_after_unlock(app: &AppHandle) {
    let Some(p) = app.state::<Resume>().0.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if p.at.elapsed() >= RESUME_FOR {
        return;
    }
    let app = app.clone();
    let _ = app.clone().run_on_main_thread(move || {
        if p.hide_main {
            // closed, not hidden: it holds no memory while the search window is used
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.close();
            }
        }
        // a moment for the Touch ID prompt to go and the focus to settle:
        // the search window hides when it loses the keyboard
        let app2 = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let app3 = app2.clone();
            let _ = app2.run_on_main_thread(move || show_quick_mode(&app3, p.mode));
        });
    });
}

fn toggle_quick(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("quick") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            return;
        }
    }
    let core = app.state::<Arc<Core>>();
    if !core.is_unlocked() {
        // locked: the password first, then search opens by itself
        ask_unlock_for(app, "copy");
        return;
    }
    show_quick(app);
}

/// Shows the quick search window (the vault must be unlocked).
pub fn show_quick(app: &AppHandle) {
    show_quick_mode(app, "copy");
}

/// The quick search window to copy ("copy") or to type into the app that was
/// in front ("type", ⇧⌥Space).
/// The window is made on the first use and kept while it is used (see windows.rs).
pub fn show_quick_mode(app: &AppHandle, mode: &str) {
    if !app.state::<Arc<Core>>().is_unlocked() {
        return;
    }
    let (app2, mode) = (app.clone(), mode.to_string());
    windows::with(app, "quick", move |w| {
        let _ = w.center();
        let _ = w.show();
        let _ = w.set_focus();
        let _ = app2.emit_to("quick", "vault://quick-open", json!({ "mode": mode }));
    });
}

/// The browser bridge talks to the vault through this.
struct BridgeBackend {
    core: Arc<Core>,
    app: AppHandle,
}

impl sandiq_bridge::Backend for BridgeBackend {
    fn is_locked(&self) -> bool {
        !self.core.is_unlocked()
    }
    fn request_unlock(&self) {
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || {
            show_main_with(&app, "vault://unlock-request", json!({ "source": "browser" }));
        });
    }
    fn confirm_pairing(&self, name: &str, code: &str) -> bool {
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || show_main(&app));
        self.core.ask_pairing(name, code)
    }
    fn with_vault(&self, f: &mut dyn FnMut(&mut Vault)) -> bool {
        let mut guard = self.core.vault();
        match guard.as_mut() {
            Some(v) => {
                f(v);
                true
            }
            None => false,
        }
    }
    fn changed(&self) {
        let _ = self.core.with(|v| v.save().map(|_| ()));
        self.core.signal(SyncSignal::Changed);
        self.core.emit("vault://changed", json!({}));
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = tray_menu(app)?;
    let icon = Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    TrayIconBuilder::with_id("main")
        .icon(icon)
        .icon_as_template(true)
        .tooltip("Sandiq")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref().to_string();
            let core = app.state::<Arc<Core>>();
            match id.as_str() {
                "open" => show_main(app),
                "quick" => toggle_quick(app),
                "sync" => core.signal(SyncSignal::Now),
                "lock" => core.lock("manual"),
                "quit" => {
                    core.lock("quit");
                    app.exit(0);
                }
                other if other.starts_with("recent:") => {
                    let entry = &other["recent:".len()..];
                    if let Err(e) = core.copy_field(entry, "password") {
                        let _ = app.emit("vault://warning", json!({ "message": e }));
                    }
                }
                _ => {}
            }
            refresh_tray(app);
        })
        .build(app)?;
    Ok(())
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let core = app.state::<Arc<Core>>();
    let unlocked = core.is_unlocked();
    let status = core.status_json()["text"].as_str().unwrap_or_default().to_string();
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "status", status, false, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    if unlocked {
        let recent = core.recent();
        let sub = Submenu::with_id(app, "recent", "Последние (копировать пароль)", !recent.is_empty())?;
        for s in recent {
            let label = if s.username.is_empty() {
                s.title.clone()
            } else {
                format!("{} — {}", s.title, s.username)
            };
            sub.append(&MenuItem::with_id(app, format!("recent:{}", s.id), label, true, None::<&str>)?)?;
        }
        menu.append(&sub)?;
    }
    menu.append(&MenuItem::with_id(app, "quick", "Быстрый поиск  ⌥Space", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "open", "Открыть Sandiq", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "sync", "Синхронизировать", unlocked, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "lock", "Заблокировать", unlocked, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Выйти из Sandiq", true, None::<&str>)?)?;
    Ok(menu)
}

pub fn refresh_tray(app: &AppHandle) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("main"), tray_menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
}

pub fn run() {
    let paths = Paths::from_env().expect("data directory");
    // the data folder must exist and be private (mode 700): the browser
    // socket is created inside it before its own mode can be set
    let home_ok = match paths.ensure_home() {
        Ok(()) => true,
        Err(e) => {
            eprintln!("Sandiq: cannot prepare {}: {e}", paths.home.display());
            false
        }
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    if shortcut == &QUICK_SHORTCUT {
                        toggle_quick(app);
                    } else if shortcut == &autotype::shortcut() {
                        autotype::start(app);
                    }
                })
                .build(),
        )
        .setup(move |app| {
            let handle = app.handle().clone();
            let emit_handle = handle.clone();
            let emit: core::Emit = Arc::new(move |event: &str, payload: Value| {
                let _ = emit_handle.emit(event, payload);
                if matches!(event, "vault://locked" | "vault://unlocked" | "vault://status") {
                    let h = emit_handle.clone();
                    let _ = emit_handle.run_on_main_thread(move || {
                        refresh_tray(&h);
                        if let Some(q) = h.get_webview_window("quick") {
                            if !h.state::<Arc<Core>>().is_unlocked() {
                                let _ = q.hide();
                            }
                        }
                    });
                }
            });
            let core = Core::new(paths.clone(), emit);
            app.manage(core.clone());
            app.manage(windows::Windows::default());
            // An expired Touch ID key (older than the allowed days, or stored
            // before this boot) is deleted now, not on the next Touch ID try;
            // Touch ID stays on and the next master-password unlock renews it.
            if core.quick_unlock_state().is_some() && !core.quick_unlock_usable() {
                core.expire_quick_unlock();
            }

            // the terminal command copied from an older AppImage follows the update
            std::thread::spawn(cli::refresh);

            // sync scheduler
            let (tx, rx) = std::sync::mpsc::channel();
            core.set_sync_sender(tx);
            let c = core.clone();
            std::thread::spawn(move || c.run_sync_scheduler(rx));

            // auto-lock and clipboard clearing; on Windows also the screen lock
            // (Win+L), which has no notification without a window of our own
            let c = core.clone();
            let h = handle.clone();
            std::thread::spawn(move || {
                let mut was_locked = false;
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    c.clear_clipboard_if_ours(false);
                    c.autolock_tick();
                    windows::tick(&h);
                    // (on a Mac always false: a notification says it, below)
                    let locked = system::screen_locked();
                    if locked != was_locked {
                        c.set_screen_locked(locked);
                        if locked {
                            c.screen_locked();
                        }
                    }
                    was_locked = locked;
                }
            });

            // lock on sleep / screen lock, sync after wake (macOS)
            let c = core.clone();
            sandiq_macos::observe_system_events(move |event| match event {
                // "away" first: the unlock screen that the lock brings up reads it
                sandiq_macos::SystemEvent::WillSleep => {
                    c.set_asleep(true);
                    c.lock("sleep");
                }
                sandiq_macos::SystemEvent::ScreenLocked => {
                    c.set_screen_locked(true);
                    c.screen_locked();
                }
                sandiq_macos::SystemEvent::DidWake => {
                    c.set_asleep(false);
                    c.signal(SyncSignal::Now);
                }
                sandiq_macos::SystemEvent::ScreenUnlocked => c.set_screen_locked(false),
            });

            // browser bridge; a new version may allow another extension ID, so the
            // browsers' registrations of this app's host are brought up to date
            if let Some(host) = sandiq_bridge::install::find_host_binary() {
                let paths = paths.clone();
                std::thread::spawn(move || {
                    if let Err(e) = sandiq_bridge::install::refresh(&host, sandiq_bridge::install::EXTENSION_IDS) {
                        sandiq_core::config::log_event(&paths, &format!("browser host refresh: {}", e.kind()));
                    }
                });
            }
            let backend = Arc::new(BridgeBackend {
                core: core.clone(),
                app: handle.clone(),
            });
            match sandiq_bridge::Bridge::new(&sandiq_bridge::bridge_dir(&paths.home), backend) {
                Ok(bridge) if home_ok => {
                    let bridge = Arc::new(bridge);
                    #[cfg(unix)]
                    if let Err(e) = sandiq_bridge::serve_unix(bridge.clone(), &sandiq_bridge::socket_path(&paths.home)) {
                        sandiq_core::config::log_event(&paths, &format!("bridge socket error: {}", e.kind()));
                    }
                    #[cfg(windows)]
                    if let Err(e) = sandiq_bridge::serve_pipe(bridge.clone(), &sandiq_bridge::pipe_name(&paths.home)) {
                        sandiq_core::config::log_event(&paths, &format!("bridge pipe error: {}", e.kind()));
                    }
                    app.manage(bridge);
                }
                _ => sandiq_core::config::log_event(&paths, "bridge init failed"),
            }

            build_tray(&handle)?;
            // the menu bar: Sandiq, Файл, Правка, Запись, Вид, Окно (macOS only;
            // elsewhere it would add a menu row inside the window)
            #[cfg(target_os = "macos")]
            app.set_menu(menubar::build(&handle)?)?;
            let mut shortcuts = Shortcuts::default();
            match app.global_shortcut().register(QUICK_SHORTCUT) {
                Ok(()) => shortcuts.quick = true,
                Err(e) => sandiq_core::config::log_event(&paths, &format!("shortcut not registered: {e}")),
            }
            app.manage(autotype::TypeState::default());
            app.manage(Resume::default());
            if sandiq_autotype::supported() {
                let got = app.global_shortcut().register(autotype::shortcut());
                if let Err(e) = &got {
                    sandiq_core::config::log_event(&paths, &format!("typing shortcut not registered: {e}"));
                }
                shortcuts.typing = Some(got.is_ok());
            }
            app.manage(shortcuts);
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Regular);

            // The page calls app_info as soon as it loads: the window is made
            // only after all command state is registered. The search window is
            // made on the first ⌥Space.
            show_main(&handle);
            Ok(())
        })
        .on_menu_event(|app, event| menubar::handle(app, &event))
        .on_window_event(|window, event| match event {
            // closing the main window keeps the app in the menu bar; the
            // window itself goes, unless it holds unsaved changes
            WindowEvent::CloseRequested { api, .. } if window.label() == "main" => {
                if let Some(w) = window.app_handle().get_webview_window("main") {
                    if windows::main_closing(&w) {
                        api.prevent_close();
                    }
                }
                // closed instead of unlocked: the shortcut is not waiting any more
                forget_unlock_request(window.app_handle());
            }
            WindowEvent::Destroyed => windows::destroyed(window.app_handle(), window.label()),
            WindowEvent::Focused(false) if window.label() == "quick" => {
                let _ = window.hide();
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            update::update_check,
            update::update_install,
            commands::activity,
            commands::check_master_password,
            commands::create_vault,
            commands::clone_vault,
            commands::import_vault,
            commands::import_preview,
            commands::import_apply,
            commands::import_remove_file,
            commands::unlock,
            commands::unlock_touch_id,
            commands::lock,
            commands::set_quick_unlock,
            commands::entries,
            commands::recent,
            commands::entry,
            commands::entry_for_edit,
            commands::reveal_field,
            commands::reveal_history_password,
            commands::sync_keep_local,
            commands::save_entry,
            commands::delete_entry,
            commands::restore_entry,
            commands::history,
            commands::history_version,
            commands::restore_version,
            commands::copy_field,
            commands::copy_text,
            commands::totp_code,
            commands::generate,
            commands::add_attachment,
            commands::save_attachment,
            commands::remove_attachment,
            commands::sync_now,
            commands::sync_with_new_password,
            commands::status,
            commands::set_remote,
            commands::github_device_start,
            commands::github_device_wait,
            commands::github_device_cancel,
            commands::github_access,
            commands::github_open,
            commands::github_set_token,
            commands::github_logout,
            commands::github_repos,
            commands::backup,
            commands::update_settings,
            commands::change_master_password,
            commands::pairing_answer,
            commands::pairings,
            commands::unpair,
            commands::install_browser_host,
            commands::vaults_list,
            commands::vault_switch,
            commands::vault_create,
            commands::vault_remote_list,
            commands::vault_connect,
            commands::vault_rename,
            commands::vault_remove,
            commands::env_servers,
            commands::env_push,
            commands::cli_status,
            commands::cli_install,
            commands::cli_remove,
            commands::counts,
            commands::password_problems,
            commands::snooze_backup,
            commands::open_in_main,
            commands::hide_quick,
            commands::show_main,
            commands::page_ready,
            commands::main_dirty,
            commands::pairing_requests,
            autotype::type_target,
            autotype::type_permission,
            autotype::type_entry,
            commands::data_dir,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Sandiq")
        .run(|app, event| match event {
            // the last window was closed: Sandiq stays in the menu bar
            RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
            // ⌘Q, the menu-bar "Quit" and a system shutdown all end up here:
            // lock, which also clears a password still on the clipboard
            RunEvent::ExitRequested { .. } | RunEvent::Exit => app.state::<Arc<Core>>().lock("quit"),
            // a click on the Dock icon with no window open
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { has_visible_windows: false, .. } => show_main(app),
            _ => {}
        });
}
