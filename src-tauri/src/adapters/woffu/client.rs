//! Woffu HTTP client implementing `TimeTrackingProvider` against Woffu's private API.
//!
//! The session token only ever travels in the `Authorization` header: it never
//! appears in errors, and redirects are not followed so it cannot leak to another host.

use std::time::Duration;

use chrono::{FixedOffset, Local, NaiveDate};
use reqwest::header::ACCEPT;
use reqwest::{RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;

use super::dto::{CalendarEventDto, SignRequestDto, WorkdaySlotsDto};
use super::token::WoffuToken;
use crate::domain::day_status::CalendarDay;
use crate::domain::schedule::DaySchedule;
use crate::ports::{ProviderError, RegisteredSign, TimeTrackingProvider};

const TIMEOUT: Duration = Duration::from_secs(20);
const WOFFU_DOMAIN: &str = ".woffu.com";
/// Longest response excerpt kept in an error message.
const MAX_EXCERPT_CHARS: usize = 200;

// Endpoint paths, also used as error labels. The slots label is a template so
// errors do not carry the user id.
const CALENDAR_PATH: &str = "/api/users/calendar-events";
const SLOTS_PATH: &str = "/api/svc/core/users/{userId}/diarysummaries/workday/slots";
const SIGN_PATH: &str = "/api/svc/signs/signs";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    #[error("the Woffu host must be an https address ending in .woffu.com")]
    InvalidHost,
    #[error("could not initialise the HTTP client")]
    Http,
}

#[derive(Debug)]
pub struct WoffuClient {
    http: reqwest::Client,
    base_url: String,
    token: WoffuToken,
    /// Fixed UTC offset for tests; `None` uses the local offset when signing.
    utc_offset: Option<FixedOffset>,
}

impl WoffuClient {
    /// `host` is the company subdomain, e.g. `acme.woffu.com`, optionally
    /// prefixed with `https://`. Anything else is rejected so the token is only
    /// ever sent to Woffu.
    pub fn new(host: &str, token: WoffuToken) -> Result<Self, ClientError> {
        let host = validate_host(host)?;
        Ok(Self {
            http: http_client(true)?,
            base_url: format!("https://{host}"),
            token,
            utc_offset: None,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Talks to any base URL, plain http included. Tests only.
    #[cfg(test)]
    pub(crate) fn with_base_url(base_url: &str, token: WoffuToken) -> Self {
        Self {
            http: http_client(false).expect("test HTTP client"),
            base_url: base_url.trim_end_matches('/').to_string(),
            token,
            utc_offset: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_utc_offset(mut self, offset: FixedOffset) -> Self {
        self.utc_offset = Some(offset);
        self
    }

    async fn workday_slots(&self, date: NaiveDate) -> Result<WorkdaySlotsDto, ProviderError> {
        let url = format!(
            "{}/api/svc/core/users/{}/diarysummaries/workday/slots?date={}",
            self.base_url,
            self.token.user_id(),
            date.format("%Y-%m-%d")
        );
        self.fetch(self.http.get(url), SLOTS_PATH).await
    }

    async fn fetch<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        endpoint: &str,
    ) -> Result<T, ProviderError> {
        let body = self.send(request, endpoint).await?;
        serde_json::from_slice(&body).map_err(|e| {
            ProviderError::Unexpected(format!(
                "{endpoint} returned an invalid body: {}",
                self.excerpt(&e.to_string())
            ))
        })
    }

    /// Sends once (never retried) and returns the body of a 2xx response.
    async fn send(
        &self,
        request: RequestBuilder,
        endpoint: &str,
    ) -> Result<Vec<u8>, ProviderError> {
        let response = request
            .bearer_auth(self.token.secret())
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| network_error(endpoint, e))?;
        let status = response.status();
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(ProviderError::Unauthorized);
        }
        let body = response
            .bytes()
            .await
            .map_err(|e| network_error(endpoint, e))?;
        if !status.is_success() {
            return Err(ProviderError::Unexpected(format!(
                "{endpoint} returned HTTP {status}: {}",
                self.excerpt(&String::from_utf8_lossy(&body))
            )));
        }
        Ok(body.to_vec())
    }

    /// Redacts the token and truncates, for text that comes from the server.
    fn excerpt(&self, text: &str) -> String {
        text.replace(self.token.secret(), "[redacted]")
            .chars()
            .take(MAX_EXCERPT_CHARS)
            .collect()
    }
}

/// Woffu's `timezoneOffset`: minutes to add to local time to get UTC, as in
/// JavaScript's `Date.getTimezoneOffset()` (CET → -60, CEST → -120).
pub fn timezone_offset(offset: FixedOffset) -> i32 {
    -(offset.local_minus_utc() / 60)
}

fn validate_host(host: &str) -> Result<String, ClientError> {
    let host = host.trim().to_ascii_lowercase();
    let host = host.strip_prefix("https://").unwrap_or(&host);
    let host = host.strip_suffix('/').unwrap_or(host);
    let subdomain = host
        .strip_suffix(WOFFU_DOMAIN)
        .ok_or(ClientError::InvalidHost)?;
    let valid = !subdomain.is_empty()
        && subdomain.split('.').all(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    valid
        .then(|| host.to_string())
        .ok_or(ClientError::InvalidHost)
}

fn http_client(https_only: bool) -> Result<reqwest::Client, ClientError> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .https_only(https_only)
        // A redirect could carry the bearer token somewhere else.
        .redirect(reqwest::redirect::Policy::none())
        // Signs toggle IN/OUT server-side: a retried POST could sign twice.
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| ClientError::Http)
}

/// Describes a transport failure without the request URL.
fn network_error(endpoint: &str, error: reqwest::Error) -> ProviderError {
    let kind = if error.is_timeout() {
        "request timed out"
    } else if error.is_connect() {
        "could not connect"
    } else {
        "transport failure"
    };
    ProviderError::Network(format!("{endpoint}: {kind}: {}", error.without_url()))
}

impl TimeTrackingProvider for WoffuClient {
    async fn calendar(
        &self,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<CalendarDay>, ProviderError> {
        // The web app asks from the UTC instant of local midnight (CET), i.e. the
        // previous day at 23:00Z; days outside the range are dropped below.
        let start = from.pred_opt().unwrap_or(from);
        let request = self.http.get(format!(
            "{}{CALENDAR_PATH}?fromDate={}T23:00:00.000Z",
            self.base_url,
            start.format("%Y-%m-%d")
        ));
        let events: Vec<CalendarEventDto> = self.fetch(request, CALENDAR_PATH).await?;
        let mut days: Vec<CalendarDay> = events
            .into_iter()
            .map(CalendarDay::from)
            .filter(|day| (from..=to).contains(&day.date))
            .collect();
        days.sort_by_key(|day| day.date);
        Ok(days)
    }

    async fn schedule(&self, date: NaiveDate) -> Result<DaySchedule, ProviderError> {
        let workday = self
            .workday_slots(date)
            .await?
            .diary_summary_workday
            .ok_or_else(|| {
                ProviderError::Unexpected(format!("{SLOTS_PATH} returned no diarySummaryWorkday"))
            })?;
        workday.schedule().map_err(|e| {
            ProviderError::Unexpected(format!("{SLOTS_PATH} returned an invalid schedule: {e}"))
        })
    }

    async fn signs(&self, date: NaiveDate) -> Result<Vec<RegisteredSign>, ProviderError> {
        Ok(self.workday_slots(date).await?.real_signs())
    }

    async fn sign(&self) -> Result<(), ProviderError> {
        let offset = self.utc_offset.unwrap_or_else(|| *Local::now().offset());
        let request = self
            .http
            .post(format!("{}{SIGN_PATH}", self.base_url))
            .json(&SignRequestDto::web_app(timezone_offset(offset)));
        self.send(request, SIGN_PATH).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::woffu::token::test_jwt;
    use crate::domain::day_status::DayStatus;
    use crate::domain::planner::SignKind;
    use serde_json::json;
    use wiremock::matchers::{any, body_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const USER_ID: &str = "1000001";
    const SLOTS_PATH: &str = "/api/svc/core/users/1000001/diarysummaries/workday/slots";

    fn fixture(name: &str) -> String {
        let path = format!("{}/tests/fixtures/woffu/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn token() -> WoffuToken {
        WoffuToken::parse(&test_jwt(&json!({"UserId": 1_000_001}))).unwrap()
    }

    fn bearer() -> String {
        format!("Bearer {}", token().secret())
    }

    async fn server() -> (MockServer, WoffuClient) {
        let server = MockServer::start().await;
        let client = WoffuClient::with_base_url(&server.uri(), token());
        (server, client)
    }

    fn d(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn at(text: &str) -> chrono::NaiveDateTime {
        text.parse().unwrap()
    }

    fn ok_json(body: String) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_raw(body, "application/json")
    }

    async fn mount_calendar(server: &MockServer, from_date: &str, body: String) {
        Mock::given(method("GET"))
            .and(path("/api/users/calendar-events"))
            .and(query_param("fromDate", from_date))
            .and(header("authorization", bearer().as_str()))
            .and(header("accept", "application/json"))
            .respond_with(ok_json(body))
            .expect(1)
            .mount(server)
            .await;
    }

    async fn mount_slots(server: &MockServer, date: &str, body: String) {
        Mock::given(method("GET"))
            .and(path(SLOTS_PATH))
            .and(query_param("date", date))
            .and(header("authorization", bearer().as_str()))
            .and(header("accept", "application/json"))
            .respond_with(ok_json(body))
            .expect(1)
            .mount(server)
            .await;
    }

    fn day(month: u32, n: u32) -> CalendarDay {
        CalendarDay {
            date: d(month, n),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn calendar_maps_working_weekend_holiday_and_vacation_days() {
        let (server, client) = server().await;
        mount_calendar(
            &server,
            "2026-11-29T23:00:00.000Z",
            fixture("calendar_events_2026-12.json"),
        )
        .await;

        let days = client.calendar(d(11, 30), d(12, 31)).await.unwrap();

        assert_eq!(days.len(), 32);
        let get = |m, n| days.iter().find(|x| x.date == d(m, n)).unwrap();
        assert_eq!(get(12, 2), &day(12, 2));
        assert_eq!(
            get(12, 5),
            &CalendarDay {
                is_weekend: true,
                ..day(12, 5)
            }
        );
        assert_eq!(
            get(12, 7),
            &CalendarDay {
                has_holiday: true,
                holiday_names: vec!["Lunes siguiente al Día de la Constitución Española".into()],
                ..day(12, 7)
            }
        );
        assert_eq!(
            get(12, 8).holiday_names,
            vec!["Inmaculada Concepción".to_string()]
        );
        assert_eq!(
            get(12, 25).holiday_names,
            vec!["Natividad del Señor".to_string()]
        );
        assert_eq!(
            get(12, 21),
            &CalendarDay {
                absence_names: vec!["_VacationTypeVacation".into()],
                ..day(12, 21)
            }
        );
        assert_eq!(
            DayStatus::classify(Some(get(12, 21))),
            DayStatus::Vacation(vec!["_VacationTypeVacation".into()])
        );
        let working = days
            .iter()
            .filter(|x| DayStatus::classify(Some(x)).is_working())
            .count();
        // 24 weekdays from Nov 30 to Dec 31, minus 3 holidays and 8 vacation days.
        assert_eq!(working, 13);
    }

    #[tokio::test]
    async fn calendar_keeps_only_the_requested_range_in_date_order() {
        let (server, client) = server().await;
        mount_calendar(
            &server,
            "2026-12-06T23:00:00.000Z",
            fixture("calendar_events_2026-12.json"),
        )
        .await;

        let days = client.calendar(d(12, 7), d(12, 9)).await.unwrap();

        let dates: Vec<_> = days.iter().map(|x| x.date).collect();
        assert_eq!(dates, vec![d(12, 7), d(12, 8), d(12, 9)]);
    }

    #[tokio::test]
    async fn calendar_never_returns_days_outside_the_requested_range() {
        // Woffu has no upper bound: it answers from `fromDate` onwards, so the
        // response holds the day before `from` (the 23:00Z start) and days after `to`.
        let (server, client) = server().await;
        let body = json!([
            {"Date": "2026-12-01T00:00:00.000", "IsWeekend": false},
            {"Date": "2026-12-04T00:00:00.000", "IsWeekend": false},
            {"Date": "2026-12-02T00:00:00.000", "IsWeekend": false},
            {"Date": "2026-12-03T00:00:00.000", "IsWeekend": false},
            {"Date": "2027-01-15T00:00:00.000", "IsWeekend": false}
        ]);
        mount_calendar(&server, "2026-12-01T23:00:00.000Z", body.to_string()).await;

        let days = client.calendar(d(12, 2), d(12, 2)).await.unwrap();

        let dates: Vec<_> = days.iter().map(|x| x.date).collect();
        assert_eq!(dates, vec![d(12, 2)]);
    }

    #[tokio::test]
    async fn calendar_treats_pending_absences_as_absences_and_ignores_telework() {
        let (server, client) = server().await;
        mount_calendar(
            &server,
            "2026-12-08T23:00:00.000Z",
            fixture("synthetic/calendar_events_pending_and_telework.json"),
        )
        .await;

        let days = client.calendar(d(12, 9), d(12, 11)).await.unwrap();

        assert_eq!(
            days,
            vec![
                day(12, 9),
                CalendarDay {
                    has_event: true,
                    event_names: vec!["Company offsite".into()],
                    ..day(12, 10)
                },
                CalendarDay {
                    absence_names: vec!["_VacationTypeOthers".into()],
                    ..day(12, 11)
                },
            ]
        );
    }

    #[tokio::test]
    async fn schedule_reads_the_split_shift_of_the_day() {
        let (server, client) = server().await;
        mount_slots(
            &server,
            "2026-12-01",
            fixture("workday_slots_2026-12-01.json"),
        )
        .await;

        let schedule = client.schedule(d(12, 1)).await.unwrap();

        assert_eq!(
            schedule,
            DaySchedule::parse("08:00-14:00 15:00-17:00").unwrap()
        );
    }

    #[tokio::test]
    async fn schedule_skips_incomplete_pairs_and_accepts_pascal_case() {
        let (server, client) = server().await;
        mount_slots(
            &server,
            "2026-12-03",
            fixture("synthetic/workday_slots_legacy_pascal_case.json"),
        )
        .await;

        let schedule = client.schedule(d(12, 3)).await.unwrap();

        assert_eq!(schedule, DaySchedule::parse("09:00-13:00").unwrap());
    }

    #[tokio::test]
    async fn signs_of_a_completed_day_exclude_auto_filled_breaks() {
        let (server, client) = server().await;
        mount_slots(
            &server,
            "2026-12-01",
            fixture("workday_slots_2026-12-01.json"),
        )
        .await;

        let signs = client.signs(d(12, 1)).await.unwrap();

        assert_eq!(
            signs,
            vec![
                RegisteredSign {
                    at: at("2026-12-01T08:05:14.117"),
                    kind: SignKind::In
                },
                RegisteredSign {
                    at: at("2026-12-01T17:05:32.320"),
                    kind: SignKind::Out
                },
            ]
        );
    }

    #[tokio::test]
    async fn signs_of_today_exclude_schedule_placeholders() {
        let (server, client) = server().await;
        mount_slots(
            &server,
            "2026-12-02",
            fixture("workday_slots_2026-12-02.json"),
        )
        .await;

        let signs = client.signs(d(12, 2)).await.unwrap();

        assert_eq!(
            signs,
            vec![RegisteredSign {
                at: at("2026-12-02T08:05:20.957"),
                kind: SignKind::In
            }]
        );
    }

    #[tokio::test]
    async fn signs_accept_pascal_case_and_come_back_sorted() {
        let (server, client) = server().await;
        mount_slots(
            &server,
            "2026-12-03",
            fixture("synthetic/workday_slots_legacy_pascal_case.json"),
        )
        .await;

        let signs = client.signs(d(12, 3)).await.unwrap();

        assert_eq!(
            signs,
            vec![
                RegisteredSign {
                    at: at("2026-12-03T08:30:00"),
                    kind: SignKind::Out
                },
                RegisteredSign {
                    at: at("2026-12-03T09:01:02.500"),
                    kind: SignKind::In
                },
            ]
        );
    }

    #[tokio::test]
    async fn sign_posts_the_exact_body_with_the_bearer_token() {
        let (server, client) = server().await;
        let cest = FixedOffset::east_opt(2 * 3600).unwrap();
        Mock::given(method("POST"))
            .and(path("/api/svc/signs/signs"))
            .and(header("authorization", bearer().as_str()))
            .and(header("accept", "application/json"))
            .and(body_json(json!({
                "agreementEventId": null,
                "requestId": null,
                "deviceId": "WebApp",
                "latitude": null,
                "longitude": null,
                "timezoneOffset": -120
            })))
            .respond_with(ResponseTemplate::new(201))
            .expect(1)
            .mount(&server)
            .await;

        let result = client.with_utc_offset(cest).sign().await;

        assert_eq!(result, Ok(()));
    }

    #[tokio::test]
    async fn sign_is_never_retried_on_server_error() {
        let (server, client) = server().await;
        Mock::given(method("POST"))
            .and(path("/api/svc/signs/signs"))
            .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
            .expect(1)
            .mount(&server)
            .await;

        let err = client.sign().await.unwrap_err();

        let ProviderError::Unexpected(message) = err else {
            panic!("expected Unexpected, got {err:?}");
        };
        assert!(message.contains("/api/svc/signs/signs"), "{message}");
        assert!(message.contains("500"), "{message}");
        assert!(message.contains("boom"), "{message}");
    }

    #[tokio::test]
    async fn rejected_credentials_are_unauthorized_on_every_call() {
        for status in [401, 403] {
            let (server, client) = server().await;
            Mock::given(any())
                .respond_with(ResponseTemplate::new(status))
                .expect(4)
                .mount(&server)
                .await;

            assert_eq!(
                client.calendar(d(12, 1), d(12, 2)).await,
                Err(ProviderError::Unauthorized)
            );
            assert_eq!(
                client.schedule(d(12, 1)).await,
                Err(ProviderError::Unauthorized)
            );
            assert_eq!(
                client.signs(d(12, 1)).await,
                Err(ProviderError::Unauthorized)
            );
            assert_eq!(client.sign().await, Err(ProviderError::Unauthorized));
        }
    }

    /// A client pointed at a local port nobody listens on (wiremock pools its
    /// servers, so dropping a `MockServer` does not close its port).
    fn unreachable_client() -> WoffuClient {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        WoffuClient::with_base_url(&format!("http://127.0.0.1:{port}"), token())
    }

    #[tokio::test]
    async fn unreachable_server_is_a_network_error() {
        let client = unreachable_client();

        let err = client.schedule(d(12, 1)).await.unwrap_err();

        assert!(matches!(err, ProviderError::Network(_)), "{err:?}");
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let (server, client) = server().await;
        let elsewhere = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&elsewhere)
            .await;
        Mock::given(any())
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", elsewhere.uri().as_str()),
            )
            .mount(&server)
            .await;

        let err = client.schedule(d(12, 1)).await.unwrap_err();

        assert!(matches!(err, ProviderError::Unexpected(_)), "{err:?}");
    }

    #[tokio::test]
    async fn unparsable_body_is_unexpected() {
        let (server, client) = server().await;
        mount_slots(&server, "2026-12-01", "<html>maintenance</html>".into()).await;

        let err = client.signs(d(12, 1)).await.unwrap_err();

        let ProviderError::Unexpected(message) = err else {
            panic!("expected Unexpected, got {err:?}");
        };
        assert!(
            message.contains("diarysummaries/workday/slots"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn errors_never_contain_the_token() {
        let secret = token().secret().to_string();
        let (server, client) = server().await;
        // A misbehaving server echoing the token in a long body.
        Mock::given(path("/api/svc/signs/signs"))
            .respond_with(ResponseTemplate::new(500).set_body_string(format!(
                "{}{secret}{}",
                "x".repeat(10),
                "y".repeat(500)
            )))
            .mount(&server)
            .await;
        Mock::given(path(SLOTS_PATH))
            .respond_with(ok_json(format!("{{\"signSlots\": \"{secret}\"}}")))
            .mount(&server)
            .await;
        Mock::given(path("/api/users/calendar-events"))
            .respond_with(ResponseTemplate::new(418).set_body_string(secret.clone()))
            .mount(&server)
            .await;

        let mut errors = vec![
            client.sign().await.unwrap_err(),
            client.signs(d(12, 1)).await.unwrap_err(),
            client.calendar(d(12, 1), d(12, 2)).await.unwrap_err(),
        ];
        let network = unreachable_client().schedule(d(12, 1)).await.unwrap_err();
        assert!(matches!(network, ProviderError::Network(_)), "{network:?}");
        errors.push(network);

        for err in &errors {
            assert!(!err.to_string().contains(&secret), "{err}");
            assert!(!format!("{err:?}").contains(&secret), "{err:?}");
            assert!(!err.to_string().contains(USER_ID), "{err}");
            if let ProviderError::Unexpected(message) = err {
                assert!(message.chars().count() <= 400, "{message}");
            }
        }
        let ProviderError::Unexpected(message) = &errors[0] else {
            panic!("expected Unexpected, got {:?}", errors[0]);
        };
        assert!(message.contains("xxxxxxxxxx"), "{message}");
    }

    #[test]
    fn constructor_only_accepts_https_woffu_hosts() {
        for host in [
            "evil.com",
            "woffu.com.evil.com",
            "http://acme.woffu.com",
            "woffu.com",
            "evilwoffu.com",
            "acme.woffu.com:8443",
            "user@acme.woffu.com",
            "acme.woffu.com/path",
            "",
        ] {
            assert_eq!(
                WoffuClient::new(host, token()).map(|c| c.base_url().to_string()),
                Err(ClientError::InvalidHost),
                "{host}"
            );
        }
        for host in [
            "acme.woffu.com",
            "https://acme.woffu.com",
            "ACME.woffu.com/",
        ] {
            let client = WoffuClient::new(host, token()).unwrap();
            assert_eq!(client.base_url(), "https://acme.woffu.com", "{host}");
        }
    }

    #[test]
    fn timezone_offset_is_the_negated_utc_offset_in_minutes() {
        let offset = |hours| FixedOffset::east_opt(hours * 3600).unwrap();
        assert_eq!(timezone_offset(offset(1)), -60);
        assert_eq!(timezone_offset(offset(2)), -120);
        assert_eq!(timezone_offset(offset(0)), 0);
        assert_eq!(timezone_offset(offset(-5)), 300);
    }
}
