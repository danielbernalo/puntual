//! OS keychain credential store: macOS Keychain, Windows Credential Manager or the
//! Secret Service on Linux (via `keyring`'s v1 API, which picks the native store).
//!
//! The session is stored as JSON `{"host": "...", "token": "..."}` under service
//! [`SERVICE`] and user [`USER`]. Errors never include the stored token.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::ports::{CredentialError, CredentialStore, StoredSession};

pub const SERVICE: &str = "dev.puntual.app";
pub const USER: &str = "woffu-session";

/// [`CredentialStore`] backed by the OS keychain.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeychainCredentialStore;

impl KeychainCredentialStore {
    fn entry() -> Result<keyring::Entry, CredentialError> {
        keyring::Entry::new(SERVICE, USER).map_err(map_error)
    }
}

impl CredentialStore for KeychainCredentialStore {
    fn load(&self) -> Result<Option<StoredSession>, CredentialError> {
        load_result(Self::entry()?.get_password())
    }

    fn save(&self, session: &StoredSession) -> Result<(), CredentialError> {
        Self::entry()?
            .set_password(&encode(session))
            .map_err(map_error)
    }

    fn clear(&self) -> Result<(), CredentialError> {
        clear_result(Self::entry()?.delete_credential())
    }
}

#[derive(Serialize, Deserialize)]
struct Record<'a> {
    host: Cow<'a, str>,
    token: Cow<'a, str>,
}

fn encode(session: &StoredSession) -> String {
    let record = Record {
        host: Cow::Borrowed(&session.host),
        token: Cow::Borrowed(&session.token),
    };
    serde_json::to_string(&record).expect("a record of two strings always serializes")
}

/// Parse errors are dropped on purpose: they may quote the stored token.
fn decode(json: &str) -> Result<StoredSession, CredentialError> {
    let record: Record<'_> = serde_json::from_str(json).map_err(|_| CredentialError::Malformed)?;
    Ok(StoredSession {
        host: record.host.into_owned(),
        token: record.token.into_owned(),
    })
}

fn load_result(read: keyring::Result<String>) -> Result<Option<StoredSession>, CredentialError> {
    match read {
        Ok(json) => decode(&json).map(Some),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(map_error(error)),
    }
}

fn clear_result(deleted: keyring::Result<()>) -> Result<(), CredentialError> {
    match deleted {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(map_error(error)),
    }
}

/// Variants that carry stored data become [`CredentialError::Malformed`] without
/// it; the rest keep the platform reason, which never contains the secret.
fn map_error(error: keyring::Error) -> CredentialError {
    match error {
        keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(..) => {
            CredentialError::Malformed
        }
        keyring::Error::PlatformFailure(reason) | keyring::Error::NoStorageAccess(reason) => {
            CredentialError::Unavailable(reason.to_string())
        }
        keyring::Error::Ambiguous(_) => {
            CredentialError::Unavailable("several matching keychain entries".to_string())
        }
        other => CredentialError::Unavailable(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TOKEN: &str = "header.payload.signature";

    fn session() -> StoredSession {
        StoredSession {
            host: "acme.woffu.com".into(),
            token: TOKEN.into(),
        }
    }

    #[test]
    fn encodes_host_and_token_as_json() {
        let value: serde_json::Value = serde_json::from_str(&encode(&session())).unwrap();
        assert_eq!(value, json!({"host": "acme.woffu.com", "token": TOKEN}));
    }

    #[test]
    fn json_round_trip() {
        assert_eq!(decode(&encode(&session())), Ok(session()));
    }

    #[test]
    fn malformed_json_is_rejected_without_echoing_it() {
        let stored = format!("{{\"host\": \"acme.woffu.com\", \"tok\": \"{TOKEN}\"}}");
        let error = decode(&stored).unwrap_err();
        assert_eq!(error, CredentialError::Malformed);
        assert!(!error.to_string().contains(TOKEN));
        assert_eq!(decode("not json"), Err(CredentialError::Malformed));
    }

    #[test]
    fn missing_entry_loads_as_none_and_clears_ok() {
        assert_eq!(load_result(Err(keyring::Error::NoEntry)), Ok(None));
        assert_eq!(clear_result(Err(keyring::Error::NoEntry)), Ok(()));
        assert_eq!(clear_result(Ok(())), Ok(()));
    }

    #[test]
    fn stored_entry_loads_the_session() {
        assert_eq!(load_result(Ok(encode(&session()))), Ok(Some(session())));
    }

    #[test]
    fn store_errors_never_include_the_secret() {
        let bad = load_result(Err(keyring::Error::BadEncoding(TOKEN.as_bytes().to_vec())));
        assert_eq!(bad, Err(CredentialError::Malformed));

        let locked = map_error(keyring::Error::NoStorageAccess("keychain is locked".into()));
        assert_eq!(
            locked,
            CredentialError::Unavailable("keychain is locked".into())
        );

        let corrupt = map_error(keyring::Error::BadDataFormat(
            TOKEN.as_bytes().to_vec(),
            TOKEN.into(),
        ));
        assert_eq!(corrupt, CredentialError::Malformed);

        let missing_store = map_error(keyring::Error::NoDefaultStore);
        assert!(matches!(missing_store, CredentialError::Unavailable(_)));
    }
}
