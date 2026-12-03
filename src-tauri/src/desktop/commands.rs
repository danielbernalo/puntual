//! Tauri commands for the UI. Every change emits `status-changed`. Errors
//! are short codes (`{"error":"noSession"}`), never details that could quote
//! the session, and never text: the UI words them in Spanish.

use std::sync::Arc;

use chrono::NaiveDateTime;
use serde::Serialize;
use tauri::{AppHandle, State};

use super::session::{self, NoProvider, ProviderLoad};
use super::settings::{MAX_CATCH_UP_MINUTES, SettingsError, SettingsPatch, SettingsView};
use super::{Desktop, autostart};
use crate::adapters::woffu::client::WoffuClient;
use crate::application::engine::{
    Engine, Resolution, ResolveOutcome, SignNowOutcome, StatusSnapshot,
};
use crate::domain::planner::{JitterError, MAX_WINDOW_MINUTES};
use crate::domain::state::PendingDecision;
use crate::ports::{Notifier, StateStore, TimeTrackingProvider};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "error", content = "detail")]
pub enum CommandError {
    /// Not signed in to Woffu.
    NoSession,
    /// The keychain holding the session could not be read.
    KeychainUnavailable,
    /// The settings were not changed; the detail says why.
    InvalidSettings(InvalidSettings),
    /// A read-only request could not be answered: Woffu was unreachable or
    /// answered something unexpected, or the request itself was invalid.
    Unavailable,
}

/// Why a settings change was refused, e.g.
/// `{"reason":"catchUpTooLong","limit":60}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "reason")]
pub enum InvalidSettings {
    /// A jitter window is longer than `limit` minutes.
    WindowTooWide { limit: u32 },
    /// OUT may be late at least as much as IN, so worked time never shrinks.
    OutLateBelowInLate,
    /// The catch-up window is longer than `limit` minutes.
    CatchUpTooLong { limit: u32 },
}

impl From<JitterError> for InvalidSettings {
    fn from(error: JitterError) -> Self {
        match error {
            JitterError::TooWide => Self::WindowTooWide {
                limit: MAX_WINDOW_MINUTES,
            },
            JitterError::OutLateBelowInLate => Self::OutLateBelowInLate,
        }
    }
}

impl From<SettingsError> for InvalidSettings {
    fn from(error: SettingsError) -> Self {
        match error {
            SettingsError::Window(error) => error.into(),
            SettingsError::CatchUpTooLong => Self::CatchUpTooLong {
                limit: MAX_CATCH_UP_MINUTES,
            },
        }
    }
}

/// Acts on a decision. Ignoring one needs no session; signing does.
pub async fn resolve_decision_with<S: StateStore, N: Notifier, P: TimeTrackingProvider>(
    engine: &Engine<S, N>,
    provider: Result<&P, CommandError>,
    id: &str,
    action: Resolution,
    now: NaiveDateTime,
) -> Result<ResolveOutcome, CommandError> {
    match (provider, action) {
        (Ok(provider), _) => Ok(engine.resolve(provider, id, action, now).await),
        (Err(_), Resolution::Ignore) => Ok(engine.resolve(&NoProvider, id, action, now).await),
        (Err(error), Resolution::SignNow) => Err(error),
    }
}

/// Applies a settings patch, keeping the seed and the pause.
pub fn update_settings_with<S: StateStore, N: Notifier>(
    engine: &Engine<S, N>,
    patch: &SettingsPatch,
    now: NaiveDateTime,
) -> Result<SettingsView, CommandError> {
    let settings = patch
        .apply(&engine.settings())
        .map_err(|e| CommandError::InvalidSettings(e.into()))?;
    engine
        .set_settings(settings, now)
        .map_err(|e| CommandError::InvalidSettings(e.into()))?;
    Ok(SettingsView::from(&engine.settings()))
}

#[tauri::command]
pub fn status_snapshot(desktop: State<'_, Arc<Desktop>>) -> StatusSnapshot {
    desktop.engine.snapshot()
}

#[tauri::command]
pub fn pending_decisions(desktop: State<'_, Arc<Desktop>>) -> Vec<PendingDecision> {
    desktop.engine.snapshot().pending
}

/// `action` is `"signNow"` or `"ignore"`.
#[tauri::command]
pub async fn resolve_decision(
    app: AppHandle,
    desktop: State<'_, Arc<Desktop>>,
    id: String,
    action: Resolution,
) -> Result<ResolveOutcome, CommandError> {
    let provider = load_provider(&desktop).await;
    let outcome = resolve_decision_with(
        &desktop.engine,
        provider.as_ref().map_err(Clone::clone),
        &id,
        action,
        super::now(),
    )
    .await;
    super::status_changed(&app, &desktop);
    outcome
}

/// Signs once now. In dry run nothing is posted and the "would sign"
/// notification is shown instead.
#[tauri::command]
pub async fn sign_now(
    app: AppHandle,
    desktop: State<'_, Arc<Desktop>>,
) -> Result<SignNowOutcome, CommandError> {
    let provider = load_provider(&desktop).await?;
    let outcome = desktop.engine.sign_now(&provider, super::now()).await;
    super::status_changed(&app, &desktop);
    Ok(outcome)
}

#[tauri::command]
pub fn set_paused_today(app: AppHandle, desktop: State<'_, Arc<Desktop>>, paused: bool) {
    super::set_paused_today(&app, &desktop, paused);
}

#[tauri::command]
pub fn get_settings(desktop: State<'_, Arc<Desktop>>) -> SettingsView {
    SettingsView::from(&desktop.engine.settings())
}

/// Applies a partial change and runs a scheduler cycle with it right away.
#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    desktop: State<'_, Arc<Desktop>>,
    settings: SettingsPatch,
) -> Result<SettingsView, CommandError> {
    let before = desktop.engine.settings().autostart;
    let view = update_settings_with(&desktop.engine, &settings, super::now())?;
    if view.autostart != before {
        autostart::sync(&app, view.autostart);
    }
    desktop.wake();
    super::status_changed(&app, &desktop);
    Ok(view)
}

pub(super) async fn load_provider(desktop: &Desktop) -> Result<WoffuClient, CommandError> {
    let load = session::load_provider().await;
    desktop.set_session(load.state());
    match load {
        ProviderLoad::Ready(client) => Ok(client),
        ProviderLoad::Missing => Err(CommandError::NoSession),
        ProviderLoad::KeychainUnavailable => Err(CommandError::KeychainUnavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::engine::EngineOptions;
    use crate::application::fake::FakeProvider;
    use crate::domain::day_status::CalendarDay;
    use crate::domain::planner::JitterWindow;
    use crate::domain::planner::{PlannedSign, SignKind};
    use crate::domain::state::{AppState, DecisionReason, SignRef};
    use crate::ports::{MemoryStateStore, RecordingNotifier};
    use chrono::NaiveDate;
    use serde_json::json;

    type TestEngine = Engine<MemoryStateStore, RecordingNotifier>;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    }

    fn at(h: u32, m: u32) -> NaiveDateTime {
        today().and_hms_opt(h, m, 0).unwrap()
    }

    const ENTRY: &str = "2026-12-02T08:00-in";

    /// Live mode, with a catch-up decision for today's 08:00 entry.
    fn engine() -> TestEngine {
        let mut state = AppState::new(42);
        state.settings.window = JitterWindow::EXACT;
        state.settings.dry_run = false;
        let sign = SignRef::new(
            today(),
            0,
            &PlannedSign {
                kind: SignKind::In,
                theoretical: at(8, 0),
                planned: at(8, 0),
            },
        );
        assert!(state.raise_decision(sign, DecisionReason::CatchUp, at(8, 30)));
        let (engine, error) = Engine::load(
            MemoryStateStore::with_state(state),
            RecordingNotifier::default(),
            EngineOptions {
                verify_attempts: 2,
                verify_delay: std::time::Duration::ZERO,
            },
        );
        assert_eq!(error, None);
        engine
    }

    fn provider() -> FakeProvider {
        let today = CalendarDay {
            date: today(),
            ..Default::default()
        };
        FakeProvider::new(vec![today], at(9, 0))
    }

    fn pending(engine: &TestEngine) -> Vec<String> {
        let saved = engine.store().saved().unwrap();
        saved.pending.into_iter().map(|p| p.id).collect()
    }

    #[tokio::test]
    async fn ignoring_a_decision_needs_no_session() {
        let engine = engine();
        let outcome = resolve_decision_with::<_, _, FakeProvider>(
            &engine,
            Err(CommandError::NoSession),
            ENTRY,
            Resolution::Ignore,
            at(9, 0),
        )
        .await;
        assert_eq!(outcome, Ok(ResolveOutcome::Ignored));
        assert!(pending(&engine).is_empty());
    }

    #[tokio::test]
    async fn signing_a_decision_without_a_session_fails_and_keeps_it() {
        let engine = engine();
        let outcome = resolve_decision_with::<_, _, FakeProvider>(
            &engine,
            Err(CommandError::NoSession),
            ENTRY,
            Resolution::SignNow,
            at(9, 0),
        )
        .await;
        assert_eq!(outcome, Err(CommandError::NoSession));
        assert_eq!(engine.snapshot().pending_count, 1);
        assert!(engine.notifier().sent().is_empty());
    }

    #[tokio::test]
    async fn signing_a_decision_posts_once_through_the_engine() {
        let engine = engine();
        let provider = provider();
        let outcome =
            resolve_decision_with(&engine, Ok(&provider), ENTRY, Resolution::SignNow, at(9, 0))
                .await;
        assert_eq!(outcome, Ok(ResolveOutcome::Signed));
        assert_eq!(provider.sign_calls(), 1);
        assert!(pending(&engine).is_empty());
        assert_eq!(engine.notifier().bodies(), ["Entrada registrada 09:00"]);
    }

    #[test]
    fn the_resolution_comes_from_the_ui_in_camel_case() {
        let actions: Vec<Resolution> =
            serde_json::from_value(json!(["signNow", "ignore"])).unwrap();
        assert_eq!(actions, [Resolution::SignNow, Resolution::Ignore]);
    }

    #[test]
    fn updating_settings_saves_them_and_keeps_the_seed() {
        let engine = engine();
        let patch: SettingsPatch =
            serde_json::from_value(json!({"dryRun": true, "autostart": false})).unwrap();
        let view = update_settings_with(&engine, &patch, at(9, 0)).unwrap();
        assert!(view.dry_run);
        assert!(!view.autostart);
        let saved = engine.store().saved().unwrap().settings;
        assert!(saved.dry_run);
        assert!(!saved.autostart);
        assert_eq!(saved.seed, 42);
        assert_eq!(view, SettingsView::from(&saved));
    }

    #[test]
    fn invalid_settings_change_nothing() {
        let engine = engine();
        let saves = engine.store().save_count();
        let patch: SettingsPatch = serde_json::from_value(json!({
            "dryRun": true,
            "window": {"in_early": 40, "in_late": 0, "out_early": 0, "out_late": 0},
        }))
        .unwrap();
        let error = update_settings_with(&engine, &patch, at(9, 0)).unwrap_err();
        assert_eq!(
            error,
            CommandError::InvalidSettings(InvalidSettings::WindowTooWide { limit: 30 })
        );
        assert_eq!(engine.store().save_count(), saves);
        assert!(!engine.settings().dry_run);
    }

    #[test]
    fn errors_serialize_as_short_codes() {
        assert_eq!(
            serde_json::to_value(CommandError::NoSession).unwrap(),
            json!({"error": "noSession"})
        );
        assert_eq!(
            serde_json::to_value(CommandError::KeychainUnavailable).unwrap(),
            json!({"error": "keychainUnavailable"})
        );
    }

    /// The UI words invalid settings in Spanish from a stable reason code.
    #[test]
    fn invalid_settings_are_reason_codes_with_their_limit() {
        let engine = engine();
        let rejected = |patch: serde_json::Value| {
            let patch: SettingsPatch = serde_json::from_value(patch).unwrap();
            let error = update_settings_with(&engine, &patch, at(9, 0)).unwrap_err();
            serde_json::to_value(error).unwrap()
        };
        assert_eq!(
            rejected(json!({"catchUpMinutes": 90})),
            json!({"error": "invalidSettings", "detail": {"reason": "catchUpTooLong", "limit": 60}})
        );
        assert_eq!(
            rejected(json!({
                "window": {"in_early": 31, "in_late": 0, "out_early": 0, "out_late": 0}
            })),
            json!({"error": "invalidSettings", "detail": {"reason": "windowTooWide", "limit": 30}})
        );
        assert_eq!(
            rejected(json!({
                "window": {"in_early": 0, "in_late": 5, "out_early": 0, "out_late": 2}
            })),
            json!({"error": "invalidSettings", "detail": {"reason": "outLateBelowInLate"}})
        );
    }
}
