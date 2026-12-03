//! Use cases. They orchestrate the domain through ports and never touch I/O directly.

pub mod day;
pub mod engine;
pub mod missed;
pub mod sign_tick;

#[cfg(test)]
pub(crate) mod fake;

use chrono::Duration;

use crate::domain::planner::JitterWindow;
use crate::domain::schedule::DaySchedule;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanSettings {
    pub window: JitterWindow,
    /// Private per-install seed for the jitter.
    pub seed: u64,
    /// How long after its planned time a sign may still be done automatically.
    pub catch_up: Duration,
    /// Reads after a sign POST to confirm it was registered.
    pub verify_attempts: u32,
    pub verify_delay: std::time::Duration,
    /// Sign every slot (IN/OUT around breaks). Off by default: sign only the
    /// day's entry and exit, as Woffu fills scheduled breaks automatically.
    pub sign_breaks: bool,
}

impl PlanSettings {
    pub fn with_seed(seed: u64) -> Self {
        Self {
            window: JitterWindow::NATURAL,
            seed,
            catch_up: Duration::minutes(10),
            verify_attempts: 4,
            verify_delay: std::time::Duration::from_secs(2),
            sign_breaks: false,
        }
    }
}

impl PlanSettings {
    /// The schedule actually signed, honouring [`PlanSettings::sign_breaks`].
    pub fn effective_schedule(&self, schedule: DaySchedule) -> DaySchedule {
        if self.sign_breaks {
            schedule
        } else {
            schedule.without_breaks()
        }
    }
}
