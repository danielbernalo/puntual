//! The Woffu provider for one scheduler cycle or command, built from the
//! session in the keychain. The token goes straight from the keychain into the
//! client and is never logged, emitted or kept anywhere else.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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

/// How long a keychain read may wait (on an unlock or approval prompt) before
/// the keychain counts as unavailable for this cycle or command.
pub const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(30);

/// Reads the keychain off the async runtime, as it may wait on a prompt.
///
/// A read that does not answer within its timeout is reported as unavailable,
/// so a prompt nobody answers cannot stall the scheduler. While that read is
/// still waiting, later reads fail right away instead of stacking more
/// prompts.
#[derive(Debug, Clone)]
pub struct KeychainReader {
    timeout: Duration,
    /// A read timed out and has not returned yet.
    stuck: Arc<AtomicBool>,
}

impl KeychainReader {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            stuck: Arc::new(AtomicBool::new(false)),
        }
    }

    pub async fn read<F>(&self, read: F) -> Result<Option<StoredSession>, CredentialError>
    where
        F: FnOnce() -> Result<Option<StoredSession>, CredentialError> + Send + 'static,
    {
        if self.stuck.load(Ordering::SeqCst) {
            return Err(CredentialError::Unavailable(
                "an earlier keychain read is still waiting".to_string(),
            ));
        }
        let pending = PendingRead::new(Arc::clone(&self.stuck));
        let reader = pending.clone();
        let task = tauri::async_runtime::spawn_blocking(move || {
            let loaded = read();
            reader.finished();
            loaded
        });
        match tokio::time::timeout(self.timeout, task).await {
            Ok(Ok(loaded)) => loaded,
            Ok(Err(_)) => Err(CredentialError::Unavailable(
                "the keychain task failed".to_string(),
            )),
            Err(_) => {
                pending.timed_out();
                Err(CredentialError::Unavailable(
                    "the keychain did not answer in time".to_string(),
                ))
            }
        }
    }
}

/// One keychain read and the shared "a read is still waiting" flag.
#[derive(Debug, Clone)]
struct PendingRead {
    stuck: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl PendingRead {
    fn new(stuck: Arc<AtomicBool>) -> Self {
        Self {
            stuck,
            done: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The blocking read returned.
    fn finished(&self) {
        self.done.store(true, Ordering::SeqCst);
        self.stuck.store(false, Ordering::SeqCst);
    }

    /// The read did not answer within its timeout. If it returned in the
    /// meantime, nothing is left to clear the flag, so clear it here.
    fn timed_out(&self) {
        self.stuck.store(true, Ordering::SeqCst);
        if self.done.load(Ordering::SeqCst) {
            self.stuck.store(false, Ordering::SeqCst);
        }
    }
}

/// The reader every keychain load of the session goes through.
fn keychain() -> &'static KeychainReader {
    static READER: std::sync::OnceLock<KeychainReader> = std::sync::OnceLock::new();
    READER.get_or_init(|| KeychainReader::new(KEYCHAIN_TIMEOUT))
}

/// Builds the provider from the keychain, without blocking the async runtime.
pub async fn load_provider() -> ProviderLoad {
    let loaded = keychain().read(|| KeychainCredentialStore.load()).await;
    if let Err(CredentialError::Unavailable(reason)) = &loaded {
        eprintln!("puntual: keychain unavailable: {reason}");
    }
    provider_from(loaded)
}

/// Decides when to tell the user the keychain cannot be read: once when it
/// becomes unavailable, and again only after it was readable in between.
#[derive(Debug, Default)]
pub struct KeychainAlert {
    notified: bool,
}

/// Body of the notification sent when the keychain cannot be read.
pub const KEYCHAIN_UNAVAILABLE_MESSAGE: &str = "No se puede leer la sesión de Woffu del llavero del sistema. Puntual no fichará hasta que se pueda acceder a él.";

impl KeychainAlert {
    /// `true` when the user should be notified about `state`.
    pub fn observe(&mut self, state: SessionState) -> bool {
        match state {
            SessionState::KeychainUnavailable => !std::mem::replace(&mut self.notified, true),
            SessionState::Unknown => false,
            SessionState::Missing | SessionState::Ready => {
                self.notified = false;
                false
            }
        }
    }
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

    #[test]
    fn keychain_alert_notifies_once_per_outage() {
        let mut alert = KeychainAlert::default();
        assert!(!alert.observe(SessionState::Ready));
        assert!(alert.observe(SessionState::KeychainUnavailable));
        assert!(!alert.observe(SessionState::KeychainUnavailable));
        assert!(!alert.observe(SessionState::Unknown));
        assert!(!alert.observe(SessionState::KeychainUnavailable));
        assert!(!alert.observe(SessionState::Ready));
        assert!(alert.observe(SessionState::KeychainUnavailable));
        assert!(!alert.observe(SessionState::Missing));
        assert!(alert.observe(SessionState::KeychainUnavailable));
    }

    #[tokio::test]
    async fn keychain_reads_return_what_the_keychain_answers() {
        let reader = KeychainReader::new(Duration::from_secs(5));
        let read = reader
            .read(|| Ok(Some(session("acme.woffu.com", "t"))))
            .await;
        assert_eq!(read, Ok(Some(session("acme.woffu.com", "t"))));
        let read = reader.read(|| Err(CredentialError::Malformed)).await;
        assert_eq!(read, Err(CredentialError::Malformed));
    }

    #[tokio::test]
    async fn a_keychain_prompt_nobody_answers_times_out_without_stacking_reads() {
        let reader = KeychainReader::new(Duration::from_millis(50));
        let (answer, prompt) = std::sync::mpsc::channel::<()>();
        let read = reader
            .read(move || {
                // Waits like an unanswered unlock prompt.
                let _ = prompt.recv();
                Ok(None)
            })
            .await;
        assert!(
            matches!(read, Err(CredentialError::Unavailable(_))),
            "{read:?}"
        );

        // While that prompt waits, another read does not open a second one.
        let opened = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&opened);
        let read = reader
            .read(move || {
                flag.store(true, Ordering::SeqCst);
                Ok(None)
            })
            .await;
        assert!(matches!(read, Err(CredentialError::Unavailable(_))));
        assert!(!opened.load(Ordering::SeqCst));

        // Once the prompt is answered, reads work again.
        answer.send(()).unwrap();
        let mut read = Err(CredentialError::Malformed);
        for _ in 0..100 {
            read = reader.read(|| Ok(None)).await;
            if read.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(read, Ok(None));
    }

    #[test]
    fn a_read_that_finishes_just_before_its_timeout_is_handled_does_not_stay_stuck() {
        let stuck = Arc::new(AtomicBool::new(false));
        let read = PendingRead::new(Arc::clone(&stuck));
        // The prompt is answered right at the limit: the blocking read returns
        // after the deadline passed but before the timeout branch runs.
        read.finished();
        read.timed_out();
        assert!(!stuck.load(Ordering::SeqCst));
    }

    #[test]
    fn a_read_still_waiting_after_its_timeout_blocks_new_reads_until_it_returns() {
        let stuck = Arc::new(AtomicBool::new(false));
        let read = PendingRead::new(Arc::clone(&stuck));
        read.timed_out();
        assert!(stuck.load(Ordering::SeqCst));
        read.finished();
        assert!(!stuck.load(Ordering::SeqCst));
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
