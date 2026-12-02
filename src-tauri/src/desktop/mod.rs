//! The desktop shell (specs S11, S12): Tauri glue around the engine. It owns
//! the background scheduler, the OS notifications, the tray, the window
//! behaviour and the commands the UI calls. Rules live in `application` and
//! `domain`; this module only wires them to Tauri.

pub mod notifier;
pub mod scheduler;
pub mod session;

use std::sync::{Arc, Mutex, PoisonError};

use chrono::NaiveDateTime;
use tauri::{App, AppHandle, Emitter, Listener, Manager, Wry};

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
}

impl Desktop {
    pub fn new(engine: AppEngine) -> Self {
        Self {
            engine,
            wake: tokio::sync::Notify::new(),
            session: Mutex::new(SessionState::Unknown),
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

/// Builds the engine on the state file in the app data directory and starts
/// the background scheduler. Nothing here is fatal: without a data directory
/// the engine still runs and reports the storage error.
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

    let woken = Arc::clone(&desktop);
    handle.listen(SESSION_CHANGED_EVENT, move |_| woken.wake());

    scheduler::spawn(handle, desktop);
    Ok(())
}

/// Tells the UI the status changed.
pub fn status_changed(app: &AppHandle, desktop: &Desktop) {
    let _ = app.emit(STATUS_CHANGED_EVENT, desktop.engine.snapshot());
}
