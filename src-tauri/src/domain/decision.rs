//! What to do right now, given a day's plan and how many signs Woffu already has.
//!
//! Woffu signs are a toggle (IN, OUT, IN, OUT...), so the number of registered
//! signs tells which planned sign comes next.

use chrono::{Duration, NaiveDateTime};

use super::planner::PlannedSign;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction {
    /// Every planned sign is registered.
    Complete,
    /// Nothing to do until `at`, when plan index `index` is due.
    WaitUntil { at: NaiveDateTime, index: usize },
    /// Plan index `index` is due and still inside the catch-up window: sign now.
    SignNow { index: usize },
    /// These plan indexes passed their catch-up window unsigned (PC off/asleep):
    /// never sign them blindly, ask the user.
    NeedsDecision { indexes: Vec<usize> },
}

/// `signs_done` is the number of signs Woffu has for the day.
pub fn next_action(
    plan: &[PlannedSign],
    signs_done: usize,
    now: NaiveDateTime,
    catch_up: Duration,
) -> NextAction {
    let Some(next) = plan.get(signs_done) else {
        return NextAction::Complete;
    };
    let overdue = missing_signs(plan, signs_done, now, catch_up);
    if !overdue.is_empty() {
        return NextAction::NeedsDecision { indexes: overdue };
    }
    if now >= next.planned {
        NextAction::SignNow { index: signs_done }
    } else {
        NextAction::WaitUntil {
            at: next.planned,
            index: signs_done,
        }
    }
}

/// Plan indexes that should be signed by `now` (plus `grace`) but are not.
/// Used to notify missing signs for today and the previous working day.
pub fn missing_signs(
    plan: &[PlannedSign],
    signs_done: usize,
    now: NaiveDateTime,
    grace: Duration,
) -> Vec<usize> {
    plan.iter()
        .enumerate()
        .skip(signs_done)
        .take_while(|(_, sign)| sign.planned + grace < now)
        .map(|(index, _)| index)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::planner::{JitterWindow, plan_day};
    use crate::domain::schedule::DaySchedule;
    use chrono::NaiveDate;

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

    #[test]
    fn waits_for_first_sign_before_it_is_due() {
        assert_eq!(
            next_action(&plan(), 0, at(7, 30), CATCH_UP),
            NextAction::WaitUntil {
                at: at(8, 0),
                index: 0
            }
        );
    }

    #[test]
    fn signs_when_due_and_inside_catch_up_window() {
        assert_eq!(
            next_action(&plan(), 0, at(8, 0), CATCH_UP),
            NextAction::SignNow { index: 0 }
        );
        assert_eq!(
            next_action(&plan(), 0, at(8, 10), CATCH_UP),
            NextAction::SignNow { index: 0 }
        );
    }

    #[test]
    fn asks_user_when_catch_up_window_passed() {
        // PC woke up at 09:30 with nothing signed.
        assert_eq!(
            next_action(&plan(), 0, at(9, 30), CATCH_UP),
            NextAction::NeedsDecision { indexes: vec![0] }
        );
        // Woke up at 16:00: IN 08:00, OUT 14:00 and IN 15:00 all missed.
        assert_eq!(
            next_action(&plan(), 0, at(16, 0), CATCH_UP),
            NextAction::NeedsDecision {
                indexes: vec![0, 1, 2]
            }
        );
    }

    #[test]
    fn continues_with_next_sign_after_some_are_done() {
        assert_eq!(
            next_action(&plan(), 2, at(14, 30), CATCH_UP),
            NextAction::WaitUntil {
                at: at(15, 0),
                index: 2
            }
        );
        assert_eq!(
            next_action(&plan(), 3, at(17, 5), CATCH_UP),
            NextAction::SignNow { index: 3 }
        );
    }

    #[test]
    fn complete_when_all_signed_or_more() {
        assert_eq!(
            next_action(&plan(), 4, at(18, 0), CATCH_UP),
            NextAction::Complete
        );
        assert_eq!(
            next_action(&plan(), 6, at(18, 0), CATCH_UP),
            NextAction::Complete
        );
        assert_eq!(
            next_action(&[], 0, at(9, 0), CATCH_UP),
            NextAction::Complete
        );
    }

    #[test]
    fn missing_signs_for_today_and_yesterday() {
        assert_eq!(
            missing_signs(&plan(), 1, at(14, 5), CATCH_UP),
            Vec::<usize>::new()
        );
        assert_eq!(missing_signs(&plan(), 1, at(14, 11), CATCH_UP), vec![1]);
        // Yesterday, evaluated at end of day: last OUT missing.
        assert_eq!(missing_signs(&plan(), 3, at(23, 59), CATCH_UP), vec![3]);
        assert!(missing_signs(&plan(), 4, at(23, 59), CATCH_UP).is_empty());
    }
}
