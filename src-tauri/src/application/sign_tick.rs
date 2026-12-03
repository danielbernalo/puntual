//! One scheduler tick: decide and, when due, perform today's next sign.

use chrono::{NaiveDate, NaiveDateTime};

use super::PlanSettings;
use crate::domain::day_status::DayStatus;
use crate::domain::decision::{DayFacts, NextAction, RowRecord, next_action};
use crate::domain::planner::{PlannedSign, SignKind, plan_day};
use crate::ports::{ProviderError, RegisteredSign, TimeTrackingProvider};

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
    /// The POST or the read-back failed, so whether the sign was registered is
    /// unknown. It is never POSTed again automatically.
    SignUnconfirmed {
        kind: SignKind,
        planned: NaiveDateTime,
        reason: ProviderError,
    },
    /// Planned signs whose catch-up window passed: ask the user.
    NeedsDecision(Vec<PlannedSign>),
}

/// What a single sign POST led to, after reading the signs back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignCheck {
    /// The new sign is visible.
    Confirmed,
    /// The provider accepted the POST but the sign never showed up.
    NotVisible,
    /// The POST or the read-back failed: the sign may or may not be registered.
    Unknown(ProviderError),
}

/// Today's plan as read from the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DayView {
    NonWorking(DayStatus),
    Working {
        plan: Vec<PlannedSign>,
        signs: Vec<RegisteredSign>,
        /// Breaks excluded.
        theoretical_minutes: i64,
    },
}

/// Reads the calendar, schedule and signs of `date` and plans it.
pub async fn read_day<P: TimeTrackingProvider>(
    provider: &P,
    date: NaiveDate,
    settings: &PlanSettings,
) -> Result<DayView, ProviderError> {
    let calendar = provider.calendar(date, date).await?;
    let status = DayStatus::classify(calendar.iter().find(|day| day.date == date));
    if !status.is_working() {
        return Ok(DayView::NonWorking(status));
    }
    let schedule = provider.schedule(date).await?;
    let theoretical_minutes = schedule.total_minutes();
    let schedule = settings.effective_schedule(schedule);
    let plan = plan_day(date, &schedule, settings.window, settings.seed);
    let signs = provider.signs(date).await?;
    Ok(DayView::Working {
        plan,
        signs,
        theoretical_minutes,
    })
}

/// Without Puntual's ledger a return from a break is never signed.
pub async fn tick<P: TimeTrackingProvider>(
    provider: &P,
    now: NaiveDateTime,
    settings: &PlanSettings,
) -> Result<TickOutcome, ProviderError> {
    let (plan, signs) = match read_day(provider, now.date(), settings).await? {
        DayView::NonWorking(status) => return Ok(TickOutcome::NonWorking(status)),
        DayView::Working { plan, signs, .. } => (plan, signs),
    };
    let records = vec![RowRecord::default(); plan.len()];
    let day = DayFacts {
        plan: &plan,
        records: &records,
        last: signs.last().map(|s| s.kind),
        in_doubt: &[],
    };

    Ok(match next_action(&day, now, settings.catch_up) {
        NextAction::Complete => TickOutcome::Complete,
        NextAction::WaitUntil { at, index } => TickOutcome::Waiting {
            at,
            kind: plan[index].kind,
        },
        NextAction::NeedsDecision { index }
        | NextAction::Blocked { index }
        | NextAction::InDoubt { index } => TickOutcome::NeedsDecision(vec![plan[index]]),
        NextAction::SignNow { index } => {
            let PlannedSign { kind, planned, .. } = plan[index];
            match post_and_verify(provider, now, settings, signs.len()).await? {
                SignCheck::Confirmed => TickOutcome::Signed { kind, planned },
                SignCheck::NotVisible => TickOutcome::SignNotRegistered { kind },
                SignCheck::Unknown(reason) => TickOutcome::SignUnconfirmed {
                    kind,
                    planned,
                    reason,
                },
            }
        }
    })
}

/// Signs once and checks the sign was registered, telling a sign that is not
/// visible from one that could not be confirmed. Never retries the POST.
///
/// This bypasses the engine's signing lock and its unconfirmed-attempt ledger,
/// so it must not be used to sign for real outside the engine.
pub async fn sign_and_verify<P: TimeTrackingProvider>(
    provider: &P,
    now: NaiveDateTime,
    settings: &PlanSettings,
) -> Result<SignCheck, ProviderError> {
    let before = provider.signs(now.date()).await?.len();
    post_and_verify(provider, now, settings, before).await
}

/// Posts one sign and reads the signs back. Never retries the POST. Only
/// [`ProviderError::Unauthorized`] from the POST is returned as an error: any
/// other failure leaves the outcome unknown, because a timed-out POST may still
/// have been registered.
pub async fn post_and_verify<P: TimeTrackingProvider>(
    provider: &P,
    now: NaiveDateTime,
    settings: &PlanSettings,
    signs_before: usize,
) -> Result<SignCheck, ProviderError> {
    let posted = provider.sign().await;
    if posted == Err(ProviderError::Unauthorized) {
        return Err(ProviderError::Unauthorized);
    }
    let mut read_error = None;
    for attempt in 0..settings.verify_attempts.max(1) {
        if attempt > 0 {
            tokio::time::sleep(settings.verify_delay).await;
        }
        match provider.signs(now.date()).await {
            Ok(signs) if signs.len() > signs_before => return Ok(SignCheck::Confirmed),
            Ok(_) => read_error = None,
            Err(error) => read_error = Some(error),
        }
    }
    Ok(match (posted, read_error) {
        (Err(error), _) | (Ok(()), Some(error)) => SignCheck::Unknown(error),
        (Ok(()), None) => SignCheck::NotVisible,
    })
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

    fn network() -> ProviderError {
        ProviderError::Network("/api/svc/signs/signs: timed out".into())
    }

    #[tokio::test]
    async fn post_timeout_with_registered_sign_is_signed() {
        let mut provider = working_today(at(8, 0));
        provider.sign_error = Some(network());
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
    async fn post_timeout_without_visible_sign_is_unconfirmed_and_never_reposted() {
        let mut provider = working_today(at(8, 0));
        provider.sign_error = Some(network());
        provider.drop_signs = true;
        let outcome = tick(&provider, at(8, 0), &settings()).await.unwrap();
        assert_eq!(
            outcome,
            TickOutcome::SignUnconfirmed {
                kind: SignKind::In,
                planned: at(8, 0),
                reason: network(),
            }
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn unexpected_post_response_is_unconfirmed() {
        let mut provider = working_today(at(8, 0));
        provider.sign_error = Some(ProviderError::Unexpected("HTTP 502".into()));
        provider.drop_signs = true;
        let outcome = tick(&provider, at(8, 0), &settings()).await.unwrap();
        assert!(
            matches!(
                outcome,
                TickOutcome::SignUnconfirmed {
                    kind: SignKind::In,
                    ..
                }
            ),
            "{outcome:?}"
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn unauthorized_post_still_propagates() {
        let mut provider = working_today(at(8, 0));
        provider.sign_error = Some(ProviderError::Unauthorized);
        provider.drop_signs = true;
        assert_eq!(
            tick(&provider, at(8, 0), &settings()).await,
            Err(ProviderError::Unauthorized)
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn failed_read_back_after_post_is_unconfirmed_not_an_error() {
        let mut provider = working_today(at(8, 0));
        provider.reads_fail_after_sign = Some(network());
        let outcome = tick(&provider, at(8, 0), &settings()).await.unwrap();
        assert_eq!(
            outcome,
            TickOutcome::SignUnconfirmed {
                kind: SignKind::In,
                planned: at(8, 0),
                reason: network(),
            }
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn post_and_verify_reports_each_outcome() {
        let confirmed = working_today(at(9, 0));
        assert_eq!(
            post_and_verify(&confirmed, at(9, 0), &settings(), 0).await,
            Ok(SignCheck::Confirmed)
        );
        let mut hidden = working_today(at(9, 0));
        hidden.drop_signs = true;
        assert_eq!(
            post_and_verify(&hidden, at(9, 0), &settings(), 0).await,
            Ok(SignCheck::NotVisible)
        );
        let mut unknown = working_today(at(9, 0));
        unknown.drop_signs = true;
        unknown.sign_error = Some(network());
        assert_eq!(
            post_and_verify(&unknown, at(9, 0), &settings(), 0).await,
            Ok(SignCheck::Unknown(network()))
        );
        assert_eq!(
            confirmed.sign_calls() + hidden.sign_calls() + unknown.sign_calls(),
            3
        );
    }

    #[tokio::test]
    async fn sign_and_verify_tells_each_outcome_apart() {
        let confirmed = working_today(at(9, 31));
        assert_eq!(
            sign_and_verify(&confirmed, at(9, 31), &settings()).await,
            Ok(SignCheck::Confirmed)
        );
        let mut hidden = working_today(at(9, 31));
        hidden.drop_signs = true;
        assert_eq!(
            sign_and_verify(&hidden, at(9, 31), &settings()).await,
            Ok(SignCheck::NotVisible)
        );
        assert_eq!(hidden.sign_calls(), 1);
        let mut unknown = working_today(at(9, 31));
        unknown.drop_signs = true;
        unknown.sign_error = Some(network());
        assert_eq!(
            sign_and_verify(&unknown, at(9, 31), &settings()).await,
            Ok(SignCheck::Unknown(network()))
        );
        assert_eq!(unknown.sign_calls(), 1, "never retried");
        let mut refused = working_today(at(9, 31));
        refused.drop_signs = true;
        refused.sign_error = Some(ProviderError::Unauthorized);
        assert_eq!(
            sign_and_verify(&refused, at(9, 31), &settings()).await,
            Err(ProviderError::Unauthorized)
        );
        assert_eq!(refused.sign_calls(), 1);
    }
}
