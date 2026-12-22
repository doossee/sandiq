//! The two windows are made when they are needed, not at start, and the main
//! window is really closed when the user closes it (the app stays in the menu
//! bar). Each window's page is a whole browser engine process, about 70 MB:
//! a Sandiq that waits in the menu bar holds none of them. The vault itself
//! stays open in this process either way.
//!
//! The search window, once made, is kept while it is in use (⌥Space then opens
//! it at once) and closed after `QUICK_IDLE` without use: making it again takes
//! about a quarter of a second.
//!
//! A page made just now does not listen to events yet: what is meant for it
//! (an unlock request, a search, a menu command) waits until the page says it
//! is ready (`page_ready`).

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, WebviewWindowBuilder};

type Job = Box<dyn FnOnce(&WebviewWindow) + Send>;

#[derive(Default)]
pub struct Windows {
    slots: Mutex<HashMap<String, Slot>>,
    /// Where the main window was when it was closed: it comes back there.
    main_place: Mutex<Option<Place>>,
    /// The main window has an entry with unsaved changes: closing it only hides it.
    main_dirty: Mutex<bool>,
    /// When the search window was last seen on screen.
    quick_seen: Mutex<Option<Instant>>,
}

#[derive(Default)]
struct Slot {
    /// the page has loaded and listens to events
    ready: bool,
    /// the window is being made
    building: bool,
    /// what waits for the page
    jobs: Vec<Job>,
}

#[derive(Clone, Copy)]
struct Place {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    maximized: bool,
}

/// How long a new page may take to say it is ready before what waits for it
/// runs anyway.
const READY_WAIT: Duration = Duration::from_secs(5);

/// The search window not used for this long is closed.
const QUICK_IDLE: Duration = Duration::from_secs(10 * 60);

fn state(app: &AppHandle) -> tauri::State<'_, Windows> {
    app.state::<Windows>()
}

/// Does `f` with the window `label` on the main thread once its page listens
/// to events; makes the window (hidden: `f` shows it) if it is not open.
pub fn with(app: &AppHandle, label: &str, f: impl FnOnce(&WebviewWindow) + Send + 'static) {
    let windows = state(app);
    let mut slots = windows.slots.lock().unwrap_or_else(|e| e.into_inner());
    let slot = slots.entry(label.to_string()).or_default();
    let exists = app.get_webview_window(label).is_some();
    if exists && slot.ready {
        drop(slots);
        run(app, label, vec![Box::new(f)]);
        return;
    }
    slot.jobs.push(Box::new(f));
    if exists || slot.building {
        return; // its page is loading: the job runs when it is ready
    }
    slot.building = true;
    drop(slots);
    let (app, label) = (app.clone(), label.to_string());
    // not on the main thread: on Windows making a webview from an event
    // handler of the main thread deadlocks
    std::thread::spawn(move || {
        if let Err(e) = build(&app, &label) {
            if let Some(core) = app.try_state::<std::sync::Arc<crate::core::Core>>() {
                sandiq_core::config::log_event(&core.paths(), &format!("window {label}: {e}"));
            }
            state(&app).slots.lock().unwrap_or_else(|e| e.into_inner()).remove(&label);
            return;
        }
        std::thread::sleep(READY_WAIT);
        page_ready(&app, &label);
    });
}

fn build(app: &AppHandle, label: &str) -> tauri::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == label)
        .cloned()
        .ok_or_else(|| tauri::Error::WindowNotFound)?;
    let window = WebviewWindowBuilder::from_config(app, &config)?.visible(false).build()?;
    if label == "main" {
        let place = *state(app).main_place.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = place {
            let _ = window.set_size(p.size);
            let _ = window.set_position(p.position);
            if p.maximized {
                let _ = window.maximize();
            }
        }
    }
    Ok(())
}

fn run(app: &AppHandle, label: &str, jobs: Vec<Job>) {
    let (app2, label) = (app.clone(), label.to_string());
    let _ = app.run_on_main_thread(move || match app2.get_webview_window(&label) {
        Some(w) => {
            for job in jobs {
                job(&w);
            }
        }
        // closed in the meantime (the idle search window): made again
        None => {
            for job in jobs {
                with(&app2, &label, job);
            }
        }
    });
}

/// The page of the window `label` has loaded and listens: what waited for it runs.
pub fn page_ready(app: &AppHandle, label: &str) {
    let windows = state(app);
    let jobs = {
        let mut slots = windows.slots.lock().unwrap_or_else(|e| e.into_inner());
        let slot = slots.entry(label.to_string()).or_default();
        slot.ready = true;
        slot.building = false;
        std::mem::take(&mut slot.jobs)
    };
    if !jobs.is_empty() {
        run(app, label, jobs);
    }
}

/// The window is gone: the next request makes a new one.
pub fn destroyed(app: &AppHandle, label: &str) {
    state(app).slots.lock().unwrap_or_else(|e| e.into_inner()).remove(label);
}

/// Called every second: closes the search window after `QUICK_IDLE` hidden.
pub fn tick(app: &AppHandle) {
    let windows = state(app);
    let Some(w) = app.get_webview_window("quick") else {
        *windows.quick_seen.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return;
    };
    let now = Instant::now();
    let mut seen = windows.quick_seen.lock().unwrap_or_else(|e| e.into_inner());
    if w.is_visible().unwrap_or(true) || seen.is_none() {
        *seen = Some(now);
        return;
    }
    if seen.is_some_and(|t| now.duration_since(t) >= QUICK_IDLE) {
        *seen = None;
        let _ = app.run_on_main_thread(move || {
            if !w.is_visible().unwrap_or(true) {
                let _ = w.destroy();
            }
        });
    }
}

/// Shows the window and gives it the keyboard.
pub fn present(w: &WebviewWindow) {
    let _ = w.show();
    let _ = w.unminimize();
    let _ = w.set_focus();
}

/// The main window asks to be closed. With unsaved changes it is only hidden
/// (they are there when it comes back); otherwise it really closes, and where
/// it was is remembered for next time. Returns whether to keep it open.
pub fn main_closing(w: &WebviewWindow) -> bool {
    let app = w.app_handle();
    let windows = state(app);
    if *windows.main_dirty.lock().unwrap_or_else(|e| e.into_inner()) {
        let _ = w.hide();
        return true;
    }
    let maximized = w.is_maximized().unwrap_or(false);
    if let (Ok(position), Ok(size)) = (w.outer_position(), w.inner_size()) {
        // a maximized window keeps its size from before for when it is restored
        let old = *windows.main_place.lock().unwrap_or_else(|e| e.into_inner());
        let size = match (maximized, old) {
            (true, Some(o)) => o.size,
            _ => size,
        };
        *windows.main_place.lock().unwrap_or_else(|e| e.into_inner()) = Some(Place { position, size, maximized });
    }
    false
}

/// Whether the main window has an entry with unsaved changes (set by the page).
pub fn set_main_dirty(app: &AppHandle, dirty: bool) {
    *state(app).main_dirty.lock().unwrap_or_else(|e| e.into_inner()) = dirty;
}
