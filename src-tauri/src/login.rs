//! Embedded Woffu web login (spec S9).
//!
//! Puntual is not a registered OAuth client, so a localhost callback cannot work.
//! Instead it opens the real Woffu site in a separate webview window, the user logs
//! in there (password, Microsoft OAuth, MFA), and Puntual reads the `woffu.token`
//! cookie (a JWT) from that webview and stores `{host, token}` in the OS keychain.
//!
//! Tauri commands (register them in `lib.rs`):
//! - `open_woffu_login`: opens (or focuses) the `woffu-login` window and watches it.
//! - `session_status`: [`SessionStatus`] of the stored session; never the token.
//! - `logout`: clears the stored session and, best effort, Woffu cookies.
//!
//! Events emitted to the app:
//! - `session-changed` (no payload): after a login is saved or after logout. The
//!   background scheduler listens to it and runs a cycle right away.
//! - `login-failed` ([`LoginFailure`] payload, e.g. `{"reason":"timeout"}`): the
//!   login timed out or the session could not be saved.
//!
//! Security: the login window loads remote content, so it must never get IPC
//! access. `capabilities/default.json` only targets the `main` window; do not add a
//! capability for `woffu-login`. Navigation is not restricted because Microsoft
//! login pages are part of the flow.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

use crate::adapters::keychain::KeychainCredentialStore;
use crate::adapters::woffu::token::WoffuToken;
use crate::desktop::commands::CommandError;
use crate::ports::{CredentialError, CredentialStore, StoredSession};

pub const LOGIN_WINDOW: &str = "woffu-login";
pub const SESSION_CHANGED_EVENT: &str = "session-changed";
pub const LOGIN_FAILED_EVENT: &str = "login-failed";

const TOKEN_COOKIE: &str = "woffu.token";
const LOGIN_URL: &str = "https://app.woffu.com/";
const POLL_INTERVAL: Duration = Duration::from_secs(1);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// A cookie as `(name, value, domain)`; `domain` may carry a leading dot.
pub type CookieView<'a> = (&'a str, &'a str, &'a str);

/// The session token among the webview cookies: a `woffu.token` cookie set for
/// `woffu.com` or one of its subdomains whose value parses as a Woffu JWT. When
/// several qualify, the one that expires last wins.
pub fn pick_session_token(cookies: &[CookieView<'_>]) -> Option<WoffuToken> {
    cookies
        .iter()
        .filter(|(name, _, domain)| *name == TOKEN_COOKIE && is_woffu_domain(domain))
        .filter_map(|(_, value, _)| WoffuToken::parse(value).ok())
        .max_by_key(WoffuToken::expires_at)
}

/// The company host (e.g. `acme.woffu.com`) of an `https` Woffu URL, lowercase.
/// `app.woffu.com`, `www.woffu.com`, other domains and non-default ports are `None`.
pub fn company_host(url: &str) -> Option<String> {
    let url = tauri::Url::parse(url).ok()?;
    if url.scheme() != "https" || url.port().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let company = host.strip_suffix(".woffu.com")?;
    let valid = !company.is_empty() && !company.contains('.') && !["app", "www"].contains(&company);
    valid.then_some(host)
}

/// The root address of a company's Woffu site, from a stored host. The host is
/// parsed as part of a URL and must come back unchanged (apart from case) as a
/// valid company host (see [`company_host`]): anything the parser would drop or
/// rewrite, such as user info, a port, a path or a trailing dot, gives `None`.
pub fn woffu_home_url(host: &str) -> Option<String> {
    company_host(&format!("https://{host}/"))
        .filter(|parsed| parsed.eq_ignore_ascii_case(host))
        .map(|parsed| format!("https://{parsed}/"))
}

/// The company Woffu address of the stored session, or why there is none.
pub fn woffu_url_from(
    loaded: Result<Option<StoredSession>, CredentialError>,
) -> Result<String, CommandError> {
    match loaded {
        Ok(Some(session)) => woffu_home_url(&session.host).ok_or(CommandError::NoSession),
        Ok(None) | Err(CredentialError::Malformed) => Err(CommandError::NoSession),
        Err(CredentialError::Unavailable(_)) => Err(CommandError::KeychainUnavailable),
    }
}

/// The session to store once the login finished: a valid, unexpired token cookie
/// and the window already on the company site.
pub fn login_completion(
    cookies: &[CookieView<'_>],
    url: &str,
    now: DateTime<Utc>,
) -> Option<StoredSession> {
    let host = company_host(url)?;
    let token = pick_session_token(cookies)?;
    if token.is_expired(now, chrono::Duration::zero()) {
        return None;
    }
    Some(StoredSession {
        host,
        token: token.secret().to_string(),
    })
}

/// Why a login did not end with a saved session. Carries no details, so the
/// event never quotes the token or a keychain message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "reason")]
pub enum LoginFailure {
    /// The window stayed open for [`LOGIN_TIMEOUT`] without a finished login.
    Timeout,
    /// The session could not be saved in the keychain.
    KeychainUnavailable,
}

impl LoginFailure {
    pub fn from_save_error(_error: &CredentialError) -> Self {
        Self::KeychainUnavailable
    }
}

/// Why the stored session could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionError {
    /// The keychain could not be reached (locked, denied or missing).
    KeychainUnavailable,
    /// The keychain holds something that is not a Puntual session.
    StoredSessionInvalid,
}

/// What the UI may know about the stored session. Never includes the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatus {
    pub logged_in: bool,
    pub host: Option<String>,
    pub user_id: Option<String>,
    /// RFC 3339.
    pub expires_at: Option<String>,
    pub expired: bool,
    /// Set when the keychain could not be read: the user may still be signed
    /// in, so the UI must not offer a fresh login as if they were not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<SessionError>,
}

impl SessionStatus {
    /// Status of `session` at `now`. A token that no longer parses counts as
    /// logged out.
    pub fn of(session: Option<&StoredSession>, now: DateTime<Utc>) -> Self {
        let parsed = session.and_then(|s| Some((s, WoffuToken::parse(&s.token).ok()?)));
        let Some((session, token)) = parsed else {
            return Self::logged_out(None);
        };
        Self {
            logged_in: true,
            host: Some(session.host.clone()),
            user_id: Some(token.user_id().to_string()),
            expires_at: token.expires_at().map(|exp| exp.to_rfc3339()),
            expired: token.is_expired(now, chrono::Duration::zero()),
            error: None,
        }
    }

    /// Status from a keychain read; a failed read is reported, not hidden.
    pub fn from_load(
        loaded: Result<Option<StoredSession>, CredentialError>,
        now: DateTime<Utc>,
    ) -> Self {
        match loaded {
            Ok(session) => Self::of(session.as_ref(), now),
            Err(CredentialError::Unavailable(_)) => {
                Self::logged_out(Some(SessionError::KeychainUnavailable))
            }
            Err(CredentialError::Malformed) => {
                Self::logged_out(Some(SessionError::StoredSessionInvalid))
            }
        }
    }

    fn logged_out(error: Option<SessionError>) -> Self {
        Self {
            logged_in: false,
            host: None,
            user_id: None,
            expires_at: None,
            expired: false,
            error,
        }
    }
}

#[tauri::command]
pub async fn open_woffu_login(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(LOGIN_WINDOW) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    let url = LOGIN_URL.parse().map_err(|_| "invalid login URL")?;
    let window = WebviewWindowBuilder::new(&app, LOGIN_WINDOW, WebviewUrl::External(url))
        .title("Iniciar sesión en Woffu")
        .inner_size(480.0, 720.0)
        .build()
        .map_err(|e| e.to_string())?;

    let closed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&closed);
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            flag.store(true, Ordering::Relaxed);
        }
    });
    tauri::async_runtime::spawn(watch_login(app, window, closed));
    Ok(())
}

/// What one look at the login window found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginPoll<T> {
    Pending,
    /// The user closed the window.
    Closed,
    Done(T),
}

/// How watching the login window ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginWatch<T> {
    Closed,
    Done(T),
    /// Nothing finished within the timeout.
    TimedOut,
}

impl<T> LoginWatch<T> {
    /// The `login-failed` payload this end calls for, if any.
    pub fn failure(&self) -> Option<LoginFailure> {
        match self {
            Self::TimedOut => Some(LoginFailure::Timeout),
            Self::Closed | Self::Done(_) => None,
        }
    }
}

/// Calls `poll` every `interval` until it reports the window closed or the
/// login done, or until `timeout` has passed.
pub async fn watch_until<T>(
    timeout: Duration,
    interval: Duration,
    mut poll: impl FnMut() -> LoginPoll<T>,
) -> LoginWatch<T> {
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(interval).await;
        match poll() {
            LoginPoll::Pending => {}
            LoginPoll::Closed => return LoginWatch::Closed,
            LoginPoll::Done(found) => return LoginWatch::Done(found),
        }
    }
    LoginWatch::TimedOut
}

/// Polls the login window until the session cookie shows up (then saves it and
/// closes the window), the user closes the window, or the timeout passes (then
/// reports it and closes the window, as nothing would pick up a later login).
/// Cookies are read only here: on Windows `cookies()` deadlocks when called
/// from a synchronous command or the main thread.
async fn watch_login(app: AppHandle, window: WebviewWindow, closed: Arc<AtomicBool>) {
    let watched = watch_until(LOGIN_TIMEOUT, POLL_INTERVAL, || {
        if closed.load(Ordering::Relaxed) {
            return LoginPoll::Closed;
        }
        let (Ok(cookies), Ok(url)) = (window.cookies(), window.url()) else {
            return LoginPoll::Pending;
        };
        let views: Vec<CookieView<'_>> = cookies
            .iter()
            .map(|c| (c.name(), c.value(), c.domain().unwrap_or_default()))
            .collect();
        login_completion(&views, url.as_str(), Utc::now())
            .map_or(LoginPoll::Pending, LoginPoll::Done)
    })
    .await;
    if let Some(failure) = watched.failure() {
        let _ = app.emit(LOGIN_FAILED_EVENT, failure);
    }
    match watched {
        LoginWatch::Closed => {}
        LoginWatch::TimedOut => {
            let _ = window.close();
        }
        LoginWatch::Done(session) => {
            let saved = tauri::async_runtime::spawn_blocking(move || {
                KeychainCredentialStore.save(&session)
            })
            .await;
            match saved {
                Ok(Ok(())) => {
                    let _ = app.emit(SESSION_CHANGED_EVENT, ());
                }
                Ok(Err(error)) => {
                    eprintln!("puntual: could not save the Woffu session: {error}");
                    let _ = app.emit(LOGIN_FAILED_EVENT, LoginFailure::from_save_error(&error));
                }
                Err(_) => {
                    eprintln!("puntual: the keychain task failed while saving the session");
                    let _ = app.emit(LOGIN_FAILED_EVENT, LoginFailure::KeychainUnavailable);
                }
            }
            let _ = window.close();
        }
    }
}

/// Async so the keychain read (which may wait on an unlock prompt) never blocks
/// the UI thread.
#[tauri::command]
pub async fn session_status() -> SessionStatus {
    let loaded = tauri::async_runtime::spawn_blocking(|| KeychainCredentialStore.load())
        .await
        .unwrap_or_else(|_| {
            Err(CredentialError::Unavailable(
                "the keychain task failed".to_string(),
            ))
        });
    SessionStatus::from_load(loaded, Utc::now())
}

/// Opens the company Woffu site of the stored session in the default browser.
/// The address is built here from the stored host, so the window itself needs
/// no permission to open URLs and cannot open any other address.
#[tauri::command]
pub async fn open_woffu(app: AppHandle) -> Result<(), CommandError> {
    let loaded = tauri::async_runtime::spawn_blocking(|| KeychainCredentialStore.load())
        .await
        .unwrap_or_else(|_| {
            Err(CredentialError::Unavailable(
                "the keychain task failed".to_string(),
            ))
        });
    let url = woffu_url_from(loaded)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|_| CommandError::Unavailable)
}

/// Clears the stored session, then deletes Woffu cookies so the next login does
/// not silently reuse the old web session. Cookie removal is best effort: it goes
/// through an open webview (the login window or `main`, which share the cookie
/// store on desktop platforms) and is skipped when none is available.
#[tauri::command]
pub async fn logout(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| KeychainCredentialStore.clear())
        .await
        .map_err(|_| "the keychain task failed".to_string())?
        .map_err(|e| e.to_string())?;

    if let Some(window) = [LOGIN_WINDOW, "main"]
        .iter()
        .find_map(|label| app.get_webview_window(label))
        && let Ok(cookies) = window.cookies()
    {
        for cookie in cookies {
            if is_woffu_domain(cookie.domain().unwrap_or_default()) {
                let _ = window.delete_cookie(cookie);
            }
        }
    }
    let _ = app.emit(SESSION_CHANGED_EVENT, ());
    Ok(())
}

/// `woffu.com` or a subdomain, with or without the leading dot of a cookie domain.
fn is_woffu_domain(domain: &str) -> bool {
    let domain = domain
        .strip_prefix('.')
        .unwrap_or(domain)
        .to_ascii_lowercase();
    domain == "woffu.com" || domain.ends_with(".woffu.com")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::woffu::token::test_jwt;
    use serde_json::json;

    fn jwt(exp: i64) -> String {
        test_jwt(&json!({"UserId": 1000001, "exp": exp}))
    }

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    const EXP: i64 = 1_900_000_000;

    #[test]
    fn picks_the_woffu_token_cookie() {
        let token = jwt(EXP);
        for domain in [
            "woffu.com",
            ".woffu.com",
            "acme.woffu.com",
            ".acme.woffu.com",
        ] {
            let cookies = [
                ("other", "x", "woffu.com"),
                (TOKEN_COOKIE, token.as_str(), domain),
            ];
            let picked = pick_session_token(&cookies).expect(domain);
            assert_eq!(picked.secret(), token);
            assert_eq!(picked.user_id(), "1000001");
        }
    }

    #[test]
    fn ignores_token_cookies_from_other_domains() {
        let token = jwt(EXP);
        for domain in [
            "evil.com",
            "woffu.com.evil.com",
            "evilwoffu.com",
            ".evilwoffu.com",
            "",
        ] {
            let cookies = [(TOKEN_COOKIE, token.as_str(), domain)];
            assert_eq!(pick_session_token(&cookies), None, "{domain}");
        }
    }

    #[test]
    fn ignores_other_names_invalid_jwts_and_missing_cookie() {
        let token = jwt(EXP);
        assert_eq!(
            pick_session_token(&[("woffu.token2", token.as_str(), "woffu.com")]),
            None
        );
        assert_eq!(
            pick_session_token(&[("Woffu.Token", token.as_str(), "woffu.com")]),
            None
        );
        assert_eq!(
            pick_session_token(&[(TOKEN_COOKIE, "not-a-jwt", "woffu.com")]),
            None
        );
        assert_eq!(pick_session_token(&[]), None);
    }

    #[test]
    fn prefers_the_token_that_expires_last() {
        let old = jwt(EXP - 1000);
        let new = jwt(EXP);
        let cookies = [
            (TOKEN_COOKIE, new.as_str(), "acme.woffu.com"),
            (TOKEN_COOKIE, "garbage", "woffu.com"),
            (TOKEN_COOKIE, old.as_str(), "woffu.com"),
        ];
        assert_eq!(pick_session_token(&cookies).unwrap().secret(), new);
    }

    #[test]
    fn company_host_accepts_company_subdomains() {
        for (url, host) in [
            ("https://acme.woffu.com/", "acme.woffu.com"),
            ("https://acme.woffu.com", "acme.woffu.com"),
            (
                "https://ACME.Woffu.COM/v2/personal/dashboard",
                "acme.woffu.com",
            ),
            ("https://acme.woffu.com:443/#/home?x=1", "acme.woffu.com"),
            ("https://my-company.woffu.com/path", "my-company.woffu.com"),
        ] {
            assert_eq!(company_host(url).as_deref(), Some(host), "{url}");
        }
    }

    #[test]
    fn company_host_rejects_everything_else() {
        for url in [
            "http://acme.woffu.com/",
            "https://app.woffu.com/",
            "https://APP.woffu.com/login",
            "https://www.woffu.com/",
            "https://woffu.com/",
            "https://acme.woffu.com:8443/",
            "https://woffu.com.evil.com/",
            "https://acme.woffu.com.evil.com/",
            "https://evilwoffu.com/",
            "https://acme.woffu.com@evil.com/",
            "https://a.b.woffu.com/",
            "https://login.microsoftonline.com/",
            "acme.woffu.com",
            "",
        ] {
            assert_eq!(company_host(url), None, "{url}");
        }
    }

    #[test]
    fn login_completes_with_token_and_company_host() {
        let token = jwt(EXP);
        let cookies = [(TOKEN_COOKIE, token.as_str(), ".woffu.com")];
        assert_eq!(
            login_completion(&cookies, "https://acme.woffu.com/v2", at(EXP - 3600)),
            Some(StoredSession {
                host: "acme.woffu.com".into(),
                token: token.clone(),
            })
        );
    }

    #[test]
    fn login_is_not_complete_without_token_host_or_with_expired_token() {
        let token = jwt(EXP);
        let cookies = [(TOKEN_COOKIE, token.as_str(), ".woffu.com")];
        let now = at(EXP - 3600);
        assert_eq!(
            login_completion(&cookies, "https://app.woffu.com/", now),
            None
        );
        assert_eq!(
            login_completion(&cookies, "https://login.microsoftonline.com/", now),
            None
        );
        assert_eq!(login_completion(&[], "https://acme.woffu.com/", now), None);
        assert_eq!(
            login_completion(&cookies, "https://acme.woffu.com/", at(EXP)),
            None
        );
    }

    #[test]
    fn session_status_never_exposes_the_token() {
        let token = jwt(EXP);
        let session = StoredSession {
            host: "acme.woffu.com".into(),
            token: token.clone(),
        };
        let status = SessionStatus::of(Some(&session), at(EXP - 60));
        assert_eq!(
            status,
            SessionStatus {
                logged_in: true,
                host: Some("acme.woffu.com".into()),
                user_id: Some("1000001".into()),
                expires_at: Some("2030-03-17T17:46:40+00:00".into()),
                expired: false,
                error: None,
            }
        );
        let serialized = serde_json::to_value(&status).unwrap();
        assert_eq!(
            serialized,
            json!({
                "loggedIn": true,
                "host": "acme.woffu.com",
                "userId": "1000001",
                "expiresAt": "2030-03-17T17:46:40+00:00",
                "expired": false,
            })
        );
        assert!(!serialized.to_string().contains(&token));
    }

    #[test]
    fn session_status_reports_keychain_errors_instead_of_signed_out() {
        let unavailable =
            SessionStatus::from_load(Err(CredentialError::Unavailable("locked".into())), at(EXP));
        assert!(!unavailable.logged_in);
        assert_eq!(unavailable.error, Some(SessionError::KeychainUnavailable));
        assert_eq!(
            serde_json::to_value(&unavailable).unwrap(),
            json!({
                "loggedIn": false,
                "host": null,
                "userId": null,
                "expiresAt": null,
                "expired": false,
                "error": "keychainUnavailable",
            })
        );

        let malformed = SessionStatus::from_load(Err(CredentialError::Malformed), at(EXP));
        assert!(!malformed.logged_in);
        assert_eq!(malformed.error, Some(SessionError::StoredSessionInvalid));
    }

    #[test]
    fn session_status_from_a_successful_load_has_no_error() {
        let session = StoredSession {
            host: "acme.woffu.com".into(),
            token: jwt(EXP),
        };
        let loaded = SessionStatus::from_load(Ok(Some(session.clone())), at(EXP - 60));
        assert_eq!(loaded, SessionStatus::of(Some(&session), at(EXP - 60)));
        assert_eq!(loaded.error, None);
        assert!(loaded.logged_in);

        let none = SessionStatus::from_load(Ok(None), at(EXP));
        assert!(!none.logged_in);
        assert_eq!(none.error, None);
        let serialized = serde_json::to_value(&none).unwrap();
        assert!(serialized.get("error").is_none(), "{serialized}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_login_not_finished_in_time_times_out_and_reports_it() {
        let start = tokio::time::Instant::now();
        let mut polls = 0;
        let watched = watch_until(LOGIN_TIMEOUT, POLL_INTERVAL, || {
            polls += 1;
            LoginPoll::<()>::Pending
        })
        .await;
        assert_eq!(watched, LoginWatch::TimedOut);
        assert_eq!(watched.failure(), Some(LoginFailure::Timeout));
        assert_eq!(start.elapsed(), LOGIN_TIMEOUT);
        assert_eq!(polls, 15 * 60);
    }

    #[tokio::test(start_paused = true)]
    async fn a_finished_or_closed_login_stops_watching_without_a_failure() {
        let mut polls = 0;
        let watched = watch_until(LOGIN_TIMEOUT, POLL_INTERVAL, || {
            polls += 1;
            if polls < 3 {
                LoginPoll::Pending
            } else {
                LoginPoll::Done("session")
            }
        })
        .await;
        assert_eq!(watched, LoginWatch::Done("session"));
        assert_eq!(watched.failure(), None);

        let closed = watch_until(LOGIN_TIMEOUT, POLL_INTERVAL, || LoginPoll::<()>::Closed).await;
        assert_eq!(closed, LoginWatch::Closed);
        assert_eq!(closed.failure(), None);
    }

    #[test]
    fn login_failures_carry_a_reason_and_never_details() {
        assert_eq!(
            serde_json::to_value(LoginFailure::Timeout).unwrap(),
            json!({"reason": "timeout"})
        );
        let secret = jwt(EXP);
        let failure = LoginFailure::from_save_error(&CredentialError::Unavailable(secret.clone()));
        assert_eq!(failure, LoginFailure::KeychainUnavailable);
        let serialized = serde_json::to_value(failure).unwrap();
        assert_eq!(serialized, json!({"reason": "keychainUnavailable"}));
        assert!(!serialized.to_string().contains(&secret));
        assert_eq!(
            LoginFailure::from_save_error(&CredentialError::Malformed),
            LoginFailure::KeychainUnavailable
        );
    }

    #[test]
    fn session_status_reports_expired_and_logged_out() {
        let session = StoredSession {
            host: "acme.woffu.com".into(),
            token: jwt(EXP),
        };
        let expired = SessionStatus::of(Some(&session), at(EXP));
        assert!(expired.logged_in);
        assert!(expired.expired);

        let logged_out = SessionStatus {
            logged_in: false,
            host: None,
            user_id: None,
            expires_at: None,
            expired: false,
            error: None,
        };
        assert_eq!(SessionStatus::of(None, at(EXP)), logged_out);
        let broken = StoredSession {
            host: "acme.woffu.com".into(),
            token: "garbage".into(),
        };
        assert_eq!(SessionStatus::of(Some(&broken), at(EXP)), logged_out);
    }

    #[test]
    fn woffu_home_url_is_the_root_of_a_company_host() {
        assert_eq!(
            woffu_home_url("acme.woffu.com").as_deref(),
            Some("https://acme.woffu.com/")
        );
        assert_eq!(
            woffu_home_url("ACME-es.Woffu.com").as_deref(),
            Some("https://acme-es.woffu.com/")
        );
    }

    #[test]
    fn woffu_home_url_refuses_anything_else() {
        for host in [
            "",
            "woffu.com",
            "app.woffu.com",
            "www.woffu.com",
            "a.b.woffu.com",
            "evil.com",
            "acme.woffu.com.evil.com",
            "evil.com/x.woffu.com",
            "evil.com?a.woffu.com",
            "evil.com#a.woffu.com",
            "evil.com\\x.woffu.com",
            "acme.woffu.com@evil.com",
            "acme.woffu.com:8443",
        ] {
            assert_eq!(woffu_home_url(host), None, "{host}");
        }
    }

    #[test]
    fn woffu_home_url_refuses_hosts_the_url_parser_would_rewrite() {
        for host in [
            "user@acme.woffu.com",
            "u:p@acme.woffu.com",
            "acme.woffu.com:443",
            "acme.woffu.com/../x",
            "acme.woffu.com.",
            " acme.woffu.com",
            "acme%2Ewoffu.com",
        ] {
            assert_eq!(woffu_home_url(host), None, "{host}");
        }
    }

    #[test]
    fn the_woffu_url_comes_only_from_a_stored_session() {
        let stored = |host: &str| StoredSession {
            host: host.into(),
            token: "not-read".into(),
        };
        assert_eq!(
            woffu_url_from(Ok(Some(stored("acme.woffu.com")))),
            Ok("https://acme.woffu.com/".to_string())
        );
        assert_eq!(
            woffu_url_from(Ok(Some(stored("evil.com/x.woffu.com")))),
            Err(CommandError::NoSession)
        );
        assert_eq!(woffu_url_from(Ok(None)), Err(CommandError::NoSession));
        assert_eq!(
            woffu_url_from(Err(CredentialError::Malformed)),
            Err(CommandError::NoSession)
        );
        assert_eq!(
            woffu_url_from(Err(CredentialError::Unavailable("locked".into()))),
            Err(CommandError::KeychainUnavailable)
        );
    }
}
