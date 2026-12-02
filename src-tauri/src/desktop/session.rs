//! The Woffu provider for one scheduler cycle or command, built from the
//! session in the keychain. The token goes straight from the keychain into the
//! client and is never logged, emitted or kept anywhere else.

use chrono::NaiveDate;
use serde::Serialize;

use crate::adapters::keychain::KeychainCredentialStore;
use crate::adapters::woffu::client::WoffuClient;
use crate::adapters::woffu::token::WoffuToken;
use crate::domain::day_status::CalendarDay;
use crate::domain::schedule::DaySchedule;
use crate::ports::{
    CredentialError, CredentialStore, ProviderError, RegisteredSign, StoredSession,
    TimeTrackingProvider,
};

/// What the scheduler last knew about the stored session, for the tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionState {
    /// Not read yet.
    Unknown,
    /// No usable session: never signed in, logged out, or a stored session
    /// that is not valid any more.
    Missing,
    Ready,
    KeychainUnavailable,
}

/// A provider ready to use, or why there is none.
#[derive(Debug)]
pub enum ProviderLoad {
    Ready(WoffuClient),
    Missing,
    KeychainUnavailable,
}

impl ProviderLoad {
    pub fn state(&self) -> SessionState {
        match self {
            Self::Ready(_) => SessionState::Ready,
            Self::Missing => SessionState::Missing,
            Self::KeychainUnavailable => SessionState::KeychainUnavailable,
        }
    }
}

/// Builds the provider from a keychain read. An expired token still builds
/// one: Woffu rejects it and the engine notifies the expiry once.
pub fn provider_from(loaded: Result<Option<StoredSession>, CredentialError>) -> ProviderLoad {
    let session = match loaded {
        Ok(Some(session)) => session,
        Ok(None) | Err(CredentialError::Malformed) => return ProviderLoad::Missing,
        Err(CredentialError::Unavailable(_)) => return ProviderLoad::KeychainUnavailable,
    };
    WoffuToken::parse(&session.token)
        .ok()
        .and_then(|token| WoffuClient::new(&session.host, token).ok())
        .map_or(ProviderLoad::Missing, ProviderLoad::Ready)
}

/// Reads the keychain off the async runtime (it may wait on an unlock prompt).
pub async fn load_provider() -> ProviderLoad {
    let loaded = tauri::async_runtime::spawn_blocking(|| KeychainCredentialStore.load())
        .await
        .unwrap_or_else(|_| {
            Err(CredentialError::Unavailable(
                "the keychain task failed".to_string(),
            ))
        });
    if let Err(CredentialError::Unavailable(reason)) = &loaded {
        eprintln!("puntual: keychain unavailable: {reason}");
    }
    provider_from(loaded)
}

/// Stands in for Woffu when there is no session, for engine calls that never
/// reach the provider (ignoring a decision). Every call fails; nothing is
/// ever signed.
pub struct NoProvider;

fn no_session() -> ProviderError {
    ProviderError::Network("no Woffu session".to_string())
}

impl TimeTrackingProvider for NoProvider {
    async fn calendar(
        &self,
        _from: NaiveDate,
        _to: NaiveDate,
    ) -> Result<Vec<CalendarDay>, ProviderError> {
        Err(no_session())
    }

    async fn schedule(&self, _date: NaiveDate) -> Result<DaySchedule, ProviderError> {
        Err(no_session())
    }

    async fn signs(&self, _date: NaiveDate) -> Result<Vec<RegisteredSign>, ProviderError> {
        Err(no_session())
    }

    async fn sign(&self) -> Result<(), ProviderError> {
        Err(no_session())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::woffu::token::test_jwt;
    use serde_json::json;

    fn session(host: &str, token: &str) -> StoredSession {
        StoredSession {
            host: host.into(),
            token: token.into(),
        }
    }

    fn jwt() -> String {
        test_jwt(&json!({"UserId": 1000001, "exp": 1_900_000_000}))
    }

    #[test]
    fn a_valid_session_builds_the_woffu_client() {
        let load = provider_from(Ok(Some(session("acme.woffu.com", &jwt()))));
        assert_eq!(load.state(), SessionState::Ready);
        let ProviderLoad::Ready(client) = load else {
            unreachable!()
        };
        assert_eq!(client.base_url(), "https://acme.woffu.com");
        assert!(!format!("{client:?}").contains(&jwt()));
    }

    #[test]
    fn no_or_unusable_session_is_missing() {
        assert_eq!(provider_from(Ok(None)).state(), SessionState::Missing);
        assert_eq!(
            provider_from(Ok(Some(session("acme.woffu.com", "garbage")))).state(),
            SessionState::Missing
        );
        assert_eq!(
            provider_from(Ok(Some(session("evil.example.com", &jwt())))).state(),
            SessionState::Missing
        );
        assert_eq!(
            provider_from(Err(CredentialError::Malformed)).state(),
            SessionState::Missing
        );
    }

    #[test]
    fn an_unreadable_keychain_is_reported() {
        let load = provider_from(Err(CredentialError::Unavailable("locked".into())));
        assert_eq!(load.state(), SessionState::KeychainUnavailable);
    }

    #[tokio::test]
    async fn no_provider_never_signs() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        assert!(NoProvider.sign().await.is_err());
        assert!(NoProvider.signs(today).await.is_err());
        assert!(NoProvider.calendar(today, today).await.is_err());
        assert!(NoProvider.schedule(today).await.is_err());
    }
}
