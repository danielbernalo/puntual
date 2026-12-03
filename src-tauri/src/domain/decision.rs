//! Woffu signs toggle IN/OUT, so the last one tells whether the user is inside.

use chrono::{Duration, NaiveDateTime};

use super::planner::{PlannedSign, SignKind};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RowRecord {
    pub attempted: bool,
    /// Puntual signed it and Woffu shows it: history, never needed again.
    pub confirmed: bool,
    /// Woffu's last sign is the one this row's attempt registered.
    pub registered_last: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct DayFacts<'a> {
    pub plan: &'a [PlannedSign],
    pub records: &'a [RowRecord],
    pub last: Option<SignKind>,
    /// Kinds of POSTs with an unknown outcome: signing that kind again could undo them.
    pub in_doubt: &'a [SignKind],
}

impl DayFacts<'_> {
    pub fn latest_due(&self, now: NaiveDateTime) -> Option<usize> {
        self.plan.iter().rposition(|sign| sign.planned <= now)
    }

    fn record(&self, index: usize) -> RowRecord {
        self.records.get(index).copied().unwrap_or_default()
    }

    /// A break return is needed only right after Puntual's own break exit.
    pub fn needs(&self, index: usize) -> bool {
        let Some(sign) = self.plan.get(index) else {
            return false;
        };
        if self.record(index).confirmed {
            return false;
        }
        match sign.kind {
            SignKind::Out => self.last == Some(SignKind::In),
            SignKind::In if self.last == Some(SignKind::In) => false,
            SignKind::In => match index.checked_sub(1) {
                None => self.last.is_none(),
                Some(before) => {
                    self.plan[before].kind == SignKind::Out && self.record(before).registered_last
                }
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction {
    Complete,
    WaitUntil {
        at: NaiveDateTime,
        index: usize,
    },
    SignNow {
        index: usize,
    },
    /// Needed but past its catch-up window: never sign it blindly, ask.
    NeedsDecision {
        index: usize,
    },
    /// Needed but Puntual already attempted it.
    Blocked {
        index: usize,
    },
    /// Needed but an earlier POST of its kind has an unknown outcome.
    InDoubt {
        index: usize,
    },
}

pub fn next_action(day: &DayFacts<'_>, now: NaiveDateTime, catch_up: Duration) -> NextAction {
    let Some(index) = day.latest_due(now) else {
        return day
            .plan
            .first()
            .map_or(NextAction::Complete, |first| NextAction::WaitUntil {
                at: first.planned,
                index: 0,
            });
    };
    if !day.needs(index) {
        return day
            .plan
            .get(index + 1)
            .map_or(NextAction::Complete, |next| NextAction::WaitUntil {
                at: next.planned,
                index: index + 1,
            });
    }
    let sign = day.plan[index];
    if day.records.get(index).is_some_and(|r| r.attempted) {
        NextAction::Blocked { index }
    } else if day.in_doubt.contains(&sign.kind) {
        NextAction::InDoubt { index }
    } else if sign.planned + catch_up < now {
        NextAction::NeedsDecision { index }
    } else {
        NextAction::SignNow { index }
    }
}

/// Today also misses its entry while Woffu has no sign at all.
pub fn missing_sign(
    day: &DayFacts<'_>,
    now: NaiveDateTime,
    grace: Duration,
    finished: bool,
) -> Option<usize> {
    let first_entry = || day.plan.iter().position(|s| s.kind == SignKind::In);
    if finished {
        return match day.last {
            None => first_entry(),
            Some(SignKind::In) => day.plan.iter().rposition(|s| s.kind == SignKind::Out),
            Some(SignKind::Out) => None,
        }
        .filter(|&index| !day.record(index).confirmed);
    }
    match day.last {
        None => first_entry(),
        Some(_) => day.latest_due(now).filter(|&index| day.needs(index)),
    }
    .filter(|&index| {
        let record = day.record(index);
        !record.attempted && !record.confirmed && day.plan[index].planned + grace < now
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::planner::{JitterWindow, plan_day};
    use crate::domain::schedule::DaySchedule;
    use chrono::NaiveDate;

    const IN: SignKind = SignKind::In;
    const OUT: SignKind = SignKind::Out;

    fn plan() -> Vec<PlannedSign> {
        let date = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        plan_day(
            date,
            &DaySchedule::parse("08:00-14:00 15:00-17:00").unwrap(),
            JitterWindow::EXACT,
            1,
        )
    }

    fn at(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 2)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    const CATCH_UP: Duration = Duration::minutes(10);

    fn action(last: Option<SignKind>, records: &[RowRecord], now: NaiveDateTime) -> NextAction {
        action_in_doubt(last, records, &[], now)
    }

    fn action_in_doubt(
        last: Option<SignKind>,
        records: &[RowRecord],
        in_doubt: &[SignKind],
        now: NaiveDateTime,
    ) -> NextAction {
        let plan = plan();
        let mut all = vec![RowRecord::default(); plan.len()];
        all[..records.len()].copy_from_slice(records);
        let day = DayFacts {
            plan: &plan,
            records: &all,
            last,
            in_doubt,
        };
        next_action(&day, now, CATCH_UP)
    }

    const CONFIRMED: RowRecord = RowRecord {
        attempted: true,
        confirmed: true,
        registered_last: false,
    };
    const UNCONFIRMED: RowRecord = RowRecord {
        attempted: true,
        confirmed: false,
        registered_last: false,
    };
    const NONE: RowRecord = RowRecord {
        attempted: false,
        confirmed: false,
        registered_last: false,
    };
    const LAST: RowRecord = RowRecord {
        registered_last: true,
        ..UNCONFIRMED
    };
    const CONFIRMED_LAST: RowRecord = RowRecord {
        registered_last: true,
        ..CONFIRMED
    };

    #[test]
    fn waits_for_first_sign_before_it_is_due() {
        assert_eq!(
            action(None, &[], at(7, 30)),
            NextAction::WaitUntil {
                at: at(8, 0),
                index: 0
            }
        );
    }

    #[test]
    fn signs_the_first_entry_only_while_woffu_has_no_sign() {
        assert_eq!(
            action(None, &[], at(8, 0)),
            NextAction::SignNow { index: 0 }
        );
        assert_eq!(
            action(None, &[], at(8, 10)),
            NextAction::SignNow { index: 0 }
        );
        // Signed in and out by hand before the planned entry.
        assert_eq!(
            action(Some(OUT), &[], at(8, 0)),
            NextAction::WaitUntil {
                at: at(14, 0),
                index: 1
            }
        );
    }

    #[test]
    fn asks_user_when_catch_up_window_passed() {
        assert_eq!(
            action(None, &[], at(9, 30)),
            NextAction::NeedsDecision { index: 0 }
        );
    }

    #[test]
    fn only_the_latest_due_sign_matters() {
        // Woke at 16:00 with nothing signed: no return without Puntual's break exit.
        assert_eq!(
            action(None, &[], at(16, 0)),
            NextAction::WaitUntil {
                at: at(17, 0),
                index: 3
            }
        );
    }

    #[test]
    fn signs_an_exit_only_while_the_user_is_inside() {
        assert_eq!(
            action(Some(IN), &[], at(14, 2)),
            NextAction::SignNow { index: 1 }
        );
        assert_eq!(
            action(Some(OUT), &[], at(14, 2)),
            NextAction::WaitUntil {
                at: at(15, 0),
                index: 2
            }
        );
        assert_eq!(action(None, &[], at(17, 5)), NextAction::Complete);
    }

    #[test]
    fn a_break_return_needs_woffu_to_end_on_puntuals_break_exit() {
        for break_record in [CONFIRMED_LAST, LAST] {
            assert_eq!(
                action(Some(OUT), &[CONFIRMED, break_record], at(15, 5)),
                NextAction::SignNow { index: 2 }
            );
        }
        for break_record in [NONE, UNCONFIRMED, CONFIRMED] {
            assert_eq!(
                action(Some(OUT), &[CONFIRMED, break_record], at(15, 5)),
                NextAction::WaitUntil {
                    at: at(17, 0),
                    index: 3
                }
            );
        }
        assert_eq!(
            action(Some(IN), &[CONFIRMED, CONFIRMED_LAST], at(15, 5)),
            NextAction::WaitUntil {
                at: at(17, 0),
                index: 3
            }
        );
    }

    #[test]
    fn an_attempted_or_doubtful_sign_is_never_signed_again() {
        assert_eq!(
            action(None, &[UNCONFIRMED], at(8, 2)),
            NextAction::Blocked { index: 0 }
        );
        assert_eq!(
            action_in_doubt(None, &[], &[IN], at(8, 2)),
            NextAction::InDoubt { index: 0 }
        );
        assert_eq!(
            action_in_doubt(None, &[], &[OUT], at(8, 2)),
            NextAction::SignNow { index: 0 }
        );
    }

    #[test]
    fn complete_after_the_last_sign_or_without_plan() {
        assert_eq!(action(Some(OUT), &[], at(18, 0)), NextAction::Complete);
        let day = DayFacts {
            plan: &[],
            records: &[],
            last: None,
            in_doubt: &[],
        };
        assert_eq!(next_action(&day, at(9, 0), CATCH_UP), NextAction::Complete);
    }

    fn missing(last: Option<SignKind>, now: NaiveDateTime, finished: bool) -> Option<usize> {
        let plan = plan();
        let records = vec![RowRecord::default(); plan.len()];
        let day = DayFacts {
            plan: &plan,
            records: &records,
            last,
            in_doubt: &[],
        };
        missing_sign(&day, now, CATCH_UP, finished)
    }

    #[test]
    fn a_finished_day_misses_its_entry_or_its_exit() {
        assert_eq!(missing(None, at(23, 59), true), Some(0));
        assert_eq!(missing(Some(IN), at(23, 59), true), Some(3));
        assert_eq!(missing(Some(OUT), at(23, 59), true), None);
    }

    #[test]
    fn today_misses_the_latest_due_sign_after_the_grace() {
        assert_eq!(missing(Some(IN), at(14, 5), false), None);
        assert_eq!(missing(Some(IN), at(14, 11), false), Some(1));
        assert_eq!(missing(Some(OUT), at(14, 11), false), None);
        assert_eq!(missing(None, at(8, 20), false), Some(0));
    }

    #[test]
    fn today_misses_its_entry_while_woffu_has_no_sign() {
        assert_eq!(missing(None, at(16, 0), false), Some(0));
        assert_eq!(missing(None, at(17, 15), false), Some(0));
    }

    #[test]
    fn a_confirmed_row_is_history() {
        assert_eq!(
            action(Some(IN), &[CONFIRMED, CONFIRMED], at(14, 51)),
            NextAction::WaitUntil {
                at: at(15, 0),
                index: 2
            }
        );
        let plan = plan();
        let mut records = vec![CONFIRMED; plan.len()];
        records[0] = NONE;
        let day = DayFacts {
            plan: &plan,
            records: &records,
            last: Some(IN),
            in_doubt: &[],
        };
        assert_eq!(missing_sign(&day, at(14, 51), CATCH_UP, false), None);
        assert_eq!(missing_sign(&day, at(23, 59), CATCH_UP, true), None);
    }

    #[test]
    fn today_never_misses_a_row_already_attempted() {
        let plan = plan();
        let mut records = vec![NONE; plan.len()];
        records[1] = UNCONFIRMED;
        let day = DayFacts {
            plan: &plan,
            records: &records,
            last: Some(IN),
            in_doubt: &[],
        };
        assert_eq!(missing_sign(&day, at(14, 11), CATCH_UP, false), None);
    }
}
