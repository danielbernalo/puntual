//! The desktop shell (specs S11, S12): Tauri glue around the engine. It owns
//! the background scheduler, the OS notifications, the tray, the window
//! behaviour and the commands the UI calls. Rules live in `application` and
//! `domain`; this module only wires them to Tauri.

pub mod autostart;
pub mod calendar;
pub mod commands;
pub mod notifier;
pub mod scheduler;
pub mod session;
pub mod settings;
pub mod tray;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use chrono::NaiveDateTime;
use tauri::{App, AppHandle, Emitter, Listener, Manager, Window, WindowEvent, Wry};

use crate::adapters::state_file::JsonStateFile;
use crate::application::engine::{Engine, EngineOptions};
use crate::login::SESSION_CHANGED_EVENT;
use notifier::TauriNotifier;
use session::SessionState;

/// Emitted with a [`StatusSnapshot`](crate::application::engine::StatusSnapshot)
/// after every scheduler cycle and every change made from the UI or the tray.
pub const STATUS_CHANGED_EVENT: &str = "status-changed";

pub const MAIN_WINDOW: &str = "main";

const STATE_FILE: &str = "state.json";

pub type AppEngine = Engine<JsonStateFile, TauriNotifier<Wry>>;

/// Shared by the scheduler, the tray and the commands (managed Tauri state).
pub struct Desktop {
    pub engine: AppEngine,
    wake: tokio::sync::Notify,
    session: Mutex<SessionState>,
    /// Without a tray, closing the window must quit, or the app could not be
    /// reached again.
    has_tray: AtomicBool,
}

impl Desktop {
    pub fn new(engine: AppEngine) -> Self {
        Self {
            engine,
            wake: tokio::sync::Notify::new(),
            session: Mutex::new(SessionState::Unknown),
            has_tray: AtomicBool::new(false),
        }
    }

    /// Runs a scheduler cycle now. A request made while a cycle runs is kept
    /// and served right after it.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    pub fn session(&self) -> SessionState {
        *self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_session(&self, state: SessionState) {
        *self.session.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }
}

/// Wall-clock "now" in local time, as the engine expects.
pub fn now() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// Builds the engine on the state file in the app data directory, the tray
/// and the autostart registration, and starts the background scheduler.
/// Nothing here is fatal: without a data directory the engine still runs and
/// reports the storage error, and without a tray the window simply quits on
/// close.
pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let path = match app.path().app_data_dir() {
        Ok(dir) => {
            if let Err(error) = std::fs::create_dir_all(&dir) {
                eprintln!("puntual: could not create the data directory: {error}");
            }
            dir.join(STATE_FILE)
        }
        Err(error) => {
            eprintln!("puntual: no app data directory: {error}");
            STATE_FILE.into()
        }
    };
    let (engine, error) = Engine::load(
        JsonStateFile::new(path),
        TauriNotifier::new(handle.clone()),
        EngineOptions::default(),
    );
    if let Some(error) = error {
        eprintln!("puntual: the saved state could not be read, starting fresh: {error}");
    }
    let desktop = Arc::new(Desktop::new(engine));
    app.manage(Arc::clone(&desktop));

    // Defaults stand in for settings that could not be read: they must not
    // change the user's autostart registration.
    if desktop.engine.state_loaded() {
        autostart::sync(&handle, desktop.engine.settings().autostart);
    }
    match tray::create(&handle, &desktop) {
        Ok(()) => desktop.has_tray.store(true, Ordering::Relaxed),
        Err(error) => eprintln!("puntual: could not create the tray icon: {error}"),
    }

    let woken = Arc::clone(&desktop);
    handle.listen(SESSION_CHANGED_EVENT, move |_| woken.wake());

    scheduler::spawn(handle, desktop);
    Ok(())
}

/// Refreshes the tray and tells the UI the status changed.
pub fn status_changed(app: &AppHandle, desktop: &Desktop) {
    tray::refresh(app, desktop);
    let _ = app.emit(STATUS_CHANGED_EVENT, desktop.engine.snapshot());
}

/// Pauses or resumes automatic signing for today; resuming runs a cycle now.
pub fn set_paused_today(app: &AppHandle, desktop: &Desktop, paused: bool) {
    desktop.engine.set_paused_today(paused, now());
    desktop.wake();
    status_changed(app, desktop);
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Left click on the tray icon.
pub fn toggle_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
    } else {
        show_main_window(app);
    }
}

/// Closing the main window hides it to the tray; "Salir" quits.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    let has_tray = window
        .try_state::<Arc<Desktop>>()
        .is_some_and(|desktop| desktop.has_tray.load(Ordering::Relaxed));
    if window.label() == MAIN_WINDOW && has_tray {
        api.prevent_close();
        let _ = window.hide();
    }
}
