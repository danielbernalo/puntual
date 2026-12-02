//! Interfaces the application needs from the outside world.

use std::future::Future;

use chrono::{NaiveDate, NaiveDateTime};

use crate::domain::day_status::CalendarDay;
use crate::domain::planner::SignKind;
use crate::domain::schedule::DaySchedule;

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
}
