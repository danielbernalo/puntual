//! Use cases. They orchestrate the domain through ports and never touch I/O directly.

pub mod missed;
pub mod sign_tick;

#[cfg(test)]
pub(crate) mod fake;

use chrono::Duration;

use crate::domain::planner::JitterWindow;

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
}

impl PlanSettings {
    pub fn with_seed(seed: u64) -> Self {
        Self {
            window: JitterWindow::NATURAL,
            seed,
            catch_up: Duration::minutes(10),
            verify_attempts: 4,
            verify_delay: std::time::Duration::from_secs(2),
        }
    }
}
