//! Turns a theoretical schedule into planned sign instants with human-like jitter.
//!
//! The offset of every sign is derived deterministically from a private per-install
//! seed and the date, so restarting the app (or running it on two machines with the
//! same seed) always yields the same plan. Idea credited to `woffux` (MIT).

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};

use super::schedule::DaySchedule;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignKind {
    In,
    Out,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PlannedSign {
    pub kind: SignKind,
    pub theoretical: NaiveDateTime,
    pub planned: NaiveDateTime,
}

pub const MAX_WINDOW_MINUTES: u32 = 30;

/// How far (in minutes) a sign may move from its theoretical time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JitterWindow {
    pub in_early: u32,
    pub in_late: u32,
    pub out_early: u32,
    pub out_late: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JitterError {
    #[error("jitter windows are limited to {MAX_WINDOW_MINUTES} minutes")]
    TooWide,
    #[error("OUT may be late at least as much as IN, so worked time never shrinks")]
    OutLateBelowInLate,
}

impl JitterWindow {
    /// IN 6 min early to 1 late, OUT up to 8 late.
    pub const NATURAL: Self = Self {
        in_early: 6,
        in_late: 1,
        out_early: 0,
        out_late: 8,
    };
    pub const EXACT: Self = Self {
        in_early: 0,
        in_late: 0,
        out_early: 0,
        out_late: 0,
    };

    pub fn new(
        in_early: u32,
        in_late: u32,
        out_early: u32,
        out_late: u32,
    ) -> Result<Self, JitterError> {
        if [in_early, in_late, out_early, out_late]
            .iter()
            .any(|m| *m > MAX_WINDOW_MINUTES)
        {
            return Err(JitterError::TooWide);
        }
        if out_late < in_late {
            return Err(JitterError::OutLateBelowInLate);
        }
        Ok(Self {
            in_early,
            in_late,
            out_early,
            out_late,
        })
    }
}

/// Plans every IN/OUT of `date`. Guarantees: plans are strictly increasing, and each
/// planned block lasts at least as long as its theoretical slot.
pub fn plan_day(
    date: NaiveDate,
    schedule: &DaySchedule,
    window: JitterWindow,
    seed: u64,
) -> Vec<PlannedSign> {
    let mut plan = Vec::with_capacity(schedule.slots().len() * 2);
    let mut previous_out: Option<NaiveDateTime> = None;

    for (index, slot) in schedule.slots().iter().enumerate() {
        let index = index as u64;
        let theoretical_in = date.and_time(slot.start);
        let theoretical_out = date.and_time(slot.end);

        let mut in_offset = pick_offset(seed, date, index, 0, window.in_early, window.in_late);
        if let Some(previous) = previous_out {
            // Keep strict ordering after a short break.
            let earliest = previous + Duration::minutes(1);
            if theoretical_in + in_offset < earliest {
                in_offset = earliest - theoretical_in;
            }
        }
        // OUT moves at least as much as IN, so the block never shrinks.
        let out_offset =
            pick_offset(seed, date, index, 1, window.out_early, window.out_late).max(in_offset);

        let planned_out = theoretical_out + out_offset;
        plan.push(PlannedSign {
            kind: SignKind::In,
            theoretical: theoretical_in,
            planned: theoretical_in + in_offset,
        });
        plan.push(PlannedSign {
            kind: SignKind::Out,
            theoretical: theoretical_out,
            planned: planned_out,
        });
        previous_out = Some(planned_out);
    }
    plan
}

/// Offset in `[-early, +late]` minutes, at second granularity, clustered around the
/// middle (mean of two uniforms → triangular distribution).
fn pick_offset(
    seed: u64,
    date: NaiveDate,
    slot: u64,
    kind: u64,
    early: u32,
    late: u32,
) -> Duration {
    let low = -(i64::from(early) * 60);
    let high = i64::from(late) * 60;
    let key = seed ^ splitmix64(date.num_days_from_ce() as u64) ^ splitmix64((slot << 8) | kind);
    let first = unit(splitmix64(key));
    let second = unit(splitmix64(key ^ 0xA5A5_A5A5_A5A5_A5A5));
    let t = (first + second) / 2.0;
    Duration::seconds(low + ((high - low) as f64 * t).round() as i64)
}

fn unit(bits: u64) -> f64 {
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

fn splitmix64(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: u64 = 0x5EED_1234_ABCD;

    fn split_shift() -> DaySchedule {
        DaySchedule::parse("08:00-14:00 15:00-17:00").unwrap()
    }

    fn day(n: i64) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 1, 1).unwrap() + Duration::days(n)
    }

    fn offset_secs(p: &PlannedSign) -> i64 {
        (p.planned - p.theoretical).num_seconds()
    }

    #[test]
    fn exact_window_plans_theoretical_times_in_order() {
        let plan = plan_day(day(0), &split_shift(), JitterWindow::EXACT, SEED);
        let kinds: Vec<_> = plan.iter().map(|p| p.kind).collect();
        assert_eq!(
            kinds,
            [SignKind::In, SignKind::Out, SignKind::In, SignKind::Out]
        );
        let times: Vec<_> = plan
            .iter()
            .map(|p| p.planned.format("%H:%M:%S").to_string())
            .collect();
        assert_eq!(times, ["08:00:00", "14:00:00", "15:00:00", "17:00:00"]);
        assert!(plan.iter().all(|p| p.planned == p.theoretical));
    }

    #[test]
    fn plan_is_deterministic_per_seed_and_date() {
        let w = JitterWindow::NATURAL;
        assert_eq!(
            plan_day(day(3), &split_shift(), w, SEED),
            plan_day(day(3), &split_shift(), w, SEED)
        );
        let differs_by_date = (1..10).any(|n| {
            plan_day(day(n), &split_shift(), w, SEED)[0].planned.time()
                != plan_day(day(0), &split_shift(), w, SEED)[0].planned.time()
        });
        assert!(differs_by_date);
        assert_ne!(
            plan_day(day(3), &split_shift(), w, SEED),
            plan_day(day(3), &split_shift(), w, SEED + 1)
        );
    }

    #[test]
    fn offsets_stay_inside_window_and_blocks_never_shrink() {
        let w = JitterWindow::NATURAL;
        for n in 0..400 {
            let plan = plan_day(day(n), &split_shift(), w, SEED);
            for pair in plan.chunks(2) {
                let (sign_in, sign_out) = (&pair[0], &pair[1]);
                assert!(
                    (-360..=60).contains(&offset_secs(sign_in)),
                    "IN {sign_in:?}"
                );
                assert!(
                    (0..=480).contains(&offset_secs(sign_out)),
                    "OUT {sign_out:?}"
                );
                let planned = sign_out.planned - sign_in.planned;
                let theoretical = sign_out.theoretical - sign_in.theoretical;
                assert!(
                    planned >= theoretical,
                    "block shrank on {:?}",
                    sign_in.planned.date()
                );
            }
            assert!(plan.windows(2).all(|w| w[0].planned < w[1].planned));
        }
    }

    #[test]
    fn distribution_is_centered_and_spread() {
        let offsets: Vec<i64> = (0..2000)
            .map(|n| offset_secs(&plan_day(day(n), &split_shift(), JitterWindow::NATURAL, SEED)[0]))
            .collect();
        let mean = offsets.iter().sum::<i64>() as f64 / offsets.len() as f64;
        assert!((mean - (-150.0)).abs() < 30.0, "mean {mean}");
        let near_edges = offsets.iter().filter(|o| **o < -330 || **o > 30).count();
        assert!(
            near_edges < 200,
            "too many samples near the edges: {near_edges}"
        );
        assert!(offsets.iter().min() != offsets.iter().max());
    }

    #[test]
    fn short_gap_keeps_signs_strictly_ordered() {
        let s = DaySchedule::parse("08:00-12:00 12:02-17:00").unwrap();
        let w = JitterWindow::new(10, 0, 0, 10).unwrap();
        for n in 0..200 {
            let plan = plan_day(day(n), &s, w, SEED);
            assert!(
                plan.windows(2).all(|p| p[0].planned < p[1].planned),
                "{plan:?}"
            );
            let second_block = plan[3].planned - plan[2].planned;
            assert!(second_block >= Duration::minutes(4 * 60 + 58));
        }
    }

    #[test]
    fn empty_schedule_has_no_signs() {
        assert!(plan_day(day(0), &DaySchedule::default(), JitterWindow::NATURAL, SEED).is_empty());
    }

    #[test]
    fn window_validation() {
        assert_eq!(JitterWindow::new(31, 0, 0, 0), Err(JitterError::TooWide));
        assert_eq!(
            JitterWindow::new(5, 5, 0, 2),
            Err(JitterError::OutLateBelowInLate)
        );
        assert_eq!(JitterWindow::new(6, 1, 0, 8), Ok(JitterWindow::NATURAL));
    }
}
