//! Theoretical work schedule of a single day (e.g. 08:00–14:00 and 15:00–17:00).

use chrono::NaiveTime;

/// A continuous working period, from `start` (sign IN) to `end` (sign OUT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub start: NaiveTime,
    pub end: NaiveTime,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleError {
    #[error("invalid schedule format: {0}")]
    InvalidFormat(String),
    #[error("slot {0:?} ends before it starts")]
    EmptySlot(Slot),
    #[error("slots {0:?} and {1:?} overlap")]
    Overlap(Slot, Slot),
}

/// Sorted, non-overlapping slots. Contiguous slots are merged, because Woffu
/// cannot sign OUT and IN at the same instant.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DaySchedule {
    slots: Vec<Slot>,
}

impl DaySchedule {
    pub fn new(mut slots: Vec<Slot>) -> Result<Self, ScheduleError> {
        if let Some(bad) = slots.iter().find(|s| s.start >= s.end) {
            return Err(ScheduleError::EmptySlot(*bad));
        }
        slots.sort_by_key(|s| s.start);
        let mut merged: Vec<Slot> = Vec::with_capacity(slots.len());
        for slot in slots {
            if let Some(last) = merged.last_mut() {
                if slot.start < last.end {
                    return Err(ScheduleError::Overlap(*last, slot));
                }
                if slot.start == last.end {
                    last.end = slot.end;
                    continue;
                }
            }
            merged.push(slot);
        }
        Ok(Self { slots: merged })
    }

    /// Parses `"08:00-14:00 15:00-17:00"`. Times accept `H:MM`, `HH:MM` and `HH:MM:SS`.
    pub fn parse(text: &str) -> Result<Self, ScheduleError> {
        let slots = text
            .split_whitespace()
            .map(|token| {
                let invalid = || ScheduleError::InvalidFormat(token.to_string());
                let (start, end) = token.split_once('-').ok_or_else(invalid)?;
                Ok(Slot {
                    start: parse_time(start).ok_or_else(invalid)?,
                    end: parse_time(end).ok_or_else(invalid)?,
                })
            })
            .collect::<Result<Vec<_>, ScheduleError>>()?;
        Self::new(slots)
    }

    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// One block from the first start to the last end: sign only entry and exit and
    /// let the provider fill the breaks.
    pub fn without_breaks(&self) -> Self {
        match (self.slots.first(), self.slots.last()) {
            (Some(first), Some(last)) => Self {
                slots: vec![Slot {
                    start: first.start,
                    end: last.end,
                }],
            },
            _ => Self::default(),
        }
    }

    pub fn total_minutes(&self) -> i64 {
        self.slots
            .iter()
            .map(|s| (s.end - s.start).num_minutes())
            .sum()
    }
}

fn parse_time(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text, "%H:%M:%S")
        .or_else(|_| NaiveTime::parse_from_str(text, "%H:%M"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn parses_split_shift_and_totals_eight_hours() {
        let s = DaySchedule::parse("08:00-14:00 15:00-17:00").unwrap();
        assert_eq!(
            s.slots(),
            &[
                Slot {
                    start: t(8, 0),
                    end: t(14, 0)
                },
                Slot {
                    start: t(15, 0),
                    end: t(17, 0)
                }
            ]
        );
        assert_eq!(s.total_minutes(), 480);
    }

    #[test]
    fn accepts_short_hours_and_seconds_and_sorts() {
        let s = DaySchedule::parse("15:00:00-17:00:00  8:00-14:00").unwrap();
        assert_eq!(s.slots()[0].start, t(8, 0));
        assert_eq!(s.slots()[1].end, t(17, 0));
    }

    #[test]
    fn merges_contiguous_slots() {
        let s = DaySchedule::parse("08:00-14:00 14:00-17:00").unwrap();
        assert_eq!(
            s.slots(),
            &[Slot {
                start: t(8, 0),
                end: t(17, 0)
            }]
        );
    }

    #[test]
    fn rejects_overlap_reversed_and_garbage() {
        assert!(matches!(
            DaySchedule::parse("08:00-14:00 13:00-17:00"),
            Err(ScheduleError::Overlap(_, _))
        ));
        assert!(matches!(
            DaySchedule::parse("14:00-08:00"),
            Err(ScheduleError::EmptySlot(_))
        ));
        assert!(matches!(
            DaySchedule::parse("8am to 2pm"),
            Err(ScheduleError::InvalidFormat(_))
        ));
    }

    #[test]
    fn without_breaks_spans_first_start_to_last_end() {
        let s = DaySchedule::parse("08:00-14:00 15:00-17:00")
            .unwrap()
            .without_breaks();
        assert_eq!(
            s.slots(),
            &[Slot {
                start: t(8, 0),
                end: t(17, 0)
            }]
        );
        assert!(DaySchedule::default().without_breaks().is_empty());
    }

    #[test]
    fn empty_text_is_an_empty_schedule() {
        let s = DaySchedule::parse("  ").unwrap();
        assert!(s.is_empty());
        assert_eq!(s.total_minutes(), 0);
    }
}
