//! Finds missing signs for today and the previous working day (for notifications).

use chrono::{Duration, NaiveDate, NaiveDateTime};

use super::PlanSettings;
use super::day::DayLedger;
use crate::domain::day_status::{DayStatus, previous_working_day};
use crate::domain::decision::missing_sign;
use crate::domain::planner::{PlannedSign, plan_day};
use crate::domain::state::AppState;
use crate::ports::{ProviderError, TimeTrackingProvider};

/// How far back to look for the previous working day (covers long weekends and bridges).
pub const LOOKBACK_DAYS: i64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissedSign {
    pub date: NaiveDate,
    /// Position of the sign in the day's plan.
    pub index: usize,
    pub sign: PlannedSign,
}

pub async fn detect_missed<P: TimeTrackingProvider>(
    provider: &P,
    now: NaiveDateTime,
    settings: &PlanSettings,
    state: &AppState,
) -> Result<Vec<MissedSign>, ProviderError> {
    let today = now.date();
    let calendar = provider
        .calendar(today - Duration::days(LOOKBACK_DAYS), today)
        .await?;

    let mut days = Vec::with_capacity(2);
    if let Some(previous) = previous_working_day(&calendar, today) {
        days.push(previous);
    }
    if DayStatus::classify(calendar.iter().find(|day| day.date == today)).is_working() {
        days.push(today);
    }

    let mut missed = Vec::new();
    for date in days {
        let schedule = settings.effective_schedule(provider.schedule(date).await?);
        let plan = plan_day(date, &schedule, settings.window, settings.seed);
        let signs = provider.signs(date).await?;
        let finished = date < today;
        let dry_run = state.settings.dry_run && !finished;
        let ledger = DayLedger::new(state, date, &plan, &signs, dry_run);
        missed.extend(
            missing_sign(&ledger.facts(&plan), now, settings.catch_up, finished).map(|index| {
                MissedSign {
                    date,
                    index,
                    sign: plan[index],
                }
            }),
        );
    }
    Ok(missed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::fake::FakeProvider;
    use crate::domain::day_status::CalendarDay;
    use crate::domain::planner::{JitterWindow, SignKind};
    use crate::domain::schedule::DaySchedule;
    use crate::domain::state::{AttemptOutcome, SignRef};

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn settings() -> PlanSettings {
        PlanSettings {
            window: JitterWindow::EXACT,
            verify_delay: std::time::Duration::ZERO,
            sign_breaks: true,
            ..PlanSettings::with_seed(7)
        }
    }

    fn ledger() -> AppState {
        let mut state = AppState::new(7);
        state.settings.dry_run = false;
        state
    }

    fn working(day: u32) -> CalendarDay {
        CalendarDay {
            date: d(day),
            ..Default::default()
        }
    }

    fn summary(missed: &[MissedSign]) -> Vec<(NaiveDate, SignKind, String)> {
        missed
            .iter()
            .map(|m| {
                (
                    m.date,
                    m.sign.kind,
                    m.sign.theoretical.format("%H:%M").to_string(),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn reports_yesterday_missing_out_and_today_missing_in() {
        let now = d(2).and_hms_opt(8, 20, 0).unwrap();
        let provider = FakeProvider::new(vec![working(1), working(2)], now).with_signs(d(1), 3);
        let missed = detect_missed(&provider, now, &settings(), &ledger())
            .await
            .unwrap();
        assert_eq!(
            summary(&missed),
            vec![
                (d(1), SignKind::Out, "17:00".into()),
                (d(2), SignKind::In, "08:00".into())
            ]
        );
    }

    #[tokio::test]
    async fn reports_the_plan_index_of_each_missed_sign() {
        let now = d(2).and_hms_opt(14, 11, 0).unwrap();
        let provider = FakeProvider::new(vec![working(1), working(2)], now)
            .with_signs(d(1), 3)
            .with_signs(d(2), 1);
        let missed = detect_missed(&provider, now, &settings(), &ledger())
            .await
            .unwrap();
        let indexes: Vec<_> = missed.iter().map(|m| (m.date, m.index)).collect();
        assert_eq!(indexes, vec![(d(1), 3), (d(2), 1)]);
    }

    #[tokio::test]
    async fn nothing_missing_when_days_are_complete() {
        let now = d(2).and_hms_opt(8, 5, 0).unwrap();
        let provider = FakeProvider::new(vec![working(1), working(2)], now).with_signs(d(1), 4);
        assert!(
            detect_missed(&provider, now, &settings(), &ledger())
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn previous_working_day_skips_weekend_and_holiday() {
        // Monday 7: weekend 5-6 and holiday Friday 4 → checks Thursday 3.
        let now = d(7).and_hms_opt(7, 0, 0).unwrap();
        let calendar = vec![
            working(3),
            CalendarDay {
                has_holiday: true,
                ..working(4)
            },
            CalendarDay {
                is_weekend: true,
                ..working(5)
            },
            CalendarDay {
                is_weekend: true,
                ..working(6)
            },
            working(7),
        ];
        let provider = FakeProvider::new(calendar, now).with_signs(d(3), 1);
        let missed = detect_missed(&provider, now, &settings(), &ledger())
            .await
            .unwrap();
        assert_eq!(
            summary(&missed),
            vec![(d(3), SignKind::Out, "17:00".into())]
        );
    }

    #[tokio::test]
    async fn default_mode_reports_missing_exit_only() {
        let now = d(2).and_hms_opt(8, 5, 0).unwrap();
        let defaults = PlanSettings {
            sign_breaks: false,
            ..settings()
        };
        let provider = FakeProvider::new(vec![working(1), working(2)], now).with_signs(d(1), 1);
        let missed = detect_missed(&provider, now, &defaults, &ledger())
            .await
            .unwrap();
        assert_eq!(
            summary(&missed),
            vec![(d(1), SignKind::Out, "17:00".into())]
        );
    }

    #[tokio::test]
    async fn dry_run_reads_only_woffu_signs_of_a_finished_day() {
        let now = d(2).and_hms_opt(8, 5, 0).unwrap();
        let mut state = AppState::new(7);
        let plan = plan_day(
            d(1),
            &DaySchedule::parse("08:00-14:00 15:00-17:00").unwrap(),
            settings().window,
            settings().seed,
        );
        let exit = SignRef::new(d(1), 3, &plan[3]);
        state.record_attempt(exit, plan[3].planned, AttemptOutcome::DryRun);
        let provider = FakeProvider::new(vec![working(1), working(2)], now)
            .with_registered(d(1), &[(8, 0, SignKind::In)]);
        let missed = detect_missed(&provider, now, &settings(), &state)
            .await
            .unwrap();
        assert_eq!(
            summary(&missed),
            vec![(d(1), SignKind::Out, "17:00".into())]
        );
    }

    #[tokio::test]
    async fn non_working_today_is_not_reported() {
        let now = d(8).and_hms_opt(12, 0, 0).unwrap();
        let calendar = vec![
            working(7),
            CalendarDay {
                has_holiday: true,
                ..working(8)
            },
        ];
        let provider = FakeProvider::new(calendar, now).with_signs(d(7), 4);
        assert!(
            detect_missed(&provider, now, &settings(), &ledger())
                .await
                .unwrap()
                .is_empty()
        );
    }
}
