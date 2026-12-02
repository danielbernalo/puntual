//! One scheduler tick: decide and, when due, perform today's next sign.

use chrono::NaiveDateTime;

use super::PlanSettings;
use crate::domain::day_status::DayStatus;
use crate::domain::decision::{NextAction, next_action};
use crate::domain::planner::{PlannedSign, SignKind, plan_day};
use crate::ports::{ProviderError, TimeTrackingProvider};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TickOutcome {
    NonWorking(DayStatus),
    Complete,
    Waiting {
        at: NaiveDateTime,
        kind: SignKind,
    },
    Signed {
        kind: SignKind,
        planned: NaiveDateTime,
    },
    /// The provider accepted the POST but the sign never showed up.
    SignNotRegistered {
        kind: SignKind,
    },
    /// Planned signs whose catch-up window passed: ask the user.
    NeedsDecision(Vec<PlannedSign>),
}

pub async fn tick<P: TimeTrackingProvider>(
    provider: &P,
    now: NaiveDateTime,
    settings: &PlanSettings,
) -> Result<TickOutcome, ProviderError> {
    let today = now.date();
    let calendar = provider.calendar(today, today).await?;
    let status = DayStatus::classify(calendar.iter().find(|day| day.date == today));
    if !status.is_working() {
        return Ok(TickOutcome::NonWorking(status));
    }

    let schedule = settings.effective_schedule(provider.schedule(today).await?);
    let plan = plan_day(today, &schedule, settings.window, settings.seed);
    let signs_done = provider.signs(today).await?.len();

    Ok(
        match next_action(&plan, signs_done, now, settings.catch_up) {
            NextAction::Complete => TickOutcome::Complete,
            NextAction::WaitUntil { at, index } => TickOutcome::Waiting {
                at,
                kind: plan[index].kind,
            },
            NextAction::NeedsDecision { indexes } => {
                TickOutcome::NeedsDecision(indexes.into_iter().map(|i| plan[i]).collect())
            }
            NextAction::SignNow { index } => {
                let PlannedSign { kind, planned, .. } = plan[index];
                if verified_sign(provider, now, settings, signs_done).await? {
                    TickOutcome::Signed { kind, planned }
                } else {
                    TickOutcome::SignNotRegistered { kind }
                }
            }
        },
    )
}

/// Signs once and checks the sign was registered. Never retries the POST.
/// Returns `true` when the new sign is visible.
pub async fn sign_and_verify<P: TimeTrackingProvider>(
    provider: &P,
    now: NaiveDateTime,
    settings: &PlanSettings,
) -> Result<bool, ProviderError> {
    let before = provider.signs(now.date()).await?.len();
    verified_sign(provider, now, settings, before).await
}

async fn verified_sign<P: TimeTrackingProvider>(
    provider: &P,
    now: NaiveDateTime,
    settings: &PlanSettings,
    signs_before: usize,
) -> Result<bool, ProviderError> {
    provider.sign().await?;
    for attempt in 0..settings.verify_attempts {
        if attempt > 0 {
            tokio::time::sleep(settings.verify_delay).await;
        }
        if provider.signs(now.date()).await?.len() > signs_before {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::fake::FakeProvider;
    use crate::domain::day_status::CalendarDay;
    use crate::domain::planner::JitterWindow;
    use chrono::NaiveDate;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    }

    fn at(h: u32, m: u32) -> NaiveDateTime {
        today().and_hms_opt(h, m, 0).unwrap()
    }

    fn settings() -> PlanSettings {
        PlanSettings {
            window: JitterWindow::EXACT,
            verify_delay: std::time::Duration::ZERO,
            sign_breaks: true,
            ..PlanSettings::with_seed(7)
        }
    }

    fn working_today(now: NaiveDateTime) -> FakeProvider {
        FakeProvider::new(
            vec![CalendarDay {
                date: today(),
                ..Default::default()
            }],
            now,
        )
    }

    #[tokio::test]
    async fn waits_before_first_sign() {
        let provider = working_today(at(7, 30));
        let outcome = tick(&provider, at(7, 30), &settings()).await.unwrap();
        assert_eq!(
            outcome,
            TickOutcome::Waiting {
                at: at(8, 0),
                kind: SignKind::In
            }
        );
        assert_eq!(provider.sign_calls(), 0);
    }

    #[tokio::test]
    async fn signs_in_when_due_and_verifies() {
        let provider = working_today(at(8, 0));
        let outcome = tick(&provider, at(8, 0), &settings()).await.unwrap();
        assert_eq!(
            outcome,
            TickOutcome::Signed {
                kind: SignKind::In,
                planned: at(8, 0)
            }
        );
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(provider.signs.lock().unwrap()[&today()].len(), 1);
    }

    #[tokio::test]
    async fn signs_out_after_morning_in() {
        let provider = working_today(at(14, 2)).with_signs(today(), 1);
        let outcome = tick(&provider, at(14, 2), &settings()).await.unwrap();
        assert_eq!(
            outcome,
            TickOutcome::Signed {
                kind: SignKind::Out,
                planned: at(14, 0)
            }
        );
    }

    #[tokio::test]
    async fn unregistered_sign_is_reported_and_never_retried() {
        let mut provider = working_today(at(8, 0));
        provider.drop_signs = true;
        let outcome = tick(&provider, at(8, 0), &settings()).await.unwrap();
        assert_eq!(
            outcome,
            TickOutcome::SignNotRegistered { kind: SignKind::In }
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn past_catch_up_window_asks_instead_of_signing() {
        let provider = working_today(at(9, 30));
        let outcome = tick(&provider, at(9, 30), &settings()).await.unwrap();
        let TickOutcome::NeedsDecision(pending) = outcome else {
            panic!("expected a decision, got {outcome:?}");
        };
        assert_eq!(pending.len(), 1);
        assert_eq!(
            (pending[0].kind, pending[0].theoretical),
            (SignKind::In, at(8, 0))
        );
        assert_eq!(provider.sign_calls(), 0);
    }

    #[tokio::test]
    async fn complete_day_does_nothing() {
        let provider = working_today(at(18, 0)).with_signs(today(), 4);
        assert_eq!(
            tick(&provider, at(18, 0), &settings()).await.unwrap(),
            TickOutcome::Complete
        );
        assert_eq!(provider.sign_calls(), 0);
    }

    #[tokio::test]
    async fn holiday_and_unknown_days_never_sign() {
        let holiday = CalendarDay {
            date: today(),
            has_holiday: true,
            holiday_names: vec!["Festivo local".into()],
            ..Default::default()
        };
        let provider = FakeProvider::new(vec![holiday], at(8, 0));
        assert_eq!(
            tick(&provider, at(8, 0), &settings()).await.unwrap(),
            TickOutcome::NonWorking(DayStatus::Holiday(vec!["Festivo local".into()]))
        );
        let no_calendar = FakeProvider::new(vec![], at(8, 0));
        assert_eq!(
            tick(&no_calendar, at(8, 0), &settings()).await.unwrap(),
            TickOutcome::NonWorking(DayStatus::Unknown)
        );
        assert_eq!(provider.sign_calls() + no_calendar.sign_calls(), 0);
    }

    #[tokio::test]
    async fn default_signs_only_entry_and_exit() {
        let defaults = PlanSettings {
            sign_breaks: false,
            ..settings()
        };
        // After the morning IN, the next sign is the 17:00 OUT, not the 14:00 break.
        let provider = working_today(at(14, 2)).with_signs(today(), 1);
        assert_eq!(
            tick(&provider, at(14, 2), &defaults).await.unwrap(),
            TickOutcome::Waiting {
                at: at(17, 0),
                kind: SignKind::Out
            }
        );
        let done = working_today(at(17, 30)).with_signs(today(), 2);
        assert_eq!(
            tick(&done, at(17, 30), &defaults).await.unwrap(),
            TickOutcome::Complete
        );
    }

    #[tokio::test]
    async fn manual_sign_now_verifies() {
        let provider = working_today(at(9, 31));
        assert!(
            sign_and_verify(&provider, at(9, 31), &settings())
                .await
                .unwrap()
        );
        let mut dropping = working_today(at(9, 31));
        dropping.drop_signs = true;
        assert!(
            !sign_and_verify(&dropping, at(9, 31), &settings())
                .await
                .unwrap()
        );
        assert_eq!(dropping.sign_calls(), 1);
    }
}
