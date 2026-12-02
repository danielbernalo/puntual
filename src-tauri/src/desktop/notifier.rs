//! [`Notifier`] backed by the operating system's notifications.

use tauri::{AppHandle, Runtime};
use tauri_plugin_notification::NotificationExt;

use crate::ports::{Notifier, NotifyError};

pub struct TauriNotifier<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> TauriNotifier<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

impl<R: Runtime> Notifier for TauriNotifier<R> {
    fn notify(&self, title: &str, body: &str) -> Result<(), NotifyError> {
        self.app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|error| NotifyError(error.to_string()))
    }
}
