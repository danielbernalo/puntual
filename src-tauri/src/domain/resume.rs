//! Detects a sleep/resume or a wall-clock change between two scheduler ticks.
//!
//! The scheduler reads the wall clock and a monotonic clock on every tick. On
//! some platforms the monotonic clock pauses while the machine sleeps, so after
//! a resume the wall clock has moved much further than the monotonic one. On
//! others the monotonic clock keeps running, so the monotonic gap itself is
//! long. Either way the scheduler should run a cycle right away.

use chrono::{Duration, NaiveDateTime};

/// One reading of both clocks. `monotonic` is the time elapsed since an
/// arbitrary fixed origin (for example the process start).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockReading {
    pub wall: NaiveDateTime,
    pub monotonic: std::time::Duration,
}

/// Limits beyond which two readings are no longer "one tick apart".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResumeLimits {
    /// Largest accepted difference between wall and monotonic elapsed time.
    pub drift: Duration,
    /// Largest accepted monotonic gap between two ticks.
    pub gap: std::time::Duration,
}

impl ResumeLimits {
    /// For a scheduler that ticks once a minute.
    pub const PER_MINUTE: Self = Self {
        drift: Duration::minutes(2),
        gap: std::time::Duration::from_secs(3 * 60),
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resume {
    /// The wall clock moved more (or less) than the monotonic clock: the
    /// machine slept with a paused monotonic clock, or the clock was changed.
    WallJump { drift: Duration },
    /// Far more time passed between ticks than expected: the machine slept
    /// with a running monotonic clock, or the process was suspended.
    LongGap { elapsed: std::time::Duration },
}

/// Compares two consecutive readings. `None` means a normal tick.
pub fn detect_resume(
    previous: ClockReading,
    current: ClockReading,
    limits: ResumeLimits,
) -> Option<Resume> {
    let monotonic = current.monotonic.saturating_sub(previous.monotonic);
    let wall = current.wall - previous.wall;
    // A monotonic gap too large for chrono is certainly a resume.
    let Ok(monotonic_chrono) = Duration::from_std(monotonic) else {
        return Some(Resume::LongGap { elapsed: monotonic });
    };
    let drift = wall - monotonic_chrono;
    if drift.abs() > limits.drift {
        Some(Resume::WallJump { drift })
    } else if monotonic > limits.gap {
        Some(Resume::LongGap { elapsed: monotonic })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn wall(h: u32, m: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 2)
            .unwrap()
            .and_hms_opt(h, m, s)
            .unwrap()
    }

    fn reading(wall: NaiveDateTime, monotonic_secs: u64) -> ClockReading {
        ClockReading {
            wall,
            monotonic: std::time::Duration::from_secs(monotonic_secs),
        }
    }

    fn detect(previous: ClockReading, current: ClockReading) -> Option<Resume> {
        detect_resume(previous, current, ResumeLimits::PER_MINUTE)
    }

    #[test]
    fn a_regular_tick_is_not_a_resume() {
        let before = reading(wall(8, 0, 0), 1_000);
        assert_eq!(detect(before, reading(wall(8, 1, 0), 1_060)), None);
        // A late tick and a little drift stay under the limits.
        assert_eq!(detect(before, reading(wall(8, 2, 30), 1_150)), None);
    }

    #[test]
    fn wall_clock_ahead_of_a_paused_monotonic_clock_is_a_wall_jump() {
        // Slept 08:00 → 09:30 while the monotonic clock paused (Linux, macOS).
        let before = reading(wall(8, 0, 0), 1_000);
        assert_eq!(
            detect(before, reading(wall(9, 30, 0), 1_060)),
            Some(Resume::WallJump {
                drift: Duration::minutes(89)
            })
        );
    }

    #[test]
    fn wall_clock_moved_back_is_a_wall_jump() {
        let before = reading(wall(9, 0, 0), 1_000);
        assert_eq!(
            detect(before, reading(wall(8, 1, 0), 1_060)),
            Some(Resume::WallJump {
                drift: Duration::minutes(-60)
            })
        );
    }

    #[test]
    fn long_monotonic_gap_is_a_resume_even_without_drift() {
        // Slept 90 minutes with a running monotonic clock (Windows).
        let before = reading(wall(8, 0, 0), 1_000);
        assert_eq!(
            detect(before, reading(wall(9, 30, 0), 1_000 + 90 * 60)),
            Some(Resume::LongGap {
                elapsed: std::time::Duration::from_secs(90 * 60)
            })
        );
    }

    #[test]
    fn monotonic_clock_going_backwards_is_treated_as_no_elapsed_time() {
        let before = reading(wall(8, 0, 0), 1_000);
        assert_eq!(
            detect(before, reading(wall(8, 10, 0), 900)),
            Some(Resume::WallJump {
                drift: Duration::minutes(10)
            })
        );
    }
}
