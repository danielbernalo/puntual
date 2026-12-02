//! Settings as the UI sees and changes them. The per-install jitter seed is
//! never shown and cannot be changed: a patch naming it is rejected.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::domain::planner::{JitterError, JitterWindow};
use crate::domain::state::Settings;

/// Longest catch-up window the UI may set. A longer one would let Puntual
/// sign far from the planned time without asking (spec S6).
pub const MAX_CATCH_UP_MINUTES: u32 = 60;

/// Settings for the UI: everything but the seed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub window: JitterWindow,
    pub catch_up_minutes: u32,
    pub sign_breaks: bool,
    pub dry_run: bool,
    pub autostart: bool,
    pub paused_on: Option<NaiveDate>,
}

impl From<&Settings> for SettingsView {
    fn from(settings: &Settings) -> Self {
        Self {
            window: settings.window,
            catch_up_minutes: settings.catch_up_minutes,
            sign_breaks: settings.sign_breaks,
            dry_run: settings.dry_run,
            autostart: settings.autostart,
            paused_on: settings.paused_on,
        }
    }
}

/// A partial change from the UI; absent fields stay as they are. The pause
/// has its own command, and the seed is not a field, so naming either fails.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    pub window: Option<JitterWindow>,
    pub catch_up_minutes: Option<u32>,
    pub sign_breaks: Option<bool>,
    pub dry_run: Option<bool>,
    pub autostart: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    Window(#[from] JitterError),
    #[error("the catch-up window is limited to {MAX_CATCH_UP_MINUTES} minutes")]
    CatchUpTooLong,
}

impl SettingsPatch {
    /// `current` with this patch applied, validated.
    pub fn apply(&self, current: &Settings) -> Result<Settings, SettingsError> {
        let window = match self.window {
            Some(w) => JitterWindow::new(w.in_early, w.in_late, w.out_early, w.out_late)?,
            None => current.window,
        };
        let catch_up_minutes = self.catch_up_minutes.unwrap_or(current.catch_up_minutes);
        if catch_up_minutes > MAX_CATCH_UP_MINUTES {
            return Err(SettingsError::CatchUpTooLong);
        }
        Ok(Settings {
            window,
            catch_up_minutes,
            sign_breaks: self.sign_breaks.unwrap_or(current.sign_breaks),
            dry_run: self.dry_run.unwrap_or(current.dry_run),
            autostart: self.autostart.unwrap_or(current.autostart),
            ..current.clone()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn current() -> Settings {
        Settings::new(42)
    }

    #[test]
    fn the_view_hides_the_seed() {
        let mut settings = current();
        settings.paused_on = NaiveDate::from_ymd_opt(2026, 12, 2);
        let view = SettingsView::from(&settings);
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            json!({
                "window": {"in_early": 6, "in_late": 1, "out_early": 0, "out_late": 8},
                "catchUpMinutes": 10,
                "signBreaks": false,
                "dryRun": true,
                "autostart": true,
                "pausedOn": "2026-12-02",
            })
        );
    }

    #[test]
    fn a_patch_changes_only_its_fields_and_keeps_the_seed() {
        let patch: SettingsPatch = serde_json::from_value(json!({
            "dryRun": false,
            "catchUpMinutes": 15,
            "window": {"in_early": 3, "in_late": 0, "out_early": 0, "out_late": 5},
        }))
        .unwrap();
        let updated = patch.apply(&current()).unwrap();
        assert_eq!(
            updated,
            Settings {
                window: JitterWindow::new(3, 0, 0, 5).unwrap(),
                catch_up_minutes: 15,
                dry_run: false,
                ..current()
            }
        );
        assert_eq!(updated.seed, 42);
        assert_eq!(
            SettingsPatch::default().apply(&current()).unwrap(),
            current()
        );
    }

    #[test]
    fn a_patch_naming_the_seed_or_the_pause_is_rejected() {
        for field in [json!({"seed": 1}), json!({"pausedOn": "2026-12-02"})] {
            assert!(
                serde_json::from_value::<SettingsPatch>(field.clone()).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn an_invalid_window_or_catch_up_is_rejected() {
        let too_wide = SettingsPatch {
            window: Some(JitterWindow {
                in_early: 31,
                ..JitterWindow::NATURAL
            }),
            ..SettingsPatch::default()
        };
        assert_eq!(
            too_wide.apply(&current()),
            Err(SettingsError::Window(JitterError::TooWide))
        );
        let shrinking = SettingsPatch {
            window: Some(JitterWindow {
                in_early: 0,
                in_late: 5,
                out_early: 0,
                out_late: 2,
            }),
            ..SettingsPatch::default()
        };
        assert_eq!(
            shrinking.apply(&current()),
            Err(SettingsError::Window(JitterError::OutLateBelowInLate))
        );
        let late = SettingsPatch {
            catch_up_minutes: Some(MAX_CATCH_UP_MINUTES + 1),
            ..SettingsPatch::default()
        };
        assert_eq!(late.apply(&current()), Err(SettingsError::CatchUpTooLong));
        let longest = SettingsPatch {
            catch_up_minutes: Some(MAX_CATCH_UP_MINUTES),
            ..SettingsPatch::default()
        };
        assert!(longest.apply(&current()).is_ok());
    }
}
