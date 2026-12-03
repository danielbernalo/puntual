//! In-memory provider for use-case tests.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{NaiveDate, NaiveDateTime};

use crate::domain::day_status::CalendarDay;
use crate::domain::planner::SignKind;
use crate::domain::schedule::DaySchedule;
use crate::ports::{ProviderError, RegisteredSign, TimeTrackingProvider};

pub struct FakeProvider {
    pub calendar: Vec<CalendarDay>,
    pub schedule: DaySchedule,
    pub signs: Mutex<HashMap<NaiveDate, Vec<RegisteredSign>>>,
    /// Instant used when `sign()` registers a sign.
    pub sign_at: NaiveDateTime,
    /// Simulates Woffu answering 201 without recording the sign.
    pub drop_signs: bool,
    /// Error `sign()` returns after the POST (registered or not, per `drop_signs`):
    /// simulates a timeout or transport failure with an unknown outcome.
    pub sign_error: Option<ProviderError>,
    /// Error every read (calendar, schedule, signs) returns while set.
    pub read_error: Mutex<Option<ProviderError>>,
    /// Makes every read fail with this error once `sign()` has been called.
    pub reads_fail_after_sign: Option<ProviderError>,
    /// How long `sign()` takes, to exercise concurrent callers.
    pub sign_delay: std::time::Duration,
    pub sign_calls: Mutex<u32>,
}

impl FakeProvider {
    pub fn new(calendar: Vec<CalendarDay>, sign_at: NaiveDateTime) -> Self {
        Self {
            calendar,
            schedule: DaySchedule::parse("08:00-14:00 15:00-17:00").unwrap(),
            signs: Mutex::new(HashMap::new()),
            sign_at,
            drop_signs: false,
            sign_error: None,
            read_error: Mutex::new(None),
            reads_fail_after_sign: None,
            sign_delay: std::time::Duration::ZERO,
            sign_calls: Mutex::new(0),
        }
    }

    pub fn with_signs(self, date: NaiveDate, count: usize) -> Self {
        let signs = (0..count)
            .map(|i| RegisteredSign {
                at: date.and_hms_opt(8 + i as u32, 0, 0).unwrap(),
                kind: if i.is_multiple_of(2) {
                    SignKind::In
                } else {
                    SignKind::Out
                },
            })
            .collect();
        self.signs.lock().unwrap().insert(date, signs);
        self
    }

    /// Woffu signs of `date` as `(hour, minute, kind)`.
    pub fn with_registered(self, date: NaiveDate, signs: &[(u32, u32, SignKind)]) -> Self {
        let signs = signs
            .iter()
            .map(|&(h, m, kind)| RegisteredSign {
                at: date.and_hms_opt(h, m, 0).unwrap(),
                kind,
            })
            .collect();
        self.signs.lock().unwrap().insert(date, signs);
        self
    }

    pub fn sign_calls(&self) -> u32 {
        *self.sign_calls.lock().unwrap()
    }

    pub fn fail_reads(&self, error: Option<ProviderError>) {
        *self.read_error.lock().unwrap() = error;
    }

    fn check_read(&self) -> Result<(), ProviderError> {
        match self.read_error.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl TimeTrackingProvider for FakeProvider {
    async fn calendar(
        &self,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<CalendarDay>, ProviderError> {
        self.check_read()?;
        Ok(self
            .calendar
            .iter()
            .filter(|d| d.date >= from && d.date <= to)
            .cloned()
            .collect())
    }

    async fn schedule(&self, _date: NaiveDate) -> Result<DaySchedule, ProviderError> {
        self.check_read()?;
        Ok(self.schedule.clone())
    }

    async fn signs(&self, date: NaiveDate) -> Result<Vec<RegisteredSign>, ProviderError> {
        self.check_read()?;
        Ok(self
            .signs
            .lock()
            .unwrap()
            .get(&date)
            .cloned()
            .unwrap_or_default())
    }

    async fn sign(&self) -> Result<(), ProviderError> {
        *self.sign_calls.lock().unwrap() += 1;
        if !self.sign_delay.is_zero() {
            tokio::time::sleep(self.sign_delay).await;
        }
        if !self.drop_signs {
            let mut all = self.signs.lock().unwrap();
            let day = all.entry(self.sign_at.date()).or_default();
            let kind = match day.last() {
                Some(RegisteredSign {
                    kind: SignKind::In, ..
                }) => SignKind::Out,
                _ => SignKind::In,
            };
            day.push(RegisteredSign {
                at: self.sign_at,
                kind,
            });
        }
        if let Some(error) = &self.reads_fail_after_sign {
            self.fail_reads(Some(error.clone()));
        }
        match &self.sign_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}
