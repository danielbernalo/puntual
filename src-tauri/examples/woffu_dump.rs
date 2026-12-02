//! Read-only Woffu spike: dumps the API responses Puntual needs, with personal data redacted.
//!
//! It only sends GET requests. It never signs.
//!
//! Usage (run it in your own terminal so the token never lands in a chat or shell log):
//!
//! ```sh
//! read -rs WOFFU_TOKEN && export WOFFU_TOKEN    # paste the `woffu.token` cookie value
//! WOFFU_HOST=yourcompany.woffu.com cargo run --example woffu_dump
//! ```
//!
//! Output goes to `./woffu-dump/` (git-ignored). Review it before sharing.

use std::fs;
use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Datelike, Duration, Local};
use serde_json::Value;

const REDACTED_KEYS: &[&str] = &[
    "email",
    "firstname",
    "lastname",
    "fullname",
    "username",
    "phone",
    "mobile",
    "dni",
    "nif",
    "nie",
    "ssn",
    "iban",
    "address",
    "ip",
    "latitude",
    "longitude",
    "token",
    "photo",
    "avatar",
    "birth",
    "imageurl",
    "nin",
    "secret",
    "password",
    "apikey",
    "acronym",
    "usernumber",
    "externalloginid",
    "signature",
];

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token =
        std::env::var("WOFFU_TOKEN").map_err(|_| "set WOFFU_TOKEN (the woffu.token cookie)")?;
    let host =
        std::env::var("WOFFU_HOST").map_err(|_| "set WOFFU_HOST, e.g. yourcompany.woffu.com")?;
    let host = host
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .to_string();
    if !host.ends_with(".woffu.com") {
        return Err("WOFFU_HOST must end with .woffu.com".into());
    }

    let claims = jwt_claims(&token)?;
    println!(
        "JWT claim names: {:?}",
        claims.as_object().map(|o| o.keys().collect::<Vec<_>>())
    );
    let user_id = ["UserId", "userId", "user_id", "sub"]
        .iter()
        .find_map(|k| claims.get(*k))
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string())
        })
        .ok_or("no UserId claim in the token")?;
    if let Some(exp) = claims.get("exp").and_then(Value::as_i64) {
        println!("token expires at (unix): {exp}");
    }

    let today = Local::now().date_naive();
    let yesterday = today - Duration::days(1);
    let from_year = format!("{}-12-31T23:00:00.000Z", today.year() - 1);
    let base = format!("https://{host}");
    let endpoints: Vec<(&str, String)> = vec![
        ("users", "/api/users".into()),
        (
            "workday",
            format!("/api/svc/core/users/{user_id}/diarysummaries/workday"),
        ),
        (
            "schedules",
            format!("/api/svc/core/users/{user_id}/schedules"),
        ),
        (
            "workday_slots_today",
            format!("/api/svc/core/users/{user_id}/diarysummaries/workday/slots?date={today}"),
        ),
        (
            "workday_slots_yesterday",
            format!("/api/svc/core/users/{user_id}/diarysummaries/workday/slots?date={yesterday}"),
        ),
        ("workdaylite", format!("/api/users/{user_id}/workdaylite")),
        (
            "calendar_events",
            format!("/api/users/calendar-events?fromDate={from_year}"),
        ),
        ("signs_today", "/api/signs".into()),
        ("signs_slots", "/api/signs/slots".into()),
        (
            "diaries_presence",
            format!(
                "/api/users/{user_id}/diaries/presence?fromDate={}&toDate={today}&pageIndex=0&pageSize=10",
                today - Duration::days(9)
            ),
        ),
    ];

    let out = PathBuf::from("woffu-dump");
    fs::create_dir_all(&out)?;
    let client = reqwest::Client::builder()
        .user_agent("puntual-spike")
        .build()?;

    for (name, path) in endpoints {
        let response = client
            .get(format!("{base}{path}"))
            .bearer_auth(&token)
            .send()
            .await;
        let (status, body) = match response {
            Ok(r) => {
                let status = r.status().as_u16();
                (status, r.text().await.unwrap_or_default())
            }
            Err(e) => (0, format!("{{\"transport_error\": {:?}}}", e.to_string())),
        };
        let mut json: Value = serde_json::from_str(&body).unwrap_or(Value::String(truncate(&body)));
        redact(&mut json);
        let record = serde_json::json!({ "endpoint": path.replace(&user_id, "{userId}"), "status": status, "body": json });
        fs::write(
            out.join(format!("{name}.json")),
            serde_json::to_string_pretty(&record)?,
        )?;
        println!("{status:>3}  {name}");
    }
    println!("Saved to {}", out.canonicalize()?.display());
    Ok(())
}

fn jwt_claims(token: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let payload = token.split('.').nth(1).ok_or("token is not a JWT")?;
    Ok(serde_json::from_slice(
        &URL_SAFE_NO_PAD.decode(payload.trim_end_matches('='))?,
    )?)
}

fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                let k = key.to_lowercase();
                if REDACTED_KEYS
                    .iter()
                    .any(|r| k == *r || (r.len() > 3 && (k.ends_with(r) || k.starts_with(r))))
                    && !v.is_null()
                {
                    *v = Value::String("<redacted>".into());
                } else {
                    redact(v);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}

fn truncate(text: &str) -> String {
    text.chars().take(500).collect()
}
