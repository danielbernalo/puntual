//! Woffu session token: a JWT taken from the `woffu.token` cookie after the user
//! logs in through the embedded Woffu web login.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};

/// Claim names seen for the user id across Woffu token versions.
const USER_ID_CLAIMS: &[&str] = &["UserId", "userId", "user_id", "nameid"];

#[derive(Clone, PartialEq, Eq)]
pub struct WoffuToken {
    raw: String,
    user_id: String,
    expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    #[error("the token is not a JWT")]
    NotAJwt,
    #[error("the token has no user id claim")]
    MissingUserId,
}

impl WoffuToken {
    pub fn parse(raw: &str) -> Result<Self, TokenError> {
        let raw = raw.trim();
        let mut parts = raw.split('.');
        let (Some(_header), Some(payload), Some(_signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(TokenError::NotAJwt);
        };
        let bytes = URL_SAFE_NO_PAD
            .decode(payload.trim_end_matches('='))
            .map_err(|_| TokenError::NotAJwt)?;
        let claims: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| TokenError::NotAJwt)?;

        let user_id = USER_ID_CLAIMS
            .iter()
            .find_map(|name| match claims.get(*name)? {
                serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .ok_or(TokenError::MissingUserId)?;
        let expires_at = claims
            .get("exp")
            .and_then(serde_json::Value::as_i64)
            .and_then(|secs| DateTime::from_timestamp(secs, 0));

        Ok(Self {
            raw: raw.to_string(),
            user_id,
            expires_at,
        })
    }

    /// The bearer value. Never log it.
    pub fn secret(&self) -> &str {
        &self.raw
    }

    pub fn user_id(&self) -> &str {
        &self.user_id
    }

    pub fn expires_at(&self) -> Option<DateTime<Utc>> {
        self.expires_at
    }

    /// True when the token expires within `margin` of `now` (or already expired).
    pub fn is_expired(&self, now: DateTime<Utc>, margin: chrono::Duration) -> bool {
        self.expires_at.is_some_and(|exp| now + margin >= exp)
    }
}

/// Redacts the secret so tokens never end up in logs or panic messages.
impl std::fmt::Debug for WoffuToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WoffuToken")
            .field("user_id", &self.user_id)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
pub(crate) fn test_jwt(claims: &serde_json::Value) -> String {
    let encode = |v: &serde_json::Value| URL_SAFE_NO_PAD.encode(v.to_string());
    format!(
        "{}.{}.signature",
        encode(&serde_json::json!({"alg": "HS256", "typ": "JWT"})),
        encode(claims)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_numeric_or_string_user_id_and_expiry() {
        let t = WoffuToken::parse(&test_jwt(&json!({"UserId": 1000001, "exp": 1_798_761_600})))
            .unwrap();
        assert_eq!(t.user_id(), "1000001");
        assert_eq!(t.expires_at().unwrap().timestamp(), 1_798_761_600);
        let t = WoffuToken::parse(&test_jwt(&json!({"userId": "42"}))).unwrap();
        assert_eq!(t.user_id(), "42");
        assert_eq!(t.expires_at(), None);
    }

    #[test]
    fn rejects_garbage_and_tokens_without_user() {
        assert_eq!(WoffuToken::parse("not-a-jwt"), Err(TokenError::NotAJwt));
        assert_eq!(WoffuToken::parse("a.%%%.c"), Err(TokenError::NotAJwt));
        assert_eq!(
            WoffuToken::parse(&test_jwt(&json!({"sub": "x"}))),
            Err(TokenError::MissingUserId)
        );
    }

    #[test]
    fn expiry_with_margin() {
        let t = WoffuToken::parse(&test_jwt(&json!({"UserId": 1, "exp": 1_000_000}))).unwrap();
        let at = |s| DateTime::from_timestamp(s, 0).unwrap();
        let margin = chrono::Duration::minutes(5);
        assert!(!t.is_expired(at(1_000_000 - 301), margin));
        assert!(t.is_expired(at(1_000_000 - 299), margin));
        let no_exp = WoffuToken::parse(&test_jwt(&json!({"UserId": 1}))).unwrap();
        assert!(!no_exp.is_expired(at(9_999_999_999), margin));
    }

    #[test]
    fn debug_never_prints_the_secret() {
        let raw = test_jwt(&json!({"UserId": 7}));
        let t = WoffuToken::parse(&raw).unwrap();
        assert!(!format!("{t:?}").contains(&raw));
        assert_eq!(t.secret(), raw);
    }
}
