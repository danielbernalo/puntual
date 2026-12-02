//! Decides whether a calendar day is a working day.

use chrono::NaiveDate;

/// Provider-neutral view of one calendar day (mapped from Woffu `calendar-events`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CalendarDay {
    pub date: NaiveDate,
    pub is_weekend: bool,
    pub has_holiday: bool,
    pub holiday_names: Vec<String>,
    pub has_event: bool,
    pub event_names: Vec<String>,
    /// Approved absences for the day (vacations, sick leave, ...), by name.
    pub absence_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DayStatus {
    Working,
    Weekend,
    Holiday(Vec<String>),
    Vacation(Vec<String>),
    Absence(Vec<String>),
    CompanyEvent(Vec<String>),
    /// No calendar data: treated as non-working so we never sign by mistake.
    Unknown,
}

impl DayStatus {
    /// Priority: holiday > absence/vacation > company event > weekend > working.
    pub fn classify(day: Option<&CalendarDay>) -> Self {
        let Some(day) = day else {
            return Self::Unknown;
        };
        if day.has_holiday {
            return Self::Holiday(day.holiday_names.clone());
        }
        if !day.absence_names.is_empty() {
            let names = day.absence_names.clone();
            return if names.iter().any(|n| is_vacation(n)) {
                Self::Vacation(names)
            } else {
                Self::Absence(names)
            };
        }
        if day.has_event {
            return Self::CompanyEvent(day.event_names.clone());
        }
        if day.is_weekend {
            return Self::Weekend;
        }
        Self::Working
    }

    pub fn is_working(&self) -> bool {
        matches!(self, Self::Working)
    }
}

/// Woffu names absences per company; vacations are recognised by name.
fn is_vacation(name: &str) -> bool {
    let name = name.to_lowercase();
    ["vacacion", "vacation", "vacança", "vacanc"]
        .iter()
        .any(|k| name.contains(k))
}

/// Latest working day strictly before `before`, looking only at the given days.
pub fn previous_working_day(days: &[CalendarDay], before: NaiveDate) -> Option<NaiveDate> {
    days.iter()
        .filter(|d| d.date < before && DayStatus::classify(Some(d)).is_working())
        .map(|d| d.date)
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn working(day: u32) -> CalendarDay {
        CalendarDay {
            date: d(day),
            ..Default::default()
        }
    }

    #[test]
    fn plain_weekday_is_working() {
        let s = DayStatus::classify(Some(&working(2)));
        assert_eq!(s, DayStatus::Working);
        assert!(s.is_working());
    }

    #[test]
    fn weekend_holiday_vacation_absence_event_are_not_working() {
        let weekend = CalendarDay {
            is_weekend: true,
            ..working(5)
        };
        let holiday = CalendarDay {
            has_holiday: true,
            holiday_names: vec!["Inmaculada Concepción".into()],
            ..working(8)
        };
        let vacation = CalendarDay {
            absence_names: vec!["Vacaciones".into()],
            ..working(9)
        };
        let sick = CalendarDay {
            absence_names: vec!["Baja médica".into()],
            ..working(10)
        };
        let event = CalendarDay {
            has_event: true,
            event_names: vec!["Cierre de oficina".into()],
            ..working(11)
        };

        assert_eq!(DayStatus::classify(Some(&weekend)), DayStatus::Weekend);
        assert_eq!(
            DayStatus::classify(Some(&holiday)),
            DayStatus::Holiday(vec!["Inmaculada Concepción".into()])
        );
        assert_eq!(
            DayStatus::classify(Some(&vacation)),
            DayStatus::Vacation(vec!["Vacaciones".into()])
        );
        assert_eq!(
            DayStatus::classify(Some(&sick)),
            DayStatus::Absence(vec!["Baja médica".into()])
        );
        assert_eq!(
            DayStatus::classify(Some(&event)),
            DayStatus::CompanyEvent(vec!["Cierre de oficina".into()])
        );
        for day in [weekend, holiday, vacation, sick, event] {
            assert!(!DayStatus::classify(Some(&day)).is_working());
        }
    }

    #[test]
    fn holiday_wins_over_weekend() {
        let both = CalendarDay {
            is_weekend: true,
            has_holiday: true,
            holiday_names: vec!["Navidad".into()],
            ..working(25)
        };
        assert_eq!(
            DayStatus::classify(Some(&both)),
            DayStatus::Holiday(vec!["Navidad".into()])
        );
    }

    #[test]
    fn missing_day_is_unknown_and_not_working() {
        let s = DayStatus::classify(None);
        assert_eq!(s, DayStatus::Unknown);
        assert!(!s.is_working());
    }

    #[test]
    fn previous_working_day_skips_weekend_and_holidays() {
        // Mon 7 after weekend 5-6 and holiday Fri 4 → previous working day is Thu 3.
        let days = vec![
            working(3),
            CalendarDay {
                has_holiday: true,
                ..working(4)
            },
            CalendarDay {
                is_weekend: true,
                ..working(5)
            },
            CalendarDay {
                is_weekend: true,
                ..working(6)
            },
            working(7),
        ];
        assert_eq!(previous_working_day(&days, d(7)), Some(d(3)));
        assert_eq!(previous_working_day(&days, d(3)), None);
    }
}
