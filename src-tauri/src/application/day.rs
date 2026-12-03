use chrono::{Duration, NaiveDate, NaiveDateTime};

use crate::domain::decision::{DayFacts, RowRecord};
use crate::domain::planner::{PlannedSign, SignKind};
use crate::domain::state::{AppState, Attempt, AttemptOutcome, SignRef};
use crate::ports::RegisteredSign;

/// Woffu may register a sign slightly before Puntual's clock says it posted it.
const CLOCK_SKEW: Duration = Duration::minutes(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayLedger {
    pub records: Vec<RowRecord>,
    pub last: Option<SignKind>,
    pub in_doubt: Vec<SignKind>,
}

impl DayLedger {
    pub fn new(
        state: &AppState,
        date: NaiveDate,
        plan: &[PlannedSign],
        signs: &[RegisteredSign],
        dry_run: bool,
    ) -> Self {
        let timeline = timeline(state, date, signs, dry_run);
        let records = plan
            .iter()
            .enumerate()
            .map(|(index, planned)| {
                let attempt = state.attempt(&SignRef::new(date, index, planned).id());
                let outcome = attempt.map(|a| a.outcome);
                let simulated = dry_run && outcome == Some(AttemptOutcome::DryRun);
                let made = simulated
                    || matches!(
                        outcome,
                        Some(AttemptOutcome::Confirmed | AttemptOutcome::Unconfirmed)
                    );
                let shown = |a: &Attempt| {
                    simulated
                        || signs
                            .iter()
                            .any(|s| s.kind == planned.kind && s.at >= a.at - CLOCK_SKEW)
                };
                RowRecord {
                    attempted: outcome.is_some_and(|o| o != AttemptOutcome::DryRun),
                    // Older versions saved manual signs under a planned id, before its time.
                    confirmed: (simulated || outcome == Some(AttemptOutcome::Confirmed))
                        && attempt.is_some_and(|a| a.at >= a.sign.planned && shown(a)),
                    registered_last: made
                        && attempt.is_some_and(|a| registered_last(&timeline, a, planned.kind)),
                }
            })
            .collect();
        let in_doubt = newer_attempts(state, date, signs)
            .filter(|a| a.outcome == AttemptOutcome::Unconfirmed)
            .map(|a| a.sign.kind)
            .collect();
        Self {
            records,
            last: timeline.last().map(|&(_, kind)| kind),
            in_doubt,
        }
    }

    pub fn facts<'a>(&'a self, plan: &'a [PlannedSign]) -> DayFacts<'a> {
        DayFacts {
            plan,
            records: &self.records,
            last: self.last,
            in_doubt: &self.in_doubt,
        }
    }
}

/// Kind of the last sign of `date`, simulated signs included in dry run.
pub fn last_kind(
    state: &AppState,
    date: NaiveDate,
    signs: &[RegisteredSign],
    dry_run: bool,
) -> Option<SignKind> {
    timeline(state, date, signs, dry_run)
        .last()
        .map(|&(_, kind)| kind)
}

/// Woffu's signs, followed in dry run by the "would sign" records newer than them.
fn timeline(
    state: &AppState,
    date: NaiveDate,
    signs: &[RegisteredSign],
    dry_run: bool,
) -> Vec<(NaiveDateTime, SignKind)> {
    let mut simulated: Vec<_> = newer_attempts(state, date, signs)
        .filter(|a| dry_run && a.outcome == AttemptOutcome::DryRun)
        .map(|a| (a.at, a.sign.kind))
        .collect();
    simulated.sort_by_key(|&(at, _)| at);
    signs
        .iter()
        .map(|s| (s.at, s.kind))
        .chain(simulated)
        .collect()
}

/// The only sign since `attempt` is the last one, of its kind.
fn registered_last(
    timeline: &[(NaiveDateTime, SignKind)],
    attempt: &Attempt,
    kind: SignKind,
) -> bool {
    let since = attempt.at - CLOCK_SKEW;
    timeline.iter().filter(|&&(at, _)| at >= since).count() == 1
        && timeline
            .last()
            .is_some_and(|&(at, k)| at >= since && k == kind)
}

fn newer_attempts<'a>(
    state: &'a AppState,
    date: NaiveDate,
    signs: &[RegisteredSign],
) -> impl Iterator<Item = &'a Attempt> {
    let since = signs.last().map(|s| s.at);
    state
        .attempts
        .iter()
        .filter(move |a| a.sign.date == date && since.is_none_or(|at| a.at >= at))
}
