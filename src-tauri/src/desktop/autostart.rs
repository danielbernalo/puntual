//! Start at login (spec S12), following `Settings::autostart` (on by default).
//! Failures are logged and never stop the app.

use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartChange {
    Enable,
    Disable,
}

/// What to change so the OS registration matches the setting.
pub fn autostart_change(wanted: bool, enabled: bool) -> Option<AutostartChange> {
    match (wanted, enabled) {
        (true, false) => Some(AutostartChange::Enable),
        (false, true) => Some(AutostartChange::Disable),
        _ => None,
    }
}

/// Makes the OS registration match `wanted`. Debug builds are left alone, so
/// development binaries never end up starting at login.
pub fn sync(app: &AppHandle, wanted: bool) {
    if cfg!(debug_assertions) {
        return;
    }
    let manager = app.autolaunch();
    let enabled = match manager.is_enabled() {
        Ok(enabled) => enabled,
        Err(error) => {
            eprintln!("puntual: could not read the autostart state: {error}");
            return;
        }
    };
    let result = match autostart_change(wanted, enabled) {
        Some(AutostartChange::Enable) => manager.enable(),
        Some(AutostartChange::Disable) => manager.disable(),
        None => Ok(()),
    };
    if let Err(error) = result {
        eprintln!("puntual: could not update autostart: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_what_differs() {
        assert_eq!(autostart_change(true, false), Some(AutostartChange::Enable));
        assert_eq!(
            autostart_change(false, true),
            Some(AutostartChange::Disable)
        );
        assert_eq!(autostart_change(true, true), None);
        assert_eq!(autostart_change(false, false), None);
    }
}
