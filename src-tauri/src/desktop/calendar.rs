//! Read-only calendar commands for the Calendario screen (spec S14). They
//! only read from Woffu (calendar, schedule, signs): nothing here ever signs,
//! and neither the token nor the user id leaves the backend.

use std::sync::Arc;

use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use tauri::State;

use super::Desktop;
use super::commands::{CommandError, load_provider};
use crate::application::engine::DayKind;
use crate::domain::day_status::{CalendarDay, DayStatus};
use crate::domain::planner::SignKind;
use crate::ports::{ProviderError, TimeTrackingProvider};

/// One day of the month grid. `date` is `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarDayView {
    pub date: String,
    pub kind: DayKind,
    /// Holiday, absence or event names; empty for plain days.
    pub names: Vec<String>,
}

/// A planned work period, as `HH:MM`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotView {
    pub start: String,
    pub end: String,
}

/// A sign already registered in Woffu, `time` as `HH:MM`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignView {
    pub time: String,
    pub kind: SignKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayDetailView {
    pub date: String,
    pub kind: DayKind,
    pub names: Vec<String>,
    /// Theoretical schedule; empty when the day is not a working day.
    pub slots: Vec<SlotView>,
    pub signs: Vec<SignView>,
}

impl From<ProviderError> for CommandError {
    fn from(error: ProviderError) -> Self {
        match error {
            ProviderError::Unauthorized => Self::NoSession,
            ProviderError::Network(_) | ProviderError::Unexpected(_) => Self::Unavailable,
        }
    }
}

fn iso(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

fn view_of(day: Option<&CalendarDay>) -> (DayKind, Vec<String>) {
    match DayStatus::classify(day) {
        DayStatus::Working => (DayKind::Working, Vec::new()),
        DayStatus::Weekend => (DayKind::Weekend, Vec::new()),
        DayStatus::Holiday(names) => (DayKind::Holiday, names),
        DayStatus::Vacation(names) => (DayKind::Vacation, names),
        DayStatus::Absence(names) => (DayKind::Absence, names),
        DayStatus::CompanyEvent(names) => (DayKind::CompanyEvent, names),
        DayStatus::Unknown => (DayKind::Unknown, Vec::new()),
    }
}

/// First and last day of `year`-`month`.
fn month_bounds(year: i32, month: u32) -> Option<(NaiveDate, NaiveDate)> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)?
    };
    Some((first, next.pred_opt()?))
}

/// Every day of the month with its kind. Days Woffu sent nothing for are
/// `unknown`.
pub async fn calendar_month_with<P: TimeTrackingProvider>(
    provider: &P,
    year: i32,
    month: u32,
) -> Result<Vec<CalendarDayView>, CommandError> {
    let (first, last) = month_bounds(year, month).ok_or(CommandError::Unavailable)?;
    let days = provider.calendar(first, last).await?;
    Ok((1..=last.day())
        .filter_map(|n| NaiveDate::from_ymd_opt(year, month, n))
        .map(|date| {
            let (kind, names) = view_of(days.iter().find(|d| d.date == date));
            CalendarDayView {
                date: iso(date),
                kind,
                names,
            }
        })
        .collect())
}

/// The kind, the theoretical schedule and the registered signs of one day.
pub async fn day_detail_with<P: TimeTrackingProvider>(
    provider: &P,
    date: NaiveDate,
) -> Result<DayDetailView, CommandError> {
    let days = provider.calendar(date, date).await?;
    let (kind, names) = view_of(days.iter().find(|d| d.date == date));
    let slots = if kind == DayKind::Working {
        provider
            .schedule(date)
            .await?
            .slots()
            .iter()
            .map(|slot| SlotView {
                start: slot.start.format("%H:%M").to_string(),
                end: slot.end.format("%H:%M").to_string(),
            })
            .collect()
    } else {
        Vec::new()
    };
    let signs = provider
        .signs(date)
        .await?
        .into_iter()
        .map(|sign| SignView {
            time: sign.at.format("%H:%M").to_string(),
            kind: sign.kind,
        })
        .collect();
    Ok(DayDetailView {
        date: iso(date),
        kind,
        names,
        slots,
        signs,
    })
}

#[tauri::command]
pub async fn calendar_month(
    desktop: State<'_, Arc<Desktop>>,
    year: i32,
    month: u32,
) -> Result<Vec<CalendarDayView>, CommandError> {
    let provider = load_provider(&desktop).await?;
    calendar_month_with(&provider, year, month).await
}

/// `date` is `YYYY-MM-DD`.
#[tauri::command]
pub async fn day_detail(
    desktop: State<'_, Arc<Desktop>>,
    date: NaiveDate,
) -> Result<DayDetailView, CommandError> {
    let provider = load_provider(&desktop).await?;
    day_detail_with(&provider, date).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::fake::FakeProvider;
    use serde_json::json;

    fn d(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn day(month: u32, n: u32) -> CalendarDay {
        CalendarDay {
            date: d(month, n),
            ..CalendarDay::default()
        }
    }

    fn december() -> Vec<CalendarDay> {
        vec![
            day(12, 2),
            CalendarDay {
                is_weekend: true,
                ..day(12, 5)
            },
            CalendarDay {
                has_holiday: true,
                holiday_names: vec!["Inmaculada Concepción".into()],
                ..day(12, 8)
            },
            CalendarDay {
                absence_names: vec!["Vacaciones".into()],
                ..day(12, 9)
            },
            CalendarDay {
                absence_names: vec!["Baja médica".into()],
                ..day(12, 10)
            },
        ]
    }

    fn provider() -> FakeProvider {
        FakeProvider::new(december(), d(12, 2).and_hms_opt(8, 0, 0).unwrap())
    }

    #[tokio::test]
    async fn month_lists_every_day_with_its_kind_and_names() {
        let views = calendar_month_with(&provider(), 2026, 12).await.unwrap();
        assert_eq!(views.len(), 31);
        let get = |n: usize| &views[n - 1];
        assert_eq!(get(1).date, "2026-12-01");
        assert_eq!(get(1).kind, DayKind::Unknown);
        assert_eq!(get(2).kind, DayKind::Working);
        assert_eq!(get(5).kind, DayKind::Weekend);
        assert_eq!(get(8).kind, DayKind::Holiday);
        assert_eq!(get(8).names, ["Inmaculada Concepción"]);
        assert_eq!(get(9).kind, DayKind::Vacation);
        assert_eq!(get(10).kind, DayKind::Absence);
        assert_eq!(views[30].date, "2026-12-31");
    }

    #[tokio::test]
    async fn month_serializes_in_the_shape_the_ui_reads() {
        let views = calendar_month_with(&provider(), 2026, 12).await.unwrap();
        assert_eq!(
            serde_json::to_value(&views[7]).unwrap(),
            json!({"date":"2026-12-08","kind":"holiday","names":["Inmaculada Concepción"]})
        );
    }

    #[tokio::test]
    async fn month_rejects_an_invalid_month() {
        assert_eq!(
            calendar_month_with(&provider(), 2026, 13).await,
            Err(CommandError::Unavailable)
        );
    }

    #[tokio::test]
    async fn provider_errors_map_to_command_errors() {
        let fake = provider();
        fake.fail_reads(Some(ProviderError::Unauthorized));
        assert_eq!(
            calendar_month_with(&fake, 2026, 12).await,
            Err(CommandError::NoSession)
        );
        fake.fail_reads(Some(ProviderError::Network("secret-host".into())));
        assert_eq!(
            day_detail_with(&fake, d(12, 2)).await,
            Err(CommandError::Unavailable)
        );
    }

    #[tokio::test]
    async fn detail_of_a_working_day_has_slots_and_signs_and_never_signs() {
        let fake = provider().with_signs(d(12, 2), 2);
        let detail = day_detail_with(&fake, d(12, 2)).await.unwrap();
        assert_eq!(detail.kind, DayKind::Working);
        assert_eq!(
            serde_json::to_value(&detail).unwrap(),
            json!({
                "date": "2026-12-02",
                "kind": "working",
                "names": [],
                "slots": [{"start":"08:00","end":"14:00"},{"start":"15:00","end":"17:00"}],
                "signs": [{"time":"08:00","kind":"in"},{"time":"09:00","kind":"out"}],
            })
        );
        assert_eq!(fake.sign_calls(), 0);
    }

    #[tokio::test]
    async fn detail_of_a_holiday_has_no_slots() {
        let detail = day_detail_with(&provider(), d(12, 8)).await.unwrap();
        assert_eq!(detail.kind, DayKind::Holiday);
        assert_eq!(detail.names, ["Inmaculada Concepción"]);
        assert!(detail.slots.is_empty());
        assert!(detail.signs.is_empty());
    }
}
