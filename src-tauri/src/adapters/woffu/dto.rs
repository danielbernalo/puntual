//! Woffu API response shapes, parsed leniently: unknown fields (including the
//! `$id` keys of Woffu's JSON.NET output) are ignored and nullable fields are optional.

use chrono::{NaiveDateTime, NaiveTime};
use serde::Deserialize;

use crate::domain::day_status::CalendarDay;
use crate::domain::planner::SignKind;
use crate::domain::schedule::{DaySchedule, ScheduleError, Slot};
use crate::ports::RegisteredSign;

/// Name used when Woffu sends an absence without a name: the day must still count
/// as non-working (fail closed).
pub const UNNAMED_ABSENCE: &str = "_UnnamedAbsence";

/// Only signs of this type were made by a person. Type 1 is a schedule
/// placeholder and type 2 a break auto-filled by Woffu.
const REAL_SIGN_TYPE: i64 = 0;

/// One entry of `GET /api/users/calendar-events`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CalendarEventDto {
    /// Local naive date, e.g. `2026-12-02T00:00:00.000`.
    pub date: NaiveDateTime,
    #[serde(default)]
    pub is_weekend: Option<bool>,
    #[serde(default)]
    pub calendar: Option<CalendarDto>,
    #[serde(default)]
    pub event: Option<EventDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CalendarDto {
    #[serde(default)]
    pub has_holiday: Option<bool>,
    #[serde(default)]
    pub holiday_names: Option<Vec<String>>,
    #[serde(default)]
    pub has_event: Option<bool>,
    #[serde(default)]
    pub event_names: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct EventDto {
    #[serde(default)]
    pub absence_events: Option<Vec<AbsenceDto>>,
    #[serde(default)]
    pub absence_pending_events: Option<Vec<AbsenceDto>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct AbsenceDto {
    /// A resource key such as `_VacationTypeVacation`; kept untranslated.
    #[serde(default)]
    pub agreement_event: Option<String>,
}

impl From<CalendarEventDto> for CalendarDay {
    /// Pending absences count as absences on purpose: never sign on a day with a
    /// requested absence. Presence events (telework) keep the day working.
    fn from(dto: CalendarEventDto) -> Self {
        let calendar = dto.calendar;
        let event = dto.event;
        let absence_names = event
            .into_iter()
            .flat_map(|e| {
                let approved = e.absence_events.unwrap_or_default();
                let pending = e.absence_pending_events.unwrap_or_default();
                approved.into_iter().chain(pending)
            })
            .map(|a| {
                a.agreement_event
                    .unwrap_or_else(|| UNNAMED_ABSENCE.to_string())
            })
            .collect();
        let (has_holiday, holiday_names, has_event, event_names) = match calendar {
            Some(c) => (
                c.has_holiday.unwrap_or(false),
                c.holiday_names.unwrap_or_default(),
                c.has_event.unwrap_or(false),
                c.event_names.unwrap_or_default(),
            ),
            None => Default::default(),
        };
        Self {
            date: dto.date.date(),
            is_weekend: dto.is_weekend.unwrap_or(false),
            has_holiday,
            holiday_names,
            has_event,
            event_names,
            absence_names,
        }
    }
}

/// Body of `GET /api/svc/core/users/{id}/diarysummaries/workday/slots?date=`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkdaySlotsDto {
    #[serde(default, alias = "DiarySummaryWorkday")]
    pub diary_summary_workday: Option<DiarySummaryWorkdayDto>,
    #[serde(default, alias = "SignSlots")]
    pub sign_slots: Option<Vec<SignSlotDto>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiarySummaryWorkdayDto {
    #[serde(default, alias = "StartTime")]
    pub start_time: Option<NaiveTime>,
    #[serde(default, alias = "EndTime1")]
    pub end_time1: Option<NaiveTime>,
    #[serde(default, alias = "StartTime2")]
    pub start_time2: Option<NaiveTime>,
    #[serde(default, alias = "EndTime2")]
    pub end_time2: Option<NaiveTime>,
    #[serde(default, alias = "StartTime3")]
    pub start_time3: Option<NaiveTime>,
    #[serde(default, alias = "EndTime3")]
    pub end_time3: Option<NaiveTime>,
    #[serde(default, alias = "StartTime4")]
    pub start_time4: Option<NaiveTime>,
    #[serde(default, alias = "EndTime4")]
    pub end_time4: Option<NaiveTime>,
}

impl DiarySummaryWorkdayDto {
    /// Builds the theoretical schedule, skipping slots missing a start or an end.
    pub fn schedule(&self) -> Result<DaySchedule, ScheduleError> {
        let pairs = [
            (self.start_time, self.end_time1),
            (self.start_time2, self.end_time2),
            (self.start_time3, self.end_time3),
            (self.start_time4, self.end_time4),
        ];
        let slots = pairs
            .into_iter()
            .filter_map(|pair| match pair {
                (Some(start), Some(end)) => Some(Slot { start, end }),
                _ => None,
            })
            .collect();
        DaySchedule::new(slots)
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct SignSlotDto {
    #[serde(default, rename = "in", alias = "In")]
    pub sign_in: Option<SignDto>,
    #[serde(default, rename = "out", alias = "Out")]
    pub sign_out: Option<SignDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SignDto {
    #[serde(default, alias = "SignType")]
    pub sign_type: Option<i64>,
    /// Local wall time of the sign, e.g. `2026-12-01T08:05:14.117`.
    #[serde(default, alias = "TrueDate")]
    pub true_date: Option<NaiveDateTime>,
}

impl SignDto {
    fn real_at(&self) -> Option<NaiveDateTime> {
        (self.sign_type == Some(REAL_SIGN_TYPE))
            .then_some(self.true_date)
            .flatten()
    }
}

impl WorkdaySlotsDto {
    /// Signs made by a person, in chronological order.
    pub fn real_signs(&self) -> Vec<RegisteredSign> {
        let mut signs: Vec<RegisteredSign> = self
            .sign_slots
            .iter()
            .flatten()
            .flat_map(|slot| {
                let sign = |side: &Option<SignDto>, kind| {
                    side.as_ref()
                        .and_then(SignDto::real_at)
                        .map(|at| RegisteredSign { at, kind })
                };
                [
                    sign(&slot.sign_in, SignKind::In),
                    sign(&slot.sign_out, SignKind::Out),
                ]
            })
            .flatten()
            .collect();
        signs.sort_by_key(|s| s.at);
        signs
    }
}

/// Body of `POST /api/svc/signs/signs`. Field names and nulls are what the Woffu
/// web app sends.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SignRequestDto {
    pub agreement_event_id: Option<i64>,
    pub request_id: Option<i64>,
    pub device_id: &'static str,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub timezone_offset: i32,
}

impl SignRequestDto {
    pub fn web_app(timezone_offset: i32) -> Self {
        Self {
            agreement_event_id: None,
            request_id: None,
            device_id: "WebApp",
            latitude: None,
            longitude: None,
            timezone_offset,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::day_status::DayStatus;

    #[test]
    fn unnamed_absence_still_makes_the_day_non_working() {
        let json = r#"{"Date":"2026-12-02T00:00:00.000","IsWeekend":false,
            "Event":{"AbsenceEvents":[{"AgreementEvent":null}],"AbsencePendingEvents":[{}]}}"#;
        let dto: CalendarEventDto = serde_json::from_str(json).unwrap();
        let day = CalendarDay::from(dto);
        assert_eq!(day.absence_names, vec![UNNAMED_ABSENCE, UNNAMED_ABSENCE]);
        assert!(!DayStatus::classify(Some(&day)).is_working());
    }
}
