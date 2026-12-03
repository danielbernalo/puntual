//! Interfaces the application needs from the outside world.

use std::future::Future;

use chrono::{NaiveDate, NaiveDateTime};

use crate::domain::day_status::CalendarDay;
use crate::domain::planner::SignKind;
use crate::domain::schedule::DaySchedule;
use crate::domain::state::AppState;

/// A sign already registered by the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisteredSign {
    pub at: NaiveDateTime,
    pub kind: SignKind,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("session expired or credentials rejected")]
    Unauthorized,
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected response: {0}")]
    Unexpected(String),
}

/// A time-tracking service such as Woffu.
pub trait TimeTrackingProvider: Send + Sync {
    /// Calendar days in `[from, to]`, both inclusive.
    fn calendar(
        &self,
        from: NaiveDate,
        to: NaiveDate,
    ) -> impl Future<Output = Result<Vec<CalendarDay>, ProviderError>> + Send;

    /// Theoretical schedule of `date`.
    fn schedule(
        &self,
        date: NaiveDate,
    ) -> impl Future<Output = Result<DaySchedule, ProviderError>> + Send;

    /// Signs registered on `date`, in chronological order.
    fn signs(
        &self,
        date: NaiveDate,
    ) -> impl Future<Output = Result<Vec<RegisteredSign>, ProviderError>> + Send;

    /// Registers a sign at the current instant. The provider toggles IN/OUT, so
    /// callers must check the state first and must never retry blindly.
    fn sign(&self) -> impl Future<Output = Result<(), ProviderError>> + Send;
}

/// A Woffu session persisted between runs: the company host (e.g.
/// `acme.woffu.com`) and the session token. The token is a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredSession {
    pub host: String,
    pub token: String,
}

/// Redacts the token so it never ends up in logs or panic messages.
impl std::fmt::Debug for StoredSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredSession")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

/// Credential store failures. Messages never include the stored token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CredentialError {
    #[error("credential store unavailable: {0}")]
    Unavailable(String),
    #[error("stored session is malformed")]
    Malformed,
}

/// Where the Woffu session is kept between runs (the OS keychain in production).
pub trait CredentialStore: Send + Sync {
    /// The saved session, or `None` when there is none.
    fn load(&self) -> Result<Option<StoredSession>, CredentialError>;
    fn save(&self, session: &StoredSession) -> Result<(), CredentialError>;
    /// Removes the saved session. Clearing an empty store succeeds.
    fn clear(&self) -> Result<(), CredentialError>;
}

/// In-memory [`CredentialStore`] for tests and previews.
#[derive(Debug, Default)]
pub struct MemoryCredentialStore {
    session: std::sync::Mutex<Option<StoredSession>>,
}

impl MemoryCredentialStore {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<StoredSession>> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl CredentialStore for MemoryCredentialStore {
    fn load(&self) -> Result<Option<StoredSession>, CredentialError> {
        Ok(self.slot().clone())
    }

    fn save(&self, session: &StoredSession) -> Result<(), CredentialError> {
        *self.slot() = Some(session.clone());
        Ok(())
    }

    fn clear(&self) -> Result<(), CredentialError> {
        *self.slot() = None;
        Ok(())
    }
}

/// A notification could not be shown. Callers log it and carry on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("notification failed: {0}")]
pub struct NotifyError(pub String);

/// Shows a desktop notification to the user.
pub trait Notifier: Send + Sync {
    fn notify(&self, title: &str, body: &str) -> Result<(), NotifyError>;
}

/// A notification as sent, recorded by [`RecordingNotifier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

/// [`Notifier`] that keeps every notification, for tests and previews.
#[derive(Debug, Default)]
pub struct RecordingNotifier {
    sent: std::sync::Mutex<Vec<Notification>>,
}

impl RecordingNotifier {
    pub fn sent(&self) -> Vec<Notification> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Bodies of every notification sent, in order.
    pub fn bodies(&self) -> Vec<String> {
        self.sent().into_iter().map(|n| n.body).collect()
    }
}

impl Notifier for RecordingNotifier {
    fn notify(&self, title: &str, body: &str) -> Result<(), NotifyError> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Notification {
                title: title.to_string(),
                body: body.to_string(),
            });
        Ok(())
    }
}

/// State store failures. The state holds no secrets, and neither do these.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StateError {
    /// The saved state could not be read as an [`AppState`]. Stores that keep
    /// it on disk move it aside first, so the caller can start fresh.
    #[error("saved state is corrupt: {0}")]
    Corrupt(String),
    /// The saved state has a version this build does not know. Moved aside too.
    #[error("saved state has unsupported version {0}")]
    UnsupportedVersion(u32),
    /// Reading or writing failed. A store that fails to read leaves the
    /// saved state where it is, so the caller must not save over it.
    #[error("state storage failed: {0}")]
    Io(String),
}

/// Where [`AppState`] is kept between runs (a JSON file in production).
pub trait StateStore: Send + Sync {
    /// The saved state, or `None` on first run.
    fn load(&self) -> Result<Option<AppState>, StateError>;
    fn save(&self, state: &AppState) -> Result<(), StateError>;
}

/// In-memory [`StateStore`] for tests and previews.
#[derive(Debug, Default)]
pub struct MemoryStateStore {
    state: std::sync::Mutex<Option<AppState>>,
    load_error: std::sync::Mutex<Option<StateError>>,
    save_error: std::sync::Mutex<Option<StateError>>,
    saves: std::sync::Mutex<u32>,
}

impl MemoryStateStore {
    pub fn with_state(state: AppState) -> Self {
        let store = Self::default();
        *store
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(state);
        store
    }

    /// Makes the next `load` fail with `error`, as a corrupt file would.
    pub fn failing_next_load(error: StateError) -> Self {
        let store = Self::default();
        *store
            .load_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(error);
        store
    }

    /// Makes the next `load` fail with `error` while the saved state stays,
    /// as a file that exists but cannot be read right now.
    pub fn with_load_error(self, error: StateError) -> Self {
        *self
            .load_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(error);
        self
    }

    /// Makes every `save` fail with `error` (nothing is stored) until called
    /// again with `None`, as a full disk would.
    pub fn fail_saves(&self, error: Option<StateError>) {
        *self
            .save_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = error;
    }

    /// The last saved state.
    pub fn saved(&self) -> Option<AppState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn save_count(&self) -> u32 {
        *self
            .saves
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl StateStore for MemoryStateStore {
    fn load(&self) -> Result<Option<AppState>, StateError> {
        let error = self
            .load_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        match error {
            Some(error) => Err(error),
            None => Ok(self.saved()),
        }
    }

    fn save(&self, state: &AppState) -> Result<(), StateError> {
        if let Some(error) = self
            .save_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return Err(error);
        }
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(state.clone());
        *self
            .saves
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> StoredSession {
        StoredSession {
            host: "acme.woffu.com".into(),
            token: "secret-token-value".into(),
        }
    }

    #[test]
    fn stored_session_debug_redacts_the_token() {
        let printed = format!("{:?}", session());
        assert!(printed.contains("acme.woffu.com"));
        assert!(!printed.contains("secret-token-value"));
    }

    #[test]
    fn memory_store_round_trip() {
        let store = MemoryCredentialStore::default();
        assert_eq!(store.load(), Ok(None));
        store.save(&session()).unwrap();
        assert_eq!(store.load(), Ok(Some(session())));
        store.clear().unwrap();
        assert_eq!(store.load(), Ok(None));
        assert_eq!(store.clear(), Ok(()));
    }

    #[test]
    fn memory_state_store_round_trip_and_one_shot_load_error() {
        let store = MemoryStateStore::failing_next_load(StateError::Corrupt("bad".into()));
        assert_eq!(store.load(), Err(StateError::Corrupt("bad".into())));
        assert_eq!(store.load(), Ok(None));
        let state = AppState::new(3);
        store.save(&state).unwrap();
        assert_eq!(store.load(), Ok(Some(state.clone())));
        assert_eq!(store.save_count(), 1);
        store.fail_saves(Some(StateError::Io("disk full".into())));
        assert_eq!(
            store.save(&AppState::new(4)),
            Err(StateError::Io("disk full".into()))
        );
        assert_eq!(store.saved(), Some(state));
        store.fail_saves(None);
        store.save(&AppState::new(4)).unwrap();
        assert_eq!(store.save_count(), 2);
    }

    #[test]
    fn recording_notifier_keeps_every_notification_in_order() {
        let notifier = RecordingNotifier::default();
        notifier.notify("Puntual", "uno").unwrap();
        notifier.notify("Puntual", "dos").unwrap();
        assert_eq!(notifier.bodies(), ["uno", "dos"]);
        assert_eq!(notifier.sent()[0].title, "Puntual");
    }
}
