//! The background scheduler (spec S11): one engine cycle at startup and at
//! every minute boundary, plus an immediate cycle after a sleep/resume, a
//! sign-in or logout, or a settings change. Missed signs are checked at
//! startup, hourly and after a resume.
//!
//! The wait between minutes is cut into short polls so a resume is noticed
//! within seconds: on some platforms the timer clock stops while the machine
//! sleeps, so a single long sleep would wake up late.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{NaiveDateTime, Timelike};
use tauri::AppHandle;

use super::Desktop;
use super::session::{self, KEYCHAIN_UNAVAILABLE_MESSAGE, KeychainAlert, ProviderLoad};
use crate::application::engine::{
    CycleReport, Engine, ErrorKind, MissedReport, NOTIFICATION_TITLE,
};
use crate::domain::resume::{ClockReading, Resume, ResumeLimits, detect_resume};
use crate::ports::{Notifier, StateStore, TimeTrackingProvider};

/// Longest single sleep while waiting for the next minute.
pub const POLL: Duration = Duration::from_secs(5);

/// How often missed signs are checked when nothing else asks for it.
pub const MISSED_EVERY: Duration = Duration::from_secs(60 * 60);

/// Why the scheduler woke up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    Startup,
    /// A new minute started.
    Minute,
    /// The machine resumed from sleep or the wall clock jumped.
    Resumed,
    /// Sign-in, logout, a settings change or another explicit request.
    Requested,
}

/// The start of the minute after `now`.
pub fn next_minute(now: NaiveDateTime) -> NaiveDateTime {
    let start = now
        .with_second(0)
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(now);
    start + chrono::Duration::minutes(1)
}

/// How long to sleep before looking at the clocks again while waiting for
/// `target`: never more than [`POLL`], and zero once `target` has passed.
pub fn poll_delay(now: NaiveDateTime, target: NaiveDateTime) -> Duration {
    (target - now).to_std().unwrap_or(Duration::ZERO).min(POLL)
}

/// Compares consecutive clock readings to spot a sleep/resume.
#[derive(Debug, Clone, Copy)]
pub struct ResumeWatch {
    previous: ClockReading,
}

impl ResumeWatch {
    pub fn new(reading: ClockReading) -> Self {
        Self { previous: reading }
    }

    /// The resume between the previous reading and `reading`, if any.
    pub fn observe(&mut self, reading: ClockReading) -> Option<Resume> {
        let resume = detect_resume(self.previous, reading, ResumeLimits::PER_MINUTE);
        self.previous = reading;
        resume
    }

    /// Starts over from `reading`, so time spent working (a slow cycle) is
    /// not taken for a sleep.
    pub fn rebase(&mut self, reading: ClockReading) {
        self.previous = reading;
    }
}

/// When the next missed-sign check is due.
#[derive(Debug, Clone, Copy, Default)]
pub struct MissedTimer {
    last_success: Option<Duration>,
}

impl MissedTimer {
    /// Due after a resume, when no check has succeeded yet, or an hour after
    /// the last successful one. `monotonic` is the scheduler's clock.
    pub fn due(&self, wake: Wake, monotonic: Duration) -> bool {
        match self.last_success {
            None => true,
            Some(_) if wake == Wake::Resumed => true,
            Some(last) => monotonic.saturating_sub(last) >= MISSED_EVERY,
        }
    }

    pub fn succeeded(&mut self, monotonic: Duration) {
        self.last_success = Some(monotonic);
    }
}

/// What one scheduler step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepReport {
    pub cycle: CycleReport,
    /// `None` when no missed-sign check was due.
    pub missed: Option<Result<MissedReport, ErrorKind>>,
}

/// One scheduler step: the cycle first, so a sign skipped while asleep is
/// raised as a catch-up decision rather than a plain missing sign, then the
/// missed-sign check when due. The time is read from `clock` when each part
/// runs, never before a wait (for the keychain, the signing lock or Woffu).
pub async fn step<S: StateStore, N: Notifier, P: TimeTrackingProvider>(
    engine: &Engine<S, N>,
    provider: &P,
    clock: impl Fn() -> NaiveDateTime,
    check_missed: bool,
) -> StepReport {
    let cycle = engine.cycle_with(provider, &clock).await;
    let missed = if check_missed {
        Some(engine.check_missed(provider, clock()).await)
    } else {
        None
    };
    StepReport { cycle, missed }
}

/// Starts the scheduler on Tauri's async runtime.
pub fn spawn(app: AppHandle, desktop: Arc<Desktop>) {
    tauri::async_runtime::spawn(run(app, desktop));
}

/// Both clocks, the monotonic one counted from the scheduler start.
struct Clock {
    origin: Instant,
}

impl Clock {
    fn read(&self) -> ClockReading {
        ClockReading {
            wall: super::now(),
            monotonic: self.origin.elapsed(),
        }
    }
}

async fn run(app: AppHandle, desktop: Arc<Desktop>) {
    let clock = Clock {
        origin: Instant::now(),
    };
    let mut watch = ResumeWatch::new(clock.read());
    let mut missed = MissedTimer::default();
    let mut keychain = KeychainAlert::default();
    let mut wake = Wake::Startup;
    loop {
        // The keychain may wait on a prompt: read the clocks only after it.
        let load = session::load_provider().await;
        desktop.set_session(load.state());
        if keychain.observe(load.state())
            && let Err(error) = desktop
                .engine
                .notifier()
                .notify(NOTIFICATION_TITLE, KEYCHAIN_UNAVAILABLE_MESSAGE)
        {
            eprintln!("puntual: {error}");
        }
        if let ProviderLoad::Ready(provider) = load {
            let monotonic = clock.read().monotonic;
            let check_missed = missed.due(wake, monotonic);
            let report = step(&desktop.engine, &provider, super::now, check_missed).await;
            if matches!(report.missed, Some(Ok(_))) {
                missed.succeeded(monotonic);
            }
            log(&report);
        }
        super::status_changed(&app, &desktop);
        watch.rebase(clock.read());
        wake = wait(|| clock.read(), &desktop.wake, &mut watch).await;
    }
}

/// Sleeps until the next minute, a resume or a wake-up request. `read`
/// gives both clocks; `wake` carries the requests.
pub async fn wait(
    read: impl Fn() -> ClockReading,
    wake: &tokio::sync::Notify,
    watch: &mut ResumeWatch,
) -> Wake {
    let target = next_minute(read().wall);
    loop {
        let reading = read();
        if watch.observe(reading).is_some() {
            return Wake::Resumed;
        }
        if reading.wall >= target {
            return Wake::Minute;
        }
        tokio::select! {
            () = tokio::time::sleep(poll_delay(reading.wall, target)) => {}
            () = wake.notified() => return Wake::Requested,
        }
    }
}

/// Provider errors carry no token (the Woffu client keeps it out of errors).
fn log(report: &StepReport) {
    if let CycleReport::Failed(error) = &report.cycle {
        eprintln!("puntual: scheduler cycle failed: {error}");
    }
    if let Some(Err(kind)) = &report.missed {
        eprintln!("puntual: missed-sign check failed: {kind:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::engine::EngineOptions;
    use crate::application::fake::FakeProvider;
    use crate::domain::day_status::CalendarDay;
    use crate::domain::planner::JitterWindow;
    use crate::domain::state::AppState;
    use crate::ports::{MemoryStateStore, ProviderError, RecordingNotifier};
    use chrono::NaiveDate;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn at(day: u32, h: u32, m: u32, s: u32) -> NaiveDateTime {
        d(day).and_hms_opt(h, m, s).unwrap()
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn next_minute_is_the_start_of_the_following_minute() {
        assert_eq!(next_minute(at(2, 8, 0, 0)), at(2, 8, 1, 0));
        assert_eq!(next_minute(at(2, 8, 0, 59)), at(2, 8, 1, 0));
        let almost = at(2, 8, 0, 59) + chrono::Duration::milliseconds(999);
        assert_eq!(next_minute(almost), at(2, 8, 1, 0));
        assert_eq!(next_minute(at(2, 23, 59, 30)), at(3, 0, 0, 0));
    }

    #[test]
    fn poll_delay_is_capped_and_never_negative() {
        let target = at(2, 8, 1, 0);
        assert_eq!(poll_delay(at(2, 8, 0, 0), target), POLL);
        assert_eq!(poll_delay(at(2, 8, 0, 57), target), secs(3));
        let close = target - chrono::Duration::milliseconds(250);
        assert_eq!(poll_delay(close, target), Duration::from_millis(250));
        assert_eq!(poll_delay(target, target), Duration::ZERO);
        assert_eq!(poll_delay(at(2, 8, 2, 0), target), Duration::ZERO);
    }

    fn reading(wall: NaiveDateTime, monotonic: u64) -> ClockReading {
        ClockReading {
            wall,
            monotonic: secs(monotonic),
        }
    }

    #[test]
    fn resume_watch_ignores_normal_polls_and_spots_a_sleep() {
        let mut watch = ResumeWatch::new(reading(at(2, 8, 0, 0), 100));
        assert_eq!(watch.observe(reading(at(2, 8, 0, 5), 105)), None);
        assert_eq!(watch.observe(reading(at(2, 8, 0, 10), 110)), None);
        // Monotonic clock paused during a 40-minute sleep.
        let resumed = watch.observe(reading(at(2, 8, 40, 15), 115));
        assert!(
            matches!(resumed, Some(Resume::WallJump { .. })),
            "{resumed:?}"
        );
        // The next poll compares against the reading after the resume.
        assert_eq!(watch.observe(reading(at(2, 8, 40, 20), 120)), None);
        // Monotonic clock kept running during the sleep.
        let resumed = watch.observe(reading(at(2, 9, 40, 20), 3720));
        assert!(
            matches!(resumed, Some(Resume::LongGap { .. })),
            "{resumed:?}"
        );
    }

    #[test]
    fn resume_watch_rebase_hides_time_spent_in_a_slow_cycle() {
        let mut watch = ResumeWatch::new(reading(at(2, 8, 0, 0), 100));
        watch.rebase(reading(at(2, 8, 5, 0), 400));
        assert_eq!(watch.observe(reading(at(2, 8, 5, 5), 405)), None);
    }

    #[test]
    fn missed_check_runs_at_startup_hourly_and_after_a_resume() {
        let mut timer = MissedTimer::default();
        assert!(timer.due(Wake::Startup, secs(0)));
        assert!(timer.due(Wake::Minute, secs(60)), "never succeeded yet");
        timer.succeeded(secs(60));
        assert!(!timer.due(Wake::Minute, secs(120)));
        assert!(!timer.due(Wake::Requested, secs(120)));
        assert!(timer.due(Wake::Resumed, secs(120)));
        assert!(!timer.due(Wake::Minute, secs(60 + 3599)));
        assert!(timer.due(Wake::Minute, secs(60 + 3600)));
    }

    /// Both clocks on tokio's (paused) time, the wall clock starting at
    /// `start` and moved by `jump` on top.
    struct TestClock {
        origin: tokio::time::Instant,
        start: NaiveDateTime,
        jump: std::sync::Mutex<chrono::Duration>,
    }

    impl TestClock {
        fn new(start: NaiveDateTime) -> Self {
            Self {
                origin: tokio::time::Instant::now(),
                start,
                jump: std::sync::Mutex::new(chrono::Duration::zero()),
            }
        }

        fn read(&self) -> ClockReading {
            let monotonic = self.origin.elapsed();
            let wall = self.start
                + chrono::Duration::from_std(monotonic).unwrap()
                + *self.jump.lock().unwrap();
            ClockReading { wall, monotonic }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn wait_returns_at_the_next_minute() {
        let clock = TestClock::new(at(2, 8, 0, 30));
        let mut watch = ResumeWatch::new(clock.read());
        let wake = tokio::sync::Notify::new();
        let woke = wait(|| clock.read(), &wake, &mut watch).await;
        assert_eq!(woke, Wake::Minute);
        assert_eq!(clock.read().wall, at(2, 8, 1, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn wait_returns_early_on_a_request_even_one_made_before_waiting() {
        let clock = TestClock::new(at(2, 8, 0, 0));
        let mut watch = ResumeWatch::new(clock.read());
        let wake = tokio::sync::Notify::new();
        // Asked while a cycle was running: kept and served right after.
        wake.notify_one();
        assert_eq!(
            wait(|| clock.read(), &wake, &mut watch).await,
            Wake::Requested
        );
        assert_eq!(clock.read().wall, at(2, 8, 0, 0));

        let request = async {
            tokio::time::sleep(secs(12)).await;
            wake.notify_one();
        };
        let (woke, ()) = tokio::join!(wait(|| clock.read(), &wake, &mut watch), request);
        assert_eq!(woke, Wake::Requested);
        assert_eq!(clock.read().wall, at(2, 8, 0, 12));
    }

    #[tokio::test(start_paused = true)]
    async fn wait_notices_a_resume_within_one_poll() {
        let clock = TestClock::new(at(2, 8, 0, 0));
        let mut watch = ResumeWatch::new(clock.read());
        let wake = tokio::sync::Notify::new();
        let sleep = async {
            tokio::time::sleep(secs(7)).await;
            // The wall clock jumped 40 minutes while the timers stood still.
            *clock.jump.lock().unwrap() = chrono::Duration::minutes(40);
        };
        let (woke, ()) = tokio::join!(wait(|| clock.read(), &wake, &mut watch), sleep);
        assert_eq!(woke, Wake::Resumed);
        assert!(clock.read().monotonic <= secs(7) + POLL);
    }

    type TestEngine = Engine<MemoryStateStore, RecordingNotifier>;

    fn engine(dry_run: bool) -> TestEngine {
        let mut state = AppState::new(7);
        state.settings.window = JitterWindow::EXACT;
        state.settings.dry_run = dry_run;
        let (engine, error) = Engine::load(
            MemoryStateStore::with_state(state),
            RecordingNotifier::default(),
            EngineOptions {
                verify_attempts: 2,
                verify_delay: Duration::ZERO,
            },
        );
        assert_eq!(error, None);
        engine
    }

    /// Tuesday 1 and Wednesday 2 December 2026 are working days.
    fn provider(now: NaiveDateTime) -> FakeProvider {
        let days = (1..=2)
            .map(|day| CalendarDay {
                date: d(day),
                ..Default::default()
            })
            .collect();
        FakeProvider::new(days, now)
    }

    #[tokio::test]
    async fn step_runs_the_cycle_and_the_missed_check_when_due() {
        let engine = engine(false);
        let now = at(2, 9, 0, 0);
        // Yesterday has no signs; today the entry was signed by hand.
        let provider = provider(now).with_signs(d(2), 1);

        let report = step(&engine, &provider, || now, true).await;

        assert_eq!(
            report.cycle,
            CycleReport::Waiting {
                at: at(2, 17, 0, 0),
                kind: crate::domain::planner::SignKind::Out,
            }
        );
        let missed = report.missed.expect("check was due").expect("check ran");
        assert_eq!(
            missed.raised,
            vec!["2026-12-01T08:00-in", "2026-12-01T17:00-out"]
        );
        assert_eq!(provider.sign_calls(), 0);
        let pending: Vec<_> = engine
            .store()
            .saved()
            .unwrap()
            .pending
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(pending, vec!["2026-12-01T08:00-in", "2026-12-01T17:00-out"]);
        assert_eq!(engine.notifier().sent().len(), 2);
    }

    #[tokio::test]
    async fn step_skips_the_missed_check_when_not_due() {
        let engine = engine(false);
        let now = at(2, 9, 0, 0);
        let provider = provider(now).with_signs(d(2), 1);

        let report = step(&engine, &provider, || now, false).await;

        assert_eq!(report.missed, None);
        assert!(engine.notifier().sent().is_empty());
        assert!(engine.store().saved().unwrap().pending.is_empty());
    }

    #[tokio::test]
    async fn step_after_a_sleep_raises_a_catch_up_before_a_missed_sign() {
        let engine = engine(false);
        // Woke at 08:30: today's 08:00 entry is past its catch-up window.
        let now = at(2, 8, 30, 0);
        let provider = provider(now).with_signs(d(1), 2);

        let report = step(&engine, &provider, || now, true).await;

        assert_eq!(
            report.cycle,
            CycleReport::AwaitingDecision(vec!["2026-12-02T08:00-in".into()])
        );
        let missed = report.missed.unwrap().unwrap();
        assert!(missed.raised.is_empty(), "{missed:?}");
        let state = engine.store().saved().unwrap();
        assert_eq!(state.pending.len(), 1);
        assert_eq!(
            state.pending[0].reason,
            crate::domain::state::DecisionReason::CatchUp
        );
        assert_eq!(engine.notifier().sent().len(), 1);
        assert_eq!(provider.sign_calls(), 0);
    }

    #[tokio::test]
    async fn step_reports_a_failed_missed_check() {
        let engine = engine(false);
        let now = at(2, 9, 0, 0);
        let provider = provider(now);
        provider.fail_reads(Some(ProviderError::Network("down".into())));

        let report = step(&engine, &provider, || now, true).await;

        assert!(matches!(report.cycle, CycleReport::Failed(_)));
        assert_eq!(report.missed, Some(Err(ErrorKind::Network)));
        assert!(engine.notifier().sent().is_empty());
    }
}
