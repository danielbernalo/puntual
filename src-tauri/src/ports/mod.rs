//! Interfaces the application needs from the outside world.

use std::future::Future;

use chrono::{NaiveDate, NaiveDateTime};

use crate::domain::day_status::CalendarDay;
use crate::domain::planner::SignKind;
use crate::domain::schedule::DaySchedule;

/// A sign already registered by the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisteredSign {
    pub at: NaiveDateTime,
    pub kind: SignKind,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("session expired or credentials rejected")]
    Unauthorized,
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected response: {0}")]
    Unexpected(String),
}

/// A time-tracking service such as Woffu.
pub trait TimeTrackingProvider: Send + Sync {
    /// Calendar days in `[from, to]`, both inclusive.
    fn calendar(
        &self,
        from: NaiveDate,
        to: NaiveDate,
    ) -> impl Future<Output = Result<Vec<CalendarDay>, ProviderError>> + Send;

    /// Theoretical schedule of `date`.
    fn schedule(
        &self,
        date: NaiveDate,
    ) -> impl Future<Output = Result<DaySchedule, ProviderError>> + Send;

    /// Signs registered on `date`, in chronological order.
    fn signs(
        &self,
        date: NaiveDate,
    ) -> impl Future<Output = Result<Vec<RegisteredSign>, ProviderError>> + Send;

    /// Registers a sign at the current instant. The provider toggles IN/OUT, so
    /// callers must check the state first and must never retry blindly.
    fn sign(&self) -> impl Future<Output = Result<(), ProviderError>> + Send;
}
