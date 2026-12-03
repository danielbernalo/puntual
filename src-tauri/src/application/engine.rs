//! The background scheduler's use cases: the per-minute cycle, missed-sign
//! checks, pending decisions, the manual "sign now" and the status shown in the
//! tray and the UI.
//!
//! Safety rules kept here:
//! - every sign POST goes through one async lock, so a manual and a scheduled
//!   sign never run at the same time;
//! - an attempt is written to the ledger as unconfirmed *before* the POST, so
//!   a crash or an unconfirmed outcome never leads to a second automatic POST;
//! - in dry run nothing is ever posted.

use std::sync::{Mutex, MutexGuard, PoisonError};

use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use super::PlanSettings;
use super::day::{DayLedger, last_kind};
use super::missed::detect_missed;
use super::sign_tick::{DayView, SignCheck, post_and_verify, read_day};
use crate::domain::day_status::DayStatus;
use crate::domain::decision::{NextAction, missing_sign, next_action};
use crate::domain::planner::{JitterError, JitterWindow, PlannedSign, SignKind};
use crate::domain::state::{
    AppState, AttemptOutcome, DecisionReason, PendingDecision, Settings, SignRef,
};
use crate::ports::{
    Notifier, ProviderError, RegisteredSign, StateError, StateStore, TimeTrackingProvider,
};

/// Title of every notification.
pub const NOTIFICATION_TITLE: &str = "Puntual";

/// Body of the notification sent once when the Woffu session expires.
pub const SESSION_EXPIRED_MESSAGE: &str = "La sesión de Woffu ha caducado. Inicia sesión de nuevo.";

/// Body of the notification sent once when a sign could not be posted because
/// its attempt could not be saved first.
pub const STORAGE_FAILED_MESSAGE: &str = "Puntual no puede guardar su estado y no fichará automáticamente hasta que se resuelva. Revisa el espacio en disco y los permisos de su carpeta de datos.";

/// How a sign POST is verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineOptions {
    /// Reads after a sign POST to confirm it was registered.
    pub verify_attempts: u32,
    pub verify_delay: std::time::Duration,
}

impl Default for EngineOptions {
    fn default() -> Self {
        let defaults = PlanSettings::with_seed(0);
        Self {
            verify_attempts: defaults.verify_attempts,
            verify_delay: defaults.verify_delay,
        }
    }
}

/// Kind of the last failure, for the tray and the UI. Carries no details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    SessionExpired,
    Network,
    Unexpected,
    Storage,
    /// Woffu refused a sign while it still answered reads.
    SignRejected,
}

impl ErrorKind {
    fn of(error: &ProviderError) -> Self {
        match error {
            ProviderError::Unauthorized => Self::SessionExpired,
            ProviderError::Network(_) => Self::Network,
            ProviderError::Unexpected(_) => Self::Unexpected,
        }
    }
}

/// What one scheduler cycle did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CycleReport {
    /// Automatic signing is paused today.
    Paused,
    NonWorking(DayStatus),
    /// Every planned sign of today is done.
    Complete,
    Waiting {
        at: NaiveDateTime,
        kind: SignKind,
    },
    /// Posted and confirmed.
    Signed(SignRef),
    /// Dry run: notified that Puntual would sign, posted nothing.
    WouldSign(SignRef),
    /// Posted but not confirmed: now a pending decision, never posted again.
    Unconfirmed(SignRef),
    /// The next sign already has an automatic attempt: it waits for the user.
    Blocked(SignRef),
    /// Woffu refused the POST while it answered reads: now a pending
    /// decision, never posted again automatically.
    Rejected(SignRef),
    /// Signs whose catch-up window passed: pending decisions.
    AwaitingDecision(Vec<String>),
    SessionExpired,
    /// Network or unexpected provider failure; nothing was notified.
    Failed(ProviderError),
    /// A sign was due but its attempt could not be saved, so it was not
    /// posted: without the saved attempt a restart could post it twice.
    StorageFailed,
}

/// What a missed-sign check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissedReport {
    /// Decisions raised (and notified) by this check.
    pub raised: Vec<String>,
    /// Missing signs found, including those already raised before.
    pub missing: usize,
}

/// The user's answer to a pending decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Resolution {
    SignNow,
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum ResolveOutcome {
    NotFound,
    Ignored,
    Signed,
    WouldSign,
    /// The sign is already in Woffu: nothing was posted.
    AlreadyRegistered,
    /// Posted but not confirmed: the decision stays, with a note.
    Unconfirmed,
    /// Only today's signs can be signed now.
    NotToday,
    /// An earlier sign of today is still missing; signing now would register
    /// the wrong kind.
    OutOfOrder,
    Failed {
        error: ErrorKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum SignNowOutcome {
    /// A cycle, a resolution or another sign holds the signing lock (even
    /// one that is only reading); nothing was posted.
    Busy,
    Signed {
        kind: SignKind,
        at: NaiveDateTime,
    },
    WouldSign {
        kind: SignKind,
    },
    Unconfirmed {
        kind: SignKind,
    },
    Failed {
        error: ErrorKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DayKind {
    Working,
    Weekend,
    Holiday,
    Vacation,
    Absence,
    CompanyEvent,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryStatus {
    Done,
    /// Dry run: Puntual notified it would sign.
    DryRun,
    Unconfirmed,
    /// Woffu refused the sign.
    Rejected,
    Planned,
    /// Due and never attempted: Woffu's state did not call for it.
    NotNeeded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntry {
    pub kind: SignKind,
    pub theoretical: NaiveDateTime,
    pub planned: NaiveDateTime,
    pub status: EntryStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WoffuSign {
    pub at: NaiveDateTime,
    pub kind: SignKind,
}

/// Status for the tray tooltip and the UI. Holds no secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusSnapshot {
    /// Day of the last check.
    pub date: Option<NaiveDate>,
    pub checked_at: Option<NaiveDateTime>,
    pub day: Option<DayKind>,
    /// Holiday, absence or event names of a non-working day.
    pub day_names: Vec<String>,
    pub plan: Vec<PlanEntry>,
    pub next_sign: Option<PlanEntry>,
    pub woffu_signs: Vec<WoffuSign>,
    /// Breaks excluded.
    pub theoretical_minutes: Option<i64>,
    pub pending: Vec<PendingDecision>,
    pub pending_count: usize,
    pub paused: bool,
    pub paused_on: Option<NaiveDate>,
    pub dry_run: bool,
    pub session_expired: bool,
    pub last_error: Option<ErrorKind>,
}

/// What the last check saw, kept in memory for [`Engine::snapshot`].
#[derive(Debug, Clone, Default)]
struct LastView {
    date: Option<NaiveDate>,
    checked_at: Option<NaiveDateTime>,
    day: Option<DayView>,
    last_error: Option<ErrorKind>,
    /// [`STORAGE_FAILED_MESSAGE`] was sent and no save has worked since.
    storage_notified: bool,
}

pub struct Engine<S, N> {
    store: S,
    notifier: N,
    options: EngineOptions,
    state: Mutex<AppState>,
    view: Mutex<LastView>,
    signing: tokio::sync::Mutex<()>,
    /// `false` after a load that failed with an I/O error: nothing is saved.
    state_loaded: bool,
}

/// A per-install seed from the OS randomness behind the standard library's
/// hash map keys, mixed with the time and process id.
pub fn random_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    hasher.write_u128(nanos);
    hasher.write_u32(std::process::id());
    hasher.finish()
}

/// Outcome of one sign POST, after reading the signs back.
enum Posted {
    Confirmed,
    Unconfirmed,
    /// Woffu refused the POST (401/403) right after answering a read with the
    /// same session: the sign itself is refused, the session is not expired.
    /// Nothing was registered.
    Refused,
    /// Woffu refused the POST (401/403) and the read that followed was also
    /// unauthorized: the session expired. The attempt stays unconfirmed, so it
    /// is never posted automatically; the user resolves it after signing in.
    /// `notified` tells whether this POST sent the expiry notification.
    SessionExpired {
        notified: bool,
    },
    /// The attempt could not be saved, so nothing was posted.
    NotSaved,
}

impl<S: StateStore, N: Notifier> Engine<S, N> {
    /// Loads the saved state. On first run, or when the saved content is
    /// corrupt or of an unknown version (the store has set it aside), starts
    /// fresh with a new seed and saves it. When the saved state could not be
    /// read at all (an I/O error, the file left in place), runs on fresh
    /// defaults in memory and never saves, so the file is not lost. The load
    /// error, if any, is returned for logging.
    pub fn load(store: S, notifier: N, options: EngineOptions) -> (Self, Option<StateError>) {
        let (state, error, fresh) = match store.load() {
            Ok(Some(state)) => (state, None, false),
            Ok(None) => (AppState::new(random_seed()), None, true),
            Err(error) => (AppState::new(random_seed()), Some(error), true),
        };
        let state_loaded = !matches!(error, Some(StateError::Io(_)));
        let engine = Self {
            store,
            notifier,
            options,
            state: Mutex::new(state),
            view: Mutex::new(LastView::default()),
            signing: tokio::sync::Mutex::new(()),
            state_loaded,
        };
        if fresh && state_loaded {
            let state = engine.lock_state().clone();
            engine.persist(&state);
        }
        (engine, error)
    }

    /// `false` when the saved state exists but could not be read: the engine
    /// then runs on defaults in memory and never saves, so the file survives.
    pub fn state_loaded(&self) -> bool {
        self.state_loaded
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn notifier(&self) -> &N {
        &self.notifier
    }

    pub fn settings(&self) -> Settings {
        self.lock_state().settings.clone()
    }

    /// Replaces the settings, keeping the per-install seed.
    pub fn set_settings(&self, settings: Settings, now: NaiveDateTime) -> Result<(), JitterError> {
        let w = settings.window;
        JitterWindow::new(w.in_early, w.in_late, w.out_early, w.out_late)?;
        self.update(now, |state| {
            state.settings = Settings {
                seed: state.settings.seed,
                ..settings
            };
        });
        Ok(())
    }

    /// Pauses or resumes automatic signing for the day of `now`.
    pub fn set_paused_today(&self, paused: bool, now: NaiveDateTime) {
        self.update(now, |state| {
            state.settings.paused_on = paused.then_some(now.date());
        });
    }

    /// One scheduler cycle at `now`: signs today's next sign when it is due.
    pub async fn cycle<P: TimeTrackingProvider>(
        &self,
        provider: &P,
        now: NaiveDateTime,
    ) -> CycleReport {
        self.cycle_with(provider, || now).await
    }

    /// One scheduler cycle, reading the time from `clock` once the signing
    /// lock is held: a cycle that waited behind a slow sign must not act on
    /// a time from before the wait (spec S6: never sign a past time blindly).
    pub async fn cycle_with<P: TimeTrackingProvider>(
        &self,
        provider: &P,
        clock: impl Fn() -> NaiveDateTime,
    ) -> CycleReport {
        let _signing = self.signing.lock().await;
        let now = clock();
        let settings = self.settings();
        if settings.is_paused(now.date()) {
            self.record_view(now, None);
            return CycleReport::Paused;
        }
        let plan_settings = self.plan_settings(&settings);
        let day = match read_day(provider, now.date(), &plan_settings).await {
            Ok(day) => day,
            Err(error) => {
                return match self.provider_failed(&error, now) {
                    ErrorKind::SessionExpired => CycleReport::SessionExpired,
                    _ => CycleReport::Failed(error),
                };
            }
        };
        self.provider_ok(now);
        self.record_view(now, Some(day.clone()));
        match day {
            DayView::NonWorking(status) => CycleReport::NonWorking(status),
            DayView::Working { plan, signs, .. } => {
                self.advance(provider, now, &settings, &plan_settings, &plan, &signs)
                    .await
            }
        }
    }

    async fn advance<P: TimeTrackingProvider>(
        &self,
        provider: &P,
        now: NaiveDateTime,
        settings: &Settings,
        plan_settings: &PlanSettings,
        plan: &[PlannedSign],
        signs: &[RegisteredSign],
    ) -> CycleReport {
        let today = now.date();
        self.update(now, |state| {
            state.pending.retain(|p| !settled_by(p, today, signs));
        });
        let ledger = self.read(|state| DayLedger::new(state, today, plan, signs, settings.dry_run));
        let facts = ledger.facts(plan);
        let sign_of = |index: usize| SignRef::new(today, index, &plan[index]);
        let action = next_action(&facts, now, plan_settings.catch_up);
        if matches!(action, NextAction::Complete | NextAction::WaitUntil { .. })
            && let Some(index) = missing_sign(&facts, now, plan_settings.catch_up, false)
        {
            self.raise(sign_of(index), DecisionReason::Missed, now);
        }
        match action {
            NextAction::Complete => CycleReport::Complete,
            NextAction::WaitUntil { at, index } => CycleReport::Waiting {
                at,
                kind: plan[index].kind,
            },
            NextAction::Blocked { index } => {
                // Attempted before and still needed: never post it again on our own.
                let sign = sign_of(index);
                let rejected = self.read(|state| {
                    state.attempt(&sign.id()).map(|a| a.outcome) == Some(AttemptOutcome::Rejected)
                });
                let reason = if rejected {
                    DecisionReason::Rejected
                } else {
                    DecisionReason::Unconfirmed
                };
                self.raise(sign, reason, now);
                CycleReport::Blocked(sign)
            }
            // The doubtful POST already has its own decision.
            NextAction::InDoubt { index } => CycleReport::Blocked(sign_of(index)),
            NextAction::NeedsDecision { index } => {
                let missed = sign_of(index);
                self.raise(missed, DecisionReason::CatchUp, now);
                CycleReport::AwaitingDecision(vec![missed.id()])
            }
            NextAction::SignNow { index } if settings.dry_run => {
                let sign = sign_of(index);
                self.would_sign(sign.planned, now, sign);
                CycleReport::WouldSign(sign)
            }
            NextAction::SignNow { index } => {
                let sign = sign_of(index);
                match self
                    .post(provider, now, plan_settings, sign, signs.len())
                    .await
                {
                    Posted::Confirmed => CycleReport::Signed(sign),
                    Posted::Unconfirmed => {
                        self.flag_unconfirmed(sign, now, None);
                        CycleReport::Unconfirmed(sign)
                    }
                    Posted::Refused => {
                        self.raise(sign, DecisionReason::Rejected, now);
                        CycleReport::Rejected(sign)
                    }
                    Posted::SessionExpired { .. } => CycleReport::SessionExpired,
                    Posted::NotSaved => {
                        self.notify_storage_failed();
                        CycleReport::StorageFailed
                    }
                }
            }
        }
    }

    /// Raises a decision, notified once, for each missing sign of today and the
    /// previous working day.
    pub async fn check_missed<P: TimeTrackingProvider>(
        &self,
        provider: &P,
        now: NaiveDateTime,
    ) -> Result<MissedReport, ErrorKind> {
        let state = self.read(AppState::clone);
        let settings = state.settings.clone();
        let missed = detect_missed(provider, now, &self.plan_settings(&settings), &state)
            .await
            .map_err(|error| self.provider_failed(&error, now))?;
        self.provider_ok(now);
        let today = now.date();
        let mut report = MissedReport {
            raised: Vec::new(),
            missing: 0,
        };
        for missed in missed {
            if missed.date == today && settings.is_paused(today) {
                continue;
            }
            report.missing += 1;
            let sign = SignRef::new(missed.date, missed.index, &missed.sign);
            if self.raise(sign, DecisionReason::Missed, now) {
                report.raised.push(sign.id());
            }
        }
        Ok(report)
    }

    /// Acts on a pending decision.
    pub async fn resolve<P: TimeTrackingProvider>(
        &self,
        provider: &P,
        id: &str,
        resolution: Resolution,
        now: NaiveDateTime,
    ) -> ResolveOutcome {
        if resolution == Resolution::Ignore {
            return match self.update(now, |state| state.remove_decision(id)) {
                Some(_) => ResolveOutcome::Ignored,
                None => ResolveOutcome::NotFound,
            };
        }

        let _signing = self.signing.lock().await;
        let Some(decision) = self.read(|state| state.decision(id).cloned()) else {
            return ResolveOutcome::NotFound;
        };
        let sign = decision.sign;
        let today = now.date();
        if sign.date != today {
            return ResolveOutcome::NotToday;
        }
        let signs = match provider.signs(today).await {
            Ok(signs) => signs,
            Err(error) => {
                return ResolveOutcome::Failed {
                    error: self.provider_failed(&error, now),
                };
            }
        };
        self.provider_ok(now);
        if signs.last().map(|s| s.kind) == Some(sign.kind) {
            self.update(now, |state| state.remove_decision(id));
            return ResolveOutcome::AlreadyRegistered;
        }
        if sign.kind == SignKind::Out && signs.is_empty() {
            return ResolveOutcome::OutOfOrder;
        }
        let settings = self.settings();
        if settings.dry_run {
            self.would_sign(now, now, sign);
            self.update(now, |state| state.remove_decision(id));
            return ResolveOutcome::WouldSign;
        }
        let plan_settings = self.plan_settings(&settings);
        match self
            .post(provider, now, &plan_settings, sign, signs.len())
            .await
        {
            Posted::Confirmed => {
                self.update(now, |state| state.remove_decision(id));
                ResolveOutcome::Signed
            }
            Posted::Unconfirmed => {
                let note = unconfirmed_note(now);
                self.update(now, |state| state.flag_unconfirmed(sign, now, Some(note)));
                ResolveOutcome::Unconfirmed
            }
            Posted::Refused => {
                let note = format!(
                    "Woffu ha rechazado el fichaje enviado a las {}.",
                    now.format("%H:%M")
                );
                self.update(now, |state| {
                    if let Some(decision) = state.decision_mut(id) {
                        decision.reason = DecisionReason::Rejected;
                        decision.note = Some(note);
                    }
                });
                ResolveOutcome::Failed {
                    error: ErrorKind::SignRejected,
                }
            }
            Posted::SessionExpired { .. } => ResolveOutcome::Failed {
                error: ErrorKind::SessionExpired,
            },
            Posted::NotSaved => ResolveOutcome::Failed {
                error: ErrorKind::Storage,
            },
        }
    }

    /// Signs once now (tray action). Refused while another sign is in progress.
    pub async fn sign_now<P: TimeTrackingProvider>(
        &self,
        provider: &P,
        now: NaiveDateTime,
    ) -> SignNowOutcome {
        let Ok(_signing) = self.signing.try_lock() else {
            return SignNowOutcome::Busy;
        };
        let settings = self.settings();
        let plan_settings = self.plan_settings(&settings);
        let today = now.date();
        // A click always gets an answer, even when the session expiry was
        // already notified by a scheduled cycle.
        let failed = |error: ProviderError| {
            let (error, notified) = self.provider_failed_notifying(&error, now);
            if error == ErrorKind::SessionExpired && !notified {
                self.notify(SESSION_EXPIRED_MESSAGE);
            }
            SignNowOutcome::Failed { error }
        };
        let signs = match provider.signs(today).await {
            Ok(signs) => signs,
            Err(error) => return failed(error),
        };
        self.provider_ok(now);
        let last = self.read(|state| last_kind(state, today, &signs, settings.dry_run));
        let kind = match last {
            Some(SignKind::In) => SignKind::Out,
            _ => SignKind::In,
        };
        let sign = SignRef {
            date: today,
            index: signs.len(),
            kind,
            theoretical: now,
            planned: now,
            manual: true,
        };
        if settings.dry_run {
            self.would_sign(now, now, sign);
            return SignNowOutcome::WouldSign { kind };
        }
        match self
            .post(provider, now, &plan_settings, sign, signs.len())
            .await
        {
            Posted::Confirmed => {
                self.update(now, |state| {
                    state.pending.retain(|p| {
                        p.sign.date != today || p.sign.kind != kind || p.sign.planned > now
                    });
                });
                SignNowOutcome::Signed { kind, at: now }
            }
            Posted::Unconfirmed => {
                // An existing decision is not notified again by itself, but
                // the user just clicked and must hear about this outcome.
                if !self.flag_unconfirmed(sign, now, Some(unconfirmed_note(now))) {
                    self.notify(&unconfirmed_message(kind, now));
                }
                SignNowOutcome::Unconfirmed { kind }
            }
            Posted::Refused => SignNowOutcome::Failed {
                error: ErrorKind::SignRejected,
            },
            Posted::SessionExpired { notified } => {
                // A click always gets an answer, even when the expiry was
                // already notified.
                if !notified {
                    self.notify(SESSION_EXPIRED_MESSAGE);
                }
                SignNowOutcome::Failed {
                    error: ErrorKind::SessionExpired,
                }
            }
            Posted::NotSaved => SignNowOutcome::Failed {
                error: ErrorKind::Storage,
            },
        }
    }

    pub fn snapshot(&self) -> StatusSnapshot {
        let view = self.lock_view().clone();
        let state = self.lock_state().clone();
        let mut snapshot = StatusSnapshot {
            date: view.date,
            checked_at: view.checked_at,
            day: None,
            day_names: Vec::new(),
            plan: Vec::new(),
            next_sign: None,
            woffu_signs: Vec::new(),
            theoretical_minutes: None,
            pending_count: state.pending.len(),
            pending: state.pending.clone(),
            paused: view.date.is_some_and(|d| state.settings.is_paused(d)),
            paused_on: state.settings.paused_on,
            dry_run: state.settings.dry_run,
            session_expired: state.session_expired_at.is_some(),
            last_error: if self.state_loaded {
                view.last_error
            } else {
                Some(ErrorKind::Storage)
            },
        };
        match (&view.day, view.date, view.checked_at) {
            (Some(DayView::NonWorking(status)), _, _) => {
                let (kind, names) = day_kind(status);
                snapshot.day = Some(kind);
                snapshot.day_names = names;
            }
            (
                Some(DayView::Working {
                    plan,
                    signs,
                    theoretical_minutes,
                }),
                Some(date),
                Some(now),
            ) => {
                snapshot.day = Some(DayKind::Working);
                snapshot.theoretical_minutes = Some(*theoretical_minutes);
                snapshot.woffu_signs = signs
                    .iter()
                    .map(|s| WoffuSign {
                        at: s.at,
                        kind: s.kind,
                    })
                    .collect();
                let dry_run = state.settings.dry_run;
                let ledger = DayLedger::new(&state, date, plan, signs, dry_run);
                let facts = ledger.facts(plan);
                let still_needed = facts.latest_due(now).filter(|&i| facts.needs(i));
                let catch_up = Duration::minutes(state.settings.catch_up_minutes.into());
                let missing = missing_sign(&facts, now, catch_up, false);
                snapshot.plan = plan
                    .iter()
                    .enumerate()
                    .map(|(index, planned)| {
                        let id = SignRef::new(date, index, planned).id();
                        let status = match state.attempt(&id).map(|a| a.outcome) {
                            Some(AttemptOutcome::Confirmed) => EntryStatus::Done,
                            Some(AttemptOutcome::Unconfirmed) => EntryStatus::Unconfirmed,
                            Some(AttemptOutcome::Rejected) => EntryStatus::Rejected,
                            Some(AttemptOutcome::DryRun) if dry_run => EntryStatus::DryRun,
                            _ if planned.planned > now
                                || state.decision(&id).is_some()
                                || still_needed == Some(index)
                                || missing == Some(index) =>
                            {
                                EntryStatus::Planned
                            }
                            _ => EntryStatus::NotNeeded,
                        };
                        PlanEntry {
                            kind: planned.kind,
                            theoretical: planned.theoretical,
                            planned: planned.planned,
                            status,
                        }
                    })
                    .collect();
                snapshot.next_sign = snapshot
                    .plan
                    .iter()
                    .find(|e| {
                        matches!(
                            e.status,
                            EntryStatus::Planned | EntryStatus::Unconfirmed | EntryStatus::Rejected
                        )
                    })
                    .cloned();
            }
            _ => {}
        }
        snapshot
    }

    // --- internals ---------------------------------------------------------

    fn plan_settings(&self, settings: &Settings) -> PlanSettings {
        PlanSettings {
            window: settings.window,
            seed: settings.seed,
            catch_up: Duration::minutes(settings.catch_up_minutes.into()),
            verify_attempts: self.options.verify_attempts,
            verify_delay: self.options.verify_delay,
            sign_breaks: settings.sign_breaks,
        }
    }

    /// Posts one sign, never retried. The attempt is written to the ledger as
    /// unconfirmed before the POST, so whatever happens next it is never
    /// posted again automatically. When that write cannot be saved nothing is
    /// posted: after a restart the saved ledger would not know about the POST.
    async fn post<P: TimeTrackingProvider>(
        &self,
        provider: &P,
        now: NaiveDateTime,
        plan_settings: &PlanSettings,
        sign: SignRef,
        signs_before: usize,
    ) -> Posted {
        let kind = sign.kind;
        let (previous, saved) = self.update_saved(now, |state| {
            let previous = state.attempt(&sign.id()).cloned();
            state.record_attempt(sign, now, AttemptOutcome::Unconfirmed);
            previous
        });
        if !saved {
            // Nothing was posted: the ledger must not claim it was.
            self.update(now, |state| {
                let id = sign.id();
                state.attempts.retain(|a| a.id != id);
                state.attempts.extend(previous);
            });
            return Posted::NotSaved;
        }
        match post_and_verify(provider, now, plan_settings, signs_before).await {
            Ok(SignCheck::Confirmed) => {
                self.update(now, |state| {
                    state.record_attempt(sign, now, AttemptOutcome::Confirmed);
                });
                self.mark_signed(now, kind, signs_before);
                self.notify(&format!(
                    "{} registrada {}",
                    label(kind),
                    now.format("%H:%M")
                ));
                Posted::Confirmed
            }
            Err(ProviderError::Unauthorized) => {
                // One read-only look, never a second POST, to tell a refused
                // sign from a session that expired after the caller's read.
                match provider.signs(now.date()).await {
                    Err(ProviderError::Unauthorized) => {
                        // Nothing was registered, but the unconfirmed attempt
                        // stays: the user decides once signed in again.
                        let (_, notified) =
                            self.provider_failed_notifying(&ProviderError::Unauthorized, now);
                        let note = session_expired_note(now);
                        self.update(now, |state| state.flag_unconfirmed(sign, now, Some(note)));
                        return Posted::SessionExpired { notified };
                    }
                    Ok(signs) if signs.len() > signs_before => {
                        // The sign was registered despite the 401/403.
                        self.update(now, |state| {
                            state.record_attempt(sign, now, AttemptOutcome::Confirmed);
                        });
                        self.mark_signed(now, kind, signs_before);
                        self.notify(&format!(
                            "{} registrada {}",
                            label(kind),
                            now.format("%H:%M")
                        ));
                        return Posted::Confirmed;
                    }
                    _ => {}
                }
                // The session answered the read, so the refusal is about the
                // sign (or the cause is unclear). Posting it again would be
                // refused again: keep it out of the automatic flow.
                self.update(now, |state| {
                    state.record_attempt(sign, now, AttemptOutcome::Rejected);
                });
                self.lock_view().last_error = Some(ErrorKind::SignRejected);
                Posted::Refused
            }
            Ok(SignCheck::NotVisible | SignCheck::Unknown(_)) | Err(_) => Posted::Unconfirmed,
        }
    }

    /// Dry run: records the sign as "would sign" and tells the user.
    fn would_sign(&self, shown: NaiveDateTime, now: NaiveDateTime, sign: SignRef) {
        self.update(now, |state| {
            state.record_attempt(sign, now, AttemptOutcome::DryRun);
        });
        self.notify(&format!(
            "Puntual ficharía ahora: {} {}",
            label(sign.kind),
            shown.format("%H:%M")
        ));
    }

    /// Raises a decision and notifies it, once per sign. Returns `true` when new.
    fn raise(&self, sign: SignRef, reason: DecisionReason, now: NaiveDateTime) -> bool {
        let added = self.update(now, |state| state.raise_decision(sign, reason, now));
        if added {
            self.notify(&decision_message(sign, reason, now.date()));
        }
        added
    }

    /// Makes sure the user has an unconfirmed decision for `sign`. Returns
    /// `true` when it is new and was notified.
    fn flag_unconfirmed(&self, sign: SignRef, now: NaiveDateTime, note: Option<String>) -> bool {
        let added = self.update(now, |state| state.flag_unconfirmed(sign, now, note));
        if added {
            self.notify(&decision_message(
                sign,
                DecisionReason::Unconfirmed,
                now.date(),
            ));
        }
        added
    }

    /// Records a provider failure. An expired session is notified once until a
    /// call succeeds again; other failures are only reported.
    fn provider_failed(&self, error: &ProviderError, now: NaiveDateTime) -> ErrorKind {
        self.provider_failed_notifying(error, now).0
    }

    /// [`Self::provider_failed`], also telling whether the session expiry was
    /// notified by this call.
    fn provider_failed_notifying(
        &self,
        error: &ProviderError,
        now: NaiveDateTime,
    ) -> (ErrorKind, bool) {
        let kind = ErrorKind::of(error);
        {
            let mut view = self.lock_view();
            view.last_error = Some(kind);
            view.checked_at = Some(now);
        }
        if kind == ErrorKind::SessionExpired {
            let first = self.update(now, |state| {
                let first = state.session_expired_at.is_none();
                if first {
                    state.session_expired_at = Some(now);
                }
                first
            });
            if first {
                self.notify(SESSION_EXPIRED_MESSAGE);
            }
            return (kind, first);
        }
        (kind, false)
    }

    fn provider_ok(&self, now: NaiveDateTime) {
        self.lock_view().last_error = None;
        self.update(now, |state| state.session_expired_at = None);
    }

    /// Keeps what the last check saw. `None` keeps the day already seen, if
    /// it is the same date.
    fn record_view(&self, now: NaiveDateTime, day: Option<DayView>) {
        let mut view = self.lock_view();
        if day.is_some() || view.date != Some(now.date()) {
            view.day = day;
        }
        view.date = Some(now.date());
        view.checked_at = Some(now);
    }

    /// A confirmed sign: the day seen so far has one more sign.
    fn mark_signed(&self, now: NaiveDateTime, kind: SignKind, signs_before: usize) {
        let mut view = self.lock_view();
        if view.date == Some(now.date())
            && let Some(DayView::Working { signs, .. }) = &mut view.day
            && signs.len() == signs_before
        {
            signs.push(RegisteredSign { at: now, kind });
        }
    }

    fn notify(&self, body: &str) {
        if let Err(error) = self.notifier.notify(NOTIFICATION_TITLE, body) {
            eprintln!("puntual: {error}");
        }
    }

    fn read<R>(&self, read: impl FnOnce(&AppState) -> R) -> R {
        read(&self.lock_state())
    }

    /// Applies a change, prunes old entries and saves when anything changed.
    /// The lock is held while saving so saves never land out of order.
    fn update<R>(&self, now: NaiveDateTime, change: impl FnOnce(&mut AppState) -> R) -> R {
        self.update_saved(now, change).0
    }

    /// [`Self::update`], also telling whether the change is saved (`true`
    /// when nothing changed).
    fn update_saved<R>(
        &self,
        now: NaiveDateTime,
        change: impl FnOnce(&mut AppState) -> R,
    ) -> (R, bool) {
        let mut state = self.lock_state();
        let before = state.clone();
        let result = change(&mut state);
        state.prune(now.date());
        let saved = *state == before || self.persist(&state);
        (result, saved)
    }

    /// Saves `state`; `false` when it could not be saved.
    fn persist(&self, state: &AppState) -> bool {
        if !self.state_loaded {
            // Saving would replace the state that could not be read.
            self.lock_view().last_error = Some(ErrorKind::Storage);
            return false;
        }
        match self.store.save(state) {
            Ok(()) => {
                self.lock_view().storage_notified = false;
                true
            }
            Err(error) => {
                eprintln!("puntual: {error}");
                self.lock_view().last_error = Some(ErrorKind::Storage);
                false
            }
        }
    }

    /// Tells the user, once until a save works again, that signs are not
    /// being posted because the state cannot be saved.
    fn notify_storage_failed(&self) {
        let first = !std::mem::replace(&mut self.lock_view().storage_notified, true);
        if first {
            self.notify(STORAGE_FAILED_MESSAGE);
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, AppState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_view(&self) -> MutexGuard<'_, LastView> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// "Entrada" or "Salida", as shown at the start of a sentence.
fn label(kind: SignKind) -> &'static str {
    match kind {
        SignKind::In => "Entrada",
        SignKind::Out => "Salida",
    }
}

/// "la entrada" or "la salida", as shown inside a sentence.
fn article_label(kind: SignKind) -> &'static str {
    match kind {
        SignKind::In => "la entrada",
        SignKind::Out => "la salida",
    }
}

fn unconfirmed_message(kind: SignKind, time: NaiveDateTime) -> String {
    format!(
        "No se ha podido confirmar {} de las {}. Compruébalo en Woffu antes de volver a fichar.",
        article_label(kind),
        time.format("%H:%M")
    )
}

/// Decision note after a sign POST at `now` that could not be confirmed.
fn unconfirmed_note(now: NaiveDateTime) -> String {
    format!(
        "Fichaje enviado a las {} sin confirmar. Compruébalo en Woffu.",
        now.format("%H:%M")
    )
}

fn session_expired_note(now: NaiveDateTime) -> String {
    format!(
        "La sesión de Woffu caducó al enviar el fichaje de las {}. Inicia sesión y vuelve a fichar.",
        now.format("%H:%M")
    )
}

fn decision_message(sign: SignRef, reason: DecisionReason, today: NaiveDate) -> String {
    let what = article_label(sign.kind);
    let time = sign.theoretical.format("%H:%M");
    match reason {
        DecisionReason::CatchUp => {
            format!("No se ha fichado {what} de las {time} a su hora. Decide en Puntual qué hacer.")
        }
        DecisionReason::Unconfirmed => unconfirmed_message(sign.kind, sign.theoretical),
        DecisionReason::Rejected => format!(
            "Woffu ha rechazado {what} de las {time}. Comprueba en Woffu si puedes fichar desde este equipo."
        ),
        DecisionReason::Missed if sign.date == today => {
            format!("Falta {what} de las {time} de hoy.")
        }
        DecisionReason::Missed => format!(
            "Falta {what} de las {time} del {}.",
            sign.date.format("%d/%m")
        ),
    }
}

/// Woffu already shows the state a decision of today asked for.
fn settled_by(decision: &PendingDecision, today: NaiveDate, signs: &[RegisteredSign]) -> bool {
    let sign = decision.sign;
    sign.date == today
        && (signs.last().map(|s| s.kind) == Some(sign.kind)
            || signs
                .iter()
                .any(|s| s.kind == sign.kind && s.at >= sign.planned))
}

fn day_kind(status: &DayStatus) -> (DayKind, Vec<String>) {
    match status {
        DayStatus::Working => (DayKind::Working, Vec::new()),
        DayStatus::Weekend => (DayKind::Weekend, Vec::new()),
        DayStatus::Holiday(names) => (DayKind::Holiday, names.clone()),
        DayStatus::Vacation(names) => (DayKind::Vacation, names.clone()),
        DayStatus::Absence(names) => (DayKind::Absence, names.clone()),
        DayStatus::CompanyEvent(names) => (DayKind::CompanyEvent, names.clone()),
        DayStatus::Unknown => (DayKind::Unknown, Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::fake::FakeProvider;
    use crate::domain::day_status::CalendarDay;
    use crate::ports::{MemoryStateStore, RecordingNotifier};

    type TestEngine = Engine<MemoryStateStore, RecordingNotifier>;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn on(day: u32, h: u32, m: u32) -> NaiveDateTime {
        d(day).and_hms_opt(h, m, 0).unwrap()
    }

    /// Today is Wednesday 2026-12-02.
    fn at(h: u32, m: u32) -> NaiveDateTime {
        on(2, h, m)
    }

    fn fast() -> EngineOptions {
        EngineOptions {
            verify_attempts: 2,
            verify_delay: std::time::Duration::ZERO,
        }
    }

    fn state(dry_run: bool) -> AppState {
        let mut state = AppState::new(7);
        state.settings.window = JitterWindow::EXACT;
        state.settings.dry_run = dry_run;
        state
    }

    fn engine_with(state: AppState) -> TestEngine {
        let (engine, error) = Engine::load(
            MemoryStateStore::with_state(state),
            RecordingNotifier::default(),
            fast(),
        );
        assert_eq!(error, None);
        engine
    }

    fn live() -> TestEngine {
        engine_with(state(false))
    }

    /// Restarts the engine on the state the previous one saved.
    fn reload(engine: &TestEngine) -> TestEngine {
        engine_with(engine.store().saved().expect("state was saved"))
    }

    fn working_days(now: NaiveDateTime) -> FakeProvider {
        let days = (1..=3)
            .map(|day| CalendarDay {
                date: d(day),
                ..Default::default()
            })
            .collect();
        FakeProvider::new(days, now)
    }

    fn network() -> ProviderError {
        ProviderError::Network("timed out".into())
    }

    fn entry_id() -> String {
        "2026-12-02T08:00-in".into()
    }

    fn exit_id() -> String {
        "2026-12-02T17:00-out".into()
    }

    fn saved(engine: &TestEngine) -> AppState {
        engine.store().saved().unwrap()
    }

    // --- cycle -------------------------------------------------------------

    #[tokio::test]
    async fn dry_run_never_posts_and_notifies_each_sign_once() {
        let engine = engine_with(state(true));
        let provider = working_days(at(8, 0));

        let report = engine.cycle(&provider, at(8, 0)).await;
        assert!(matches!(report, CycleReport::WouldSign(sign) if sign.id() == entry_id()));
        assert_eq!(
            engine.cycle(&provider, at(8, 1)).await,
            CycleReport::Waiting {
                at: at(17, 0),
                kind: SignKind::Out
            }
        );
        assert!(matches!(
            engine.cycle(&provider, at(17, 0)).await,
            CycleReport::WouldSign(_)
        ));
        assert_eq!(
            engine.cycle(&provider, at(17, 1)).await,
            CycleReport::Complete
        );

        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(
            engine.notifier().bodies(),
            [
                "Puntual ficharía ahora: Entrada 08:00",
                "Puntual ficharía ahora: Salida 17:00"
            ]
        );
        assert!(
            engine
                .notifier()
                .sent()
                .iter()
                .all(|n| n.title == "Puntual")
        );
        let ledger = saved(&engine).attempts;
        assert_eq!(ledger.len(), 2);
        assert!(ledger.iter().all(|a| a.outcome == AttemptOutcome::DryRun));
    }

    #[tokio::test]
    async fn dry_run_survives_a_restart_without_notifying_again() {
        let engine = engine_with(state(true));
        let provider = working_days(at(8, 0));
        engine.cycle(&provider, at(8, 0)).await;
        let restarted = reload(&engine);
        assert!(matches!(
            restarted.cycle(&provider, at(8, 2)).await,
            CycleReport::Waiting { .. }
        ));
        assert!(restarted.notifier().sent().is_empty());
        assert_eq!(provider.sign_calls(), 0);
    }

    fn seeded_attempt(outcome: AttemptOutcome) -> AppState {
        let mut seeded = state(false);
        let entry = PlannedSign {
            kind: SignKind::In,
            theoretical: at(8, 0),
            planned: at(8, 0),
        };
        seeded.record_attempt(SignRef::new(d(2), 0, &entry), at(8, 0), outcome);
        seeded
    }

    #[tokio::test]
    async fn a_confirmed_sign_is_not_reposted_across_cycles_and_restarts() {
        let engine = live();
        let provider = working_days(at(8, 0));
        assert!(matches!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Signed(sign) if sign.id() == entry_id()
        ));
        for minute in 1..6 {
            assert!(matches!(
                engine.cycle(&provider, at(8, minute)).await,
                CycleReport::Waiting {
                    kind: SignKind::Out,
                    ..
                }
            ));
        }
        let restarted = reload(&engine);
        for (hour, minute) in [(8, 6), (8, 10), (12, 0)] {
            assert!(matches!(
                restarted.cycle(&provider, at(hour, minute)).await,
                CycleReport::Waiting {
                    kind: SignKind::Out,
                    ..
                }
            ));
        }
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(engine.notifier().bodies(), ["Entrada registrada 08:00"]);
        assert!(restarted.notifier().sent().is_empty());
        assert_eq!(
            saved(&restarted).attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Confirmed
        );
    }

    #[tokio::test]
    async fn a_confirmed_attempt_that_woffu_does_not_show_blocks_after_restart() {
        let engine = engine_with(seeded_attempt(AttemptOutcome::Confirmed));
        let mut provider = working_days(at(8, 2));
        provider.drop_signs = true;
        assert!(matches!(
            engine.cycle(&provider, at(8, 2)).await,
            CycleReport::Blocked(sign) if sign.id() == entry_id()
        ));
        let restarted = reload(&engine);
        for (hour, minute) in [(8, 3), (9, 30)] {
            assert!(matches!(
                restarted.cycle(&provider, at(hour, minute)).await,
                CycleReport::Blocked(_)
            ));
        }
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(engine.notifier().sent().len(), 1);
        assert!(restarted.notifier().sent().is_empty());
        let state = saved(&restarted);
        assert_eq!(
            state.decision(&entry_id()).unwrap().reason,
            DecisionReason::Unconfirmed
        );
        assert_eq!(
            state.attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Confirmed
        );
    }

    #[tokio::test]
    async fn dry_run_never_posts_across_cycles_and_restarts_then_posts_once_live() {
        let engine = engine_with(state(true));
        let provider = working_days(at(8, 0));
        for minute in 0..4 {
            engine.cycle(&provider, at(8, minute)).await;
        }
        let restarted = reload(&engine);
        for minute in 4..8 {
            restarted.cycle(&provider, at(8, minute)).await;
        }
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(
            engine.notifier().bodies(),
            ["Puntual ficharía ahora: Entrada 08:00"]
        );
        assert!(restarted.notifier().sent().is_empty());
        assert_eq!(
            saved(&restarted).attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::DryRun
        );

        // Switching to live: the dry run did not post, so it posts once.
        let live = reload(&restarted);
        let settings = Settings {
            dry_run: false,
            ..live.settings()
        };
        live.set_settings(settings, at(8, 8)).unwrap();
        assert!(matches!(
            live.cycle(&provider, at(8, 8)).await,
            CycleReport::Signed(_)
        ));
        let live = reload(&live);
        live.cycle(&provider, at(8, 9)).await;
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(
            saved(&live).attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Confirmed
        );
    }

    #[tokio::test]
    async fn every_attempt_outcome_is_handled_after_a_restart() {
        // The exhaustive match forces a decision when an outcome is added.
        for outcome in [
            AttemptOutcome::Confirmed,
            AttemptOutcome::Unconfirmed,
            AttemptOutcome::Rejected,
            AttemptOutcome::DryRun,
        ] {
            let blocks = match outcome {
                AttemptOutcome::Confirmed
                | AttemptOutcome::Unconfirmed
                | AttemptOutcome::Rejected => true,
                AttemptOutcome::DryRun => false,
            };
            let mut provider = working_days(at(8, 2));
            provider.drop_signs = blocks;
            let engine = reload(&engine_with(seeded_attempt(outcome)));
            let first = engine.cycle(&provider, at(8, 2)).await;
            let restarted = reload(&engine);
            let second = restarted.cycle(&provider, at(8, 3)).await;
            if blocks {
                assert!(matches!(first, CycleReport::Blocked(_)), "{outcome:?}");
                assert!(matches!(second, CycleReport::Blocked(_)), "{outcome:?}");
                assert_eq!(provider.sign_calls(), 0, "{outcome:?}");
            } else {
                // A dry run is not a post: a live engine signs it once.
                assert!(matches!(first, CycleReport::Signed(_)), "{outcome:?}");
                assert!(matches!(second, CycleReport::Waiting { .. }), "{outcome:?}");
                assert_eq!(provider.sign_calls(), 1, "{outcome:?}");
            }
        }
    }

    #[tokio::test]
    async fn signs_when_due_and_records_it_as_confirmed() {
        let engine = live();
        let provider = working_days(at(7, 57));
        let report = engine.cycle(&provider, at(7, 57)).await;
        assert!(matches!(report, CycleReport::Waiting { .. }));

        let report = engine.cycle(&provider, at(8, 0)).await;
        assert!(matches!(report, CycleReport::Signed(sign) if sign.id() == entry_id()));
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(engine.notifier().bodies(), ["Entrada registrada 08:00"]);
        let attempt = saved(&engine).attempt(&entry_id()).cloned().unwrap();
        assert_eq!(
            (attempt.at, attempt.outcome),
            (at(8, 0), AttemptOutcome::Confirmed)
        );
        // Next minute: waiting for the exit, nothing posted.
        assert!(matches!(
            engine.cycle(&provider, at(8, 1)).await,
            CycleReport::Waiting { .. }
        ));
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn timed_out_post_that_registered_is_signed() {
        let engine = live();
        let mut provider = working_days(at(8, 0));
        provider.sign_error = Some(network());
        assert!(matches!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Signed(_)
        ));
        assert_eq!(provider.sign_calls(), 1);
        assert!(saved(&engine).pending.is_empty());
    }

    #[tokio::test]
    async fn unconfirmed_sign_is_never_posted_again_across_cycles_and_restarts() {
        let engine = live();
        let mut provider = working_days(at(8, 0));
        provider.sign_error = Some(network());
        provider.drop_signs = true;

        let report = engine.cycle(&provider, at(8, 0)).await;
        assert!(matches!(report, CycleReport::Unconfirmed(sign) if sign.id() == entry_id()));
        for minute in 1..5 {
            assert!(matches!(
                engine.cycle(&provider, at(8, minute)).await,
                CycleReport::Blocked(_)
            ));
        }
        let restarted = reload(&engine);
        assert!(matches!(
            restarted.cycle(&provider, at(8, 6)).await,
            CycleReport::Blocked(_)
        ));
        // Past the catch-up window it still waits for the user.
        assert!(matches!(
            restarted.cycle(&provider, at(9, 30)).await,
            CycleReport::Blocked(_)
        ));

        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(
            engine.notifier().bodies(),
            [
                "No se ha podido confirmar la entrada de las 08:00. Compruébalo en Woffu antes de volver a fichar."
            ]
        );
        assert!(restarted.notifier().sent().is_empty());
        let state = saved(&restarted);
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending[0].reason, DecisionReason::Unconfirmed);
        assert_eq!(
            state.attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Unconfirmed
        );
    }

    #[tokio::test]
    async fn an_attempt_interrupted_before_its_outcome_is_never_reposted() {
        // The ledger says a POST started (written before posting) but the app
        // stopped before the outcome was recorded.
        let mut crashed = state(false);
        let plan_entry = PlannedSign {
            kind: SignKind::In,
            theoretical: at(8, 0),
            planned: at(8, 0),
        };
        crashed.record_attempt(
            SignRef::new(d(2), 0, &plan_entry),
            at(8, 0),
            AttemptOutcome::Unconfirmed,
        );
        let engine = engine_with(crashed);
        let provider = working_days(at(8, 2));

        assert!(matches!(
            engine.cycle(&provider, at(8, 2)).await,
            CycleReport::Blocked(sign) if sign.id() == entry_id()
        ));
        engine.cycle(&provider, at(8, 3)).await;
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(engine.notifier().sent().len(), 1);
        assert_eq!(
            saved(&engine).decision(&entry_id()).unwrap().reason,
            DecisionReason::Unconfirmed
        );
    }

    // Paused time: the timers fire in order of their deadlines, whatever the
    // load on the machine.
    #[tokio::test(start_paused = true)]
    async fn attempt_is_saved_as_unconfirmed_before_the_post() {
        let engine = live();
        let mut provider = working_days(at(8, 0));
        provider.sign_delay = std::time::Duration::from_millis(30);
        let during_post = async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            assert_eq!(provider.sign_calls(), 1, "the POST is in flight");
            saved(&engine).attempt(&entry_id()).map(|a| a.outcome)
        };
        let (report, outcome) =
            tokio::join!(biased; engine.cycle(&provider, at(8, 0)), during_post);
        assert_eq!(outcome, Some(AttemptOutcome::Unconfirmed));
        assert!(matches!(report, CycleReport::Signed(_)));
        assert_eq!(
            saved(&engine).attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Confirmed
        );
    }

    const REJECTED_ENTRY: &str = "Woffu ha rechazado la entrada de las 08:00. Comprueba en Woffu si puedes fichar desde este equipo.";

    /// Woffu answers reads but refuses the sign POST (401/403), e.g. signing
    /// restricted by network or device.
    fn refusing_signs(now: NaiveDateTime) -> FakeProvider {
        let mut provider = working_days(now);
        provider.sign_error = Some(ProviderError::Unauthorized);
        provider.drop_signs = true;
        provider
    }

    #[tokio::test]
    async fn a_sign_refused_while_reads_work_is_a_decision_not_an_expired_session() {
        let engine = live();
        let provider = refusing_signs(at(8, 0));

        assert!(matches!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Rejected(sign) if sign.id() == entry_id()
        ));
        for minute in 1..10 {
            assert!(matches!(
                engine.cycle(&provider, at(8, minute)).await,
                CycleReport::Blocked(_)
            ));
        }
        let restarted = reload(&engine);
        assert!(matches!(
            restarted.cycle(&provider, at(8, 10)).await,
            CycleReport::Blocked(_)
        ));

        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(engine.notifier().bodies(), [REJECTED_ENTRY]);
        assert!(restarted.notifier().sent().is_empty());
        let state = saved(&restarted);
        assert_eq!(state.session_expired_at, None);
        assert_eq!(
            state.decision(&entry_id()).unwrap().reason,
            DecisionReason::Rejected
        );
        assert_eq!(
            state.attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Rejected
        );
        assert_eq!(restarted.snapshot().plan[0].status, EntryStatus::Rejected);
    }

    #[tokio::test]
    async fn a_manual_sign_refused_by_woffu_is_not_a_session_expiry() {
        let engine = live();
        let provider = refusing_signs(at(7, 40));
        assert_eq!(
            engine.sign_now(&provider, at(7, 40)).await,
            SignNowOutcome::Failed {
                error: ErrorKind::SignRejected
            }
        );
        let state = saved(&engine);
        assert_eq!(state.session_expired_at, None);
        assert_eq!(
            state.attempt("2026-12-02T07:40-in-manual").unwrap().outcome,
            AttemptOutcome::Rejected
        );
        assert!(engine.notifier().sent().is_empty(), "the tray reports it");
        // The planned entry is a sign of its own: tried once, then left to the user.
        assert!(matches!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Rejected(sign) if sign.id() == entry_id()
        ));
        assert!(matches!(
            engine.cycle(&provider, at(8, 1)).await,
            CycleReport::Blocked(_)
        ));
        assert_eq!(provider.sign_calls(), 2);
        assert_eq!(engine.notifier().bodies(), [REJECTED_ENTRY]);
    }

    #[tokio::test]
    async fn resolving_a_decision_that_woffu_refuses_keeps_it_with_a_note() {
        let engine = live();
        let provider = refusing_signs(at(9, 30));
        engine.cycle(&provider, at(9, 30)).await;
        assert_eq!(engine.notifier().sent().len(), 1, "catch-up decision");
        assert_eq!(
            engine
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(9, 31))
                .await,
            ResolveOutcome::Failed {
                error: ErrorKind::SignRejected
            }
        );
        let state = saved(&engine);
        let decision = state.decision(&entry_id()).unwrap();
        assert_eq!(decision.reason, DecisionReason::Rejected);
        assert_eq!(
            decision.note.as_deref(),
            Some("Woffu ha rechazado el fichaje enviado a las 09:31.")
        );
        assert_eq!(state.session_expired_at, None);
        assert_eq!(engine.notifier().sent().len(), 1);
        assert_eq!(provider.sign_calls(), 1);
    }

    /// The session expired between the read and the sign POST: the POST gets
    /// a 401 and so does the read that follows.
    fn expiring_session(now: NaiveDateTime) -> FakeProvider {
        let mut provider = refusing_signs(now);
        provider.reads_fail_after_sign = Some(ProviderError::Unauthorized);
        provider
    }

    /// The user signs in again: reads and signs work from now on.
    fn sign_in_again(provider: &mut FakeProvider) {
        provider.fail_reads(None);
        provider.reads_fail_after_sign = None;
        provider.sign_error = None;
        provider.drop_signs = false;
    }

    #[tokio::test]
    async fn a_sign_401_followed_by_a_401_read_is_an_expired_session() {
        let engine = live();
        let mut provider = expiring_session(at(8, 0));

        assert_eq!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::SessionExpired
        );
        assert_eq!(engine.notifier().bodies(), [SESSION_EXPIRED_MESSAGE]);
        let state = saved(&engine);
        assert!(state.session_expired_at.is_some());
        // Never a silent permanent refusal: the attempt still blocks the
        // automatic flow and the user has a decision to resolve.
        assert_eq!(
            state.attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Unconfirmed
        );
        assert_eq!(
            state.decision(&entry_id()).unwrap().reason,
            DecisionReason::Unconfirmed
        );
        // Neither later cycles nor a restart post it again, signed in or not.
        assert_eq!(
            engine.cycle(&provider, at(8, 1)).await,
            CycleReport::SessionExpired
        );
        sign_in_again(&mut provider);
        let restarted = reload(&engine);
        assert!(matches!(
            restarted.cycle(&provider, at(8, 2)).await,
            CycleReport::Blocked(_)
        ));
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(engine.notifier().sent().len(), 1, "expiry notified once");
        // The user resolves the decision after signing in.
        assert_eq!(
            restarted
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(8, 3))
                .await,
            ResolveOutcome::Signed
        );
        assert_eq!(provider.sign_calls(), 2);
        assert_eq!(saved(&restarted).session_expired_at, None);
    }

    #[tokio::test]
    async fn a_manual_sign_401_followed_by_a_401_read_is_an_expired_session() {
        let engine = live();
        let mut provider = expiring_session(at(7, 40));
        assert_eq!(
            engine.sign_now(&provider, at(7, 40)).await,
            SignNowOutcome::Failed {
                error: ErrorKind::SessionExpired
            }
        );
        assert_eq!(engine.notifier().bodies(), [SESSION_EXPIRED_MESSAGE]);
        assert!(saved(&engine).session_expired_at.is_some());
        assert_eq!(provider.sign_calls(), 1);

        sign_in_again(&mut provider);
        assert!(matches!(
            engine.sign_now(&provider, at(7, 41)).await,
            SignNowOutcome::Signed { .. }
        ));
        assert_eq!(provider.sign_calls(), 2);
    }

    #[tokio::test]
    async fn resolving_a_decision_with_an_expired_session_keeps_it() {
        let engine = live();
        let provider = expiring_session(at(9, 30));
        // Reads fail only after the first sign: the catch-up decision is raised.
        engine.cycle(&provider, at(9, 30)).await;
        assert_eq!(engine.notifier().sent().len(), 1, "catch-up decision");
        assert_eq!(
            engine
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(9, 31))
                .await,
            ResolveOutcome::Failed {
                error: ErrorKind::SessionExpired
            }
        );
        let state = saved(&engine);
        assert!(state.decision(&entry_id()).is_some());
        assert!(state.session_expired_at.is_some());
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(
            engine.notifier().bodies().last().map(String::as_str),
            Some(SESSION_EXPIRED_MESSAGE)
        );
    }

    #[tokio::test]
    async fn a_sign_401_with_an_unreadable_follow_up_is_still_rejected() {
        let engine = live();
        let mut provider = refusing_signs(at(8, 0));
        provider.reads_fail_after_sign = Some(network());
        assert!(matches!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Rejected(_)
        ));
        let state = saved(&engine);
        assert_eq!(
            state.attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Rejected
        );
        assert_eq!(state.session_expired_at, None);
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn a_sign_401_that_was_registered_anyway_is_confirmed() {
        let engine = live();
        let mut provider = working_days(at(8, 0));
        provider.sign_error = Some(ProviderError::Unauthorized);
        assert!(matches!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Signed(_)
        ));
        let state = saved(&engine);
        assert_eq!(
            state.attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Confirmed
        );
        assert_eq!(state.session_expired_at, None);
        assert!(state.pending.is_empty());
        assert_eq!(engine.notifier().bodies(), ["Entrada registrada 08:00"]);
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_cycle_that_waited_for_another_sign_reads_the_time_after_waiting() {
        // A slow manual sign holds the signing lock from 08:05 until 09:40.
        // The cycle that waited for it must not post the 08:00 entry at 09:40
        // as if it were still 08:05: its catch-up window has passed.
        let engine = live();
        let provider = working_days(at(9, 40));
        let clock = Mutex::new(at(8, 5));
        let clock = &clock;
        let signing = engine.signing.lock().await;
        let slow_sign = async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            *clock.lock().unwrap() = at(9, 40);
            drop(signing);
        };
        let (report, ()) = tokio::join!(
            engine.cycle_with(&provider, || *clock.lock().unwrap()),
            slow_sign
        );
        assert_eq!(report, CycleReport::AwaitingDecision(vec![entry_id()]));
        assert_eq!(provider.sign_calls(), 0);
    }

    #[tokio::test]
    async fn catch_up_raises_one_decision_per_sign_across_cycles_and_restarts() {
        let engine = live();
        let provider = working_days(at(9, 30));
        assert_eq!(
            engine.cycle(&provider, at(9, 30)).await,
            CycleReport::AwaitingDecision(vec![entry_id()])
        );
        engine.cycle(&provider, at(9, 31)).await;
        // Signed in by hand later, and still inside once the exit window passed.
        let provider = provider.with_registered(d(2), &[(9, 40, SignKind::In)]);
        let restarted = reload(&engine);
        assert_eq!(
            restarted.cycle(&provider, at(17, 15)).await,
            CycleReport::AwaitingDecision(vec![exit_id()])
        );
        restarted.cycle(&provider, at(17, 16)).await;
        let again = reload(&restarted);
        again.cycle(&provider, at(17, 17)).await;

        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(
            engine.notifier().bodies(),
            ["No se ha fichado la entrada de las 08:00 a su hora. Decide en Puntual qué hacer."]
        );
        assert_eq!(
            restarted.notifier().bodies(),
            ["No se ha fichado la salida de las 17:00 a su hora. Decide en Puntual qué hacer."]
        );
        assert!(again.notifier().sent().is_empty());
        let pending = saved(&again).pending;
        assert_eq!(pending.len(), 1, "the entry was settled by the 09:40 sign");
        assert_eq!(
            (pending[0].id.clone(), pending[0].reason),
            (exit_id(), DecisionReason::CatchUp)
        );
    }

    #[tokio::test]
    async fn todays_decision_clears_once_the_sign_shows_up_in_woffu() {
        let engine = live();
        let provider = working_days(at(9, 30));
        engine.cycle(&provider, at(9, 30)).await;
        assert_eq!(saved(&engine).pending.len(), 1);
        // The user signs in Woffu directly.
        let provider = provider.with_signs(d(2), 1);
        engine.cycle(&provider, at(9, 40)).await;
        assert!(saved(&engine).pending.is_empty());
    }

    #[tokio::test]
    async fn paused_day_never_signs() {
        let mut paused = state(false);
        paused.settings.paused_on = Some(d(2));
        let engine = engine_with(paused);
        let provider = working_days(at(8, 0));
        assert_eq!(engine.cycle(&provider, at(8, 0)).await, CycleReport::Paused);
        assert_eq!(provider.sign_calls(), 0);
        assert!(engine.notifier().sent().is_empty());
        assert!(engine.snapshot().paused);

        // The pause is for that day only.
        let tomorrow = working_days(on(3, 8, 0));
        assert!(matches!(
            engine.cycle(&tomorrow, on(3, 8, 0)).await,
            CycleReport::Signed(_)
        ));
        assert_eq!(tomorrow.sign_calls(), 1);
        assert!(!engine.snapshot().paused);
    }

    #[tokio::test]
    async fn pause_and_resume_today_are_persisted() {
        let engine = live();
        engine.set_paused_today(true, at(7, 0));
        assert_eq!(saved(&engine).settings.paused_on, Some(d(2)));
        let provider = working_days(at(8, 0));
        assert_eq!(engine.cycle(&provider, at(8, 0)).await, CycleReport::Paused);
        engine.set_paused_today(false, at(8, 1));
        assert_eq!(saved(&engine).settings.paused_on, None);
        assert!(matches!(
            engine.cycle(&provider, at(8, 2)).await,
            CycleReport::Signed(_)
        ));
    }

    #[tokio::test]
    async fn non_working_day_is_reported_without_signing() {
        let engine = live();
        let provider = FakeProvider::new(
            vec![CalendarDay {
                date: d(2),
                has_holiday: true,
                holiday_names: vec!["Festivo local".into()],
                ..Default::default()
            }],
            at(8, 0),
        );
        assert_eq!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::NonWorking(DayStatus::Holiday(vec!["Festivo local".into()]))
        );
        assert_eq!(provider.sign_calls(), 0);
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.day, Some(DayKind::Holiday));
        assert_eq!(snapshot.day_names, ["Festivo local"]);
        assert!(snapshot.plan.is_empty() && snapshot.next_sign.is_none());
    }

    #[tokio::test]
    async fn expired_session_is_notified_once_until_a_cycle_succeeds() {
        let engine = live();
        let provider = working_days(at(7, 0));
        provider.fail_reads(Some(ProviderError::Unauthorized));
        assert_eq!(
            engine.cycle(&provider, at(7, 0)).await,
            CycleReport::SessionExpired
        );
        assert_eq!(
            engine.cycle(&provider, at(7, 1)).await,
            CycleReport::SessionExpired
        );
        assert_eq!(
            reload(&engine).cycle(&provider, at(7, 2)).await,
            CycleReport::SessionExpired
        );
        assert_eq!(engine.notifier().bodies(), [SESSION_EXPIRED_MESSAGE]);
        assert_eq!(saved(&engine).session_expired_at, Some(at(7, 0)));
        assert!(engine.snapshot().session_expired);
        assert_eq!(
            engine.snapshot().last_error,
            Some(ErrorKind::SessionExpired)
        );

        provider.fail_reads(None);
        assert!(matches!(
            engine.cycle(&provider, at(7, 3)).await,
            CycleReport::Waiting { .. }
        ));
        assert_eq!(saved(&engine).session_expired_at, None);
        assert!(!engine.snapshot().session_expired);
        assert_eq!(engine.snapshot().last_error, None);

        provider.fail_reads(Some(ProviderError::Unauthorized));
        engine.cycle(&provider, at(7, 4)).await;
        assert_eq!(engine.notifier().sent().len(), 2);
    }

    #[tokio::test]
    async fn network_errors_are_reported_without_notifications() {
        let engine = live();
        let provider = working_days(at(8, 0));
        provider.fail_reads(Some(network()));
        for minute in 0..3 {
            assert_eq!(
                engine.cycle(&provider, at(8, minute)).await,
                CycleReport::Failed(network())
            );
        }
        assert!(engine.notifier().sent().is_empty());
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(engine.snapshot().last_error, Some(ErrorKind::Network));
    }

    #[tokio::test]
    async fn saving_prunes_entries_older_than_two_weeks() {
        let mut old = state(false);
        let plan_entry = PlannedSign {
            kind: SignKind::In,
            theoretical: on(1, 8, 0) - Duration::days(20),
            planned: on(1, 8, 0) - Duration::days(20),
        };
        let stale = SignRef::new(d(1) - Duration::days(20), 0, &plan_entry);
        old.raise_decision(stale, DecisionReason::Missed, on(1, 9, 0));
        let engine = engine_with(old);
        engine.cycle(&working_days(at(8, 0)), at(8, 0)).await;
        let state = saved(&engine);
        assert!(state.pending.is_empty() && state.notified.is_empty());
    }

    // --- missed signs ------------------------------------------------------

    fn missed_fixture(now: NaiveDateTime) -> FakeProvider {
        // Yesterday only the entry was signed; today nothing yet.
        working_days(now).with_signs(d(1), 1)
    }

    #[tokio::test]
    async fn missed_signs_are_notified_once_and_persisted() {
        let engine = live();
        let provider = missed_fixture(at(8, 20));
        let yesterday_exit = "2026-12-01T17:00-out".to_string();

        let report = engine.check_missed(&provider, at(8, 20)).await.unwrap();
        assert_eq!(
            report,
            MissedReport {
                raised: vec![yesterday_exit.clone(), entry_id()],
                missing: 2
            }
        );
        assert_eq!(
            engine.notifier().bodies(),
            [
                "Falta la salida de las 17:00 del 01/12.",
                "Falta la entrada de las 08:00 de hoy."
            ]
        );
        let again = engine.check_missed(&provider, at(9, 20)).await.unwrap();
        assert!(again.raised.is_empty());
        assert_eq!(again.missing, 2);
        let restarted = reload(&engine);
        restarted.check_missed(&provider, at(10, 20)).await.unwrap();
        assert!(restarted.notifier().sent().is_empty());

        let pending = saved(&restarted).pending;
        assert_eq!(pending.len(), 2);
        assert!(pending.iter().all(|p| p.reason == DecisionReason::Missed));
        assert_eq!(provider.sign_calls(), 0);
    }

    #[tokio::test]
    async fn a_decision_raised_by_the_cycle_is_not_raised_again_as_missed() {
        let engine = live();
        let provider = working_days(at(9, 30)).with_signs(d(1), 2);
        engine.cycle(&provider, at(9, 30)).await;
        let report = engine.check_missed(&provider, at(9, 31)).await.unwrap();
        assert!(report.raised.is_empty());
        assert_eq!(engine.notifier().sent().len(), 1);
        assert_eq!(saved(&engine).pending.len(), 1);
    }

    #[tokio::test]
    async fn an_ignored_missed_sign_does_not_come_back() {
        let engine = live();
        let provider = missed_fixture(at(8, 20));
        engine.check_missed(&provider, at(8, 20)).await.unwrap();
        assert_eq!(
            engine
                .resolve(
                    &provider,
                    "2026-12-01T17:00-out",
                    Resolution::Ignore,
                    at(8, 21)
                )
                .await,
            ResolveOutcome::Ignored
        );
        engine.check_missed(&provider, at(9, 20)).await.unwrap();
        let pending = saved(&engine).pending;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, entry_id());
        assert_eq!(engine.notifier().sent().len(), 2);
    }

    #[tokio::test]
    async fn missed_check_skips_today_when_paused() {
        let mut paused = state(false);
        paused.settings.paused_on = Some(d(2));
        let engine = engine_with(paused);
        let report = engine
            .check_missed(&missed_fixture(at(8, 20)), at(8, 20))
            .await
            .unwrap();
        assert_eq!(report.raised, ["2026-12-01T17:00-out"]);
    }

    #[tokio::test]
    async fn missed_check_reports_an_expired_session_once() {
        let engine = live();
        let provider = missed_fixture(at(8, 20));
        provider.fail_reads(Some(ProviderError::Unauthorized));
        assert_eq!(
            engine.check_missed(&provider, at(8, 20)).await,
            Err(ErrorKind::SessionExpired)
        );
        assert_eq!(
            engine.check_missed(&provider, at(9, 20)).await,
            Err(ErrorKind::SessionExpired)
        );
        assert_eq!(engine.notifier().bodies(), [SESSION_EXPIRED_MESSAGE]);
    }

    // --- resolving decisions -----------------------------------------------

    #[tokio::test]
    async fn sign_now_on_a_decision_posts_once_and_removes_it() {
        let engine = live();
        let provider = working_days(at(9, 31));
        engine.cycle(&provider, at(9, 30)).await;
        assert_eq!(
            engine
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(9, 31))
                .await,
            ResolveOutcome::Signed
        );
        assert_eq!(provider.sign_calls(), 1);
        let state = saved(&engine);
        assert!(state.pending.is_empty());
        assert_eq!(
            state.attempt(&entry_id()).unwrap().outcome,
            AttemptOutcome::Confirmed
        );
        assert_eq!(
            engine.notifier().bodies().last().unwrap(),
            "Entrada registrada 09:31"
        );
        assert_eq!(
            engine
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(9, 32))
                .await,
            ResolveOutcome::NotFound
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn sign_now_on_a_decision_that_stays_unconfirmed_keeps_it_with_a_note() {
        let engine = live();
        let mut provider = working_days(at(9, 31));
        provider.drop_signs = true;
        engine.cycle(&provider, at(9, 30)).await;
        assert_eq!(
            engine
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(9, 31))
                .await,
            ResolveOutcome::Unconfirmed
        );
        assert_eq!(provider.sign_calls(), 1);
        let decision = saved(&engine).decision(&entry_id()).cloned().unwrap();
        assert_eq!(decision.reason, DecisionReason::Unconfirmed);
        assert_eq!(
            decision.note.as_deref(),
            Some("Fichaje enviado a las 09:31 sin confirmar. Compruébalo en Woffu.")
        );
        // The scheduler leaves it to the user.
        assert!(matches!(
            engine.cycle(&provider, at(9, 32)).await,
            CycleReport::Blocked(_)
        ));
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn sign_now_on_a_decision_in_dry_run_posts_nothing() {
        let engine = engine_with(state(true));
        let provider = working_days(at(9, 31));
        engine.cycle(&provider, at(9, 30)).await;
        assert_eq!(
            engine
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(9, 31))
                .await,
            ResolveOutcome::WouldSign
        );
        assert_eq!(provider.sign_calls(), 0);
        assert!(saved(&engine).pending.is_empty());
        assert_eq!(
            engine.notifier().bodies().last().unwrap(),
            "Puntual ficharía ahora: Entrada 09:31"
        );
    }

    #[tokio::test]
    async fn sign_now_refuses_another_day() {
        let engine = live();
        let provider = missed_fixture(at(8, 20));
        engine.check_missed(&provider, at(8, 20)).await.unwrap();
        assert_eq!(
            engine
                .resolve(
                    &provider,
                    "2026-12-01T17:00-out",
                    Resolution::SignNow,
                    at(8, 21)
                )
                .await,
            ResolveOutcome::NotToday
        );
        assert_eq!(provider.sign_calls(), 0);
        assert!(saved(&engine).decision("2026-12-01T17:00-out").is_some());
    }

    #[tokio::test]
    async fn sign_now_skips_a_sign_already_in_woffu() {
        let engine = live();
        let provider = working_days(at(9, 30));
        engine.cycle(&provider, at(9, 30)).await;
        let provider = provider.with_signs(d(2), 1);
        assert_eq!(
            engine
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(9, 31))
                .await,
            ResolveOutcome::AlreadyRegistered
        );
        assert_eq!(provider.sign_calls(), 0);
        assert!(saved(&engine).pending.is_empty());
    }

    #[tokio::test]
    async fn sign_now_refuses_a_later_sign_while_an_earlier_one_is_missing() {
        let mut decided = state(false);
        decided.raise_decision(
            SignRef::new(
                d(2),
                0,
                &PlannedSign {
                    kind: SignKind::In,
                    theoretical: at(8, 0),
                    planned: at(8, 0),
                },
            ),
            DecisionReason::CatchUp,
            at(17, 15),
        );
        decided.raise_decision(exit_ref(), DecisionReason::CatchUp, at(17, 15));
        let engine = engine_with(decided);
        let provider = working_days(at(17, 16));
        assert_eq!(
            engine
                .resolve(&provider, &exit_id(), Resolution::SignNow, at(17, 16))
                .await,
            ResolveOutcome::OutOfOrder
        );
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(
            engine
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(17, 16))
                .await,
            ResolveOutcome::Signed
        );
        assert_eq!(
            engine
                .resolve(&provider, &exit_id(), Resolution::SignNow, at(17, 17))
                .await,
            ResolveOutcome::Signed
        );
        assert_eq!(provider.sign_calls(), 2);
    }

    #[tokio::test]
    async fn resolving_an_unknown_decision_is_not_found() {
        let engine = live();
        let provider = working_days(at(9, 0));
        assert_eq!(
            engine
                .resolve(&provider, "nope", Resolution::Ignore, at(9, 0))
                .await,
            ResolveOutcome::NotFound
        );
        assert_eq!(
            engine
                .resolve(&provider, "nope", Resolution::SignNow, at(9, 0))
                .await,
            ResolveOutcome::NotFound
        );
        assert_eq!(provider.sign_calls(), 0);
    }

    // --- manual sign -------------------------------------------------------

    #[tokio::test]
    async fn manual_sign_posts_once_and_verifies() {
        let engine = live();
        let provider = working_days(at(7, 40));
        assert_eq!(
            engine.sign_now(&provider, at(7, 40)).await,
            SignNowOutcome::Signed {
                kind: SignKind::In,
                at: at(7, 40)
            }
        );
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(engine.notifier().bodies(), ["Entrada registrada 07:40"]);
        // The scheduler sees the entry done and waits for the exit.
        assert!(matches!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Waiting {
                kind: SignKind::Out,
                ..
            }
        ));
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn manual_sign_that_is_not_confirmed_becomes_a_decision() {
        let engine = live();
        let mut provider = working_days(at(7, 40));
        provider.drop_signs = true;
        provider.sign_error = Some(network());
        assert_eq!(
            engine.sign_now(&provider, at(7, 40)).await,
            SignNowOutcome::Unconfirmed { kind: SignKind::In }
        );
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(
            saved(&engine)
                .decision("2026-12-02T07:40-in-manual")
                .unwrap()
                .reason,
            DecisionReason::Unconfirmed
        );
        // While that entry may still show up, the 08:00 entry is not posted.
        assert!(matches!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Blocked(_)
        ));
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(saved(&engine).pending.len(), 1);
    }

    #[tokio::test]
    async fn manual_sign_outside_the_plan_that_is_not_confirmed_becomes_a_decision() {
        let engine = live();
        // No calendar: a non-working day, so the sign is not in any plan.
        let mut provider = FakeProvider::new(Vec::new(), at(7, 40));
        provider.drop_signs = true;
        provider.sign_error = Some(network());
        assert_eq!(
            engine.sign_now(&provider, at(7, 40)).await,
            SignNowOutcome::Unconfirmed { kind: SignKind::In }
        );
        assert_eq!(provider.sign_calls(), 1);
        assert_eq!(
            engine.notifier().bodies(),
            [
                "No se ha podido confirmar la entrada de las 07:40. Compruébalo en Woffu antes de volver a fichar."
            ]
        );
        let state = saved(&engine);
        let manual = "2026-12-02T07:40-in-manual";
        let decision = state.decision(manual).expect("a pending decision");
        assert_eq!(decision.reason, DecisionReason::Unconfirmed);
        assert_eq!((decision.sign.index, decision.sign.kind), (0, SignKind::In));
        assert_eq!(
            decision.note.as_deref(),
            Some("Fichaje enviado a las 07:40 sin confirmar. Compruébalo en Woffu.")
        );
        assert_eq!(
            state.attempt(manual).unwrap().outcome,
            AttemptOutcome::Unconfirmed
        );
        assert_eq!(engine.snapshot().pending_count, 1);
    }

    #[tokio::test]
    async fn manual_sign_not_confirmed_on_a_sign_with_a_decision_is_still_notified() {
        let mut decided = state(false);
        let manual = SignRef {
            date: d(2),
            index: 0,
            kind: SignKind::In,
            theoretical: at(8, 31),
            planned: at(8, 31),
            manual: true,
        };
        decided.raise_decision(manual, DecisionReason::CatchUp, at(8, 31));
        let engine = engine_with(decided);
        let mut provider = working_days(at(8, 31));
        provider.drop_signs = true;
        provider.sign_error = Some(network());

        assert_eq!(
            engine.sign_now(&provider, at(8, 31)).await,
            SignNowOutcome::Unconfirmed { kind: SignKind::In }
        );
        assert_eq!(
            engine.notifier().bodies(),
            [
                "No se ha podido confirmar la entrada de las 08:31. Compruébalo en Woffu antes de volver a fichar."
            ]
        );
        let decision = saved(&engine).decision(&manual.id()).cloned().unwrap();
        assert_eq!(decision.reason, DecisionReason::Unconfirmed);
        assert_eq!(
            decision.note.as_deref(),
            Some("Fichaje enviado a las 08:31 sin confirmar. Compruébalo en Woffu.")
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn every_manual_sign_with_an_expired_session_is_answered() {
        let engine = live();
        let provider = working_days(at(7, 40));
        provider.fail_reads(Some(ProviderError::Unauthorized));
        let expired = SignNowOutcome::Failed {
            error: ErrorKind::SessionExpired,
        };
        assert_eq!(engine.sign_now(&provider, at(7, 40)).await, expired);
        // A scheduled cycle does not repeat the notice...
        engine.cycle(&provider, at(7, 41)).await;
        // ...but a click on "Fichar ahora" always gets an answer.
        assert_eq!(engine.sign_now(&provider, at(7, 42)).await, expired);
        assert_eq!(
            engine.notifier().bodies(),
            [SESSION_EXPIRED_MESSAGE, SESSION_EXPIRED_MESSAGE]
        );
        assert_eq!(provider.sign_calls(), 0);
    }

    #[tokio::test]
    async fn manual_sign_in_dry_run_posts_nothing() {
        let engine = engine_with(state(true));
        let provider = working_days(at(7, 40));
        assert_eq!(
            engine.sign_now(&provider, at(7, 40)).await,
            SignNowOutcome::WouldSign { kind: SignKind::In }
        );
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(
            engine.notifier().bodies(),
            ["Puntual ficharía ahora: Entrada 07:40"]
        );
    }

    #[tokio::test]
    async fn manual_sign_with_an_expired_session_fails_and_notifies_once() {
        let engine = live();
        let provider = working_days(at(7, 40));
        provider.fail_reads(Some(ProviderError::Unauthorized));
        assert_eq!(
            engine.sign_now(&provider, at(7, 40)).await,
            SignNowOutcome::Failed {
                error: ErrorKind::SessionExpired
            }
        );
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(engine.notifier().bodies(), [SESSION_EXPIRED_MESSAGE]);
    }

    // Paused time: the timers fire in order of their deadlines, whatever the
    // load on the machine.
    #[tokio::test(start_paused = true)]
    async fn concurrent_manual_and_scheduled_signs_post_once() {
        for manual_first in [false, true] {
            let engine = live();
            let mut provider = working_days(at(8, 0));
            provider.sign_delay = std::time::Duration::from_millis(30);
            let (cycle, manual) = if manual_first {
                let (manual, cycle) = tokio::join!(
                    biased;
                    engine.sign_now(&provider, at(8, 0)),
                    engine.cycle(&provider, at(8, 0))
                );
                (cycle, manual)
            } else {
                tokio::join!(
                    biased;
                    engine.cycle(&provider, at(8, 0)),
                    engine.sign_now(&provider, at(8, 0))
                )
            };
            assert_eq!(provider.sign_calls(), 1, "manual first: {manual_first}");
            assert_eq!(provider.signs.lock().unwrap()[&d(2)].len(), 1);
            if manual_first {
                assert!(matches!(manual, SignNowOutcome::Signed { .. }));
                assert!(matches!(cycle, CycleReport::Waiting { .. }), "{cycle:?}");
            } else {
                assert!(matches!(cycle, CycleReport::Signed(_)));
                assert_eq!(manual, SignNowOutcome::Busy);
            }
        }
    }

    #[tokio::test]
    async fn a_manual_sign_while_a_cycle_holds_the_lock_is_busy_and_posts_nothing() {
        let engine = live();
        let provider = working_days(at(8, 0));
        let before = saved(&engine);
        let _cycle_is_reading = engine.signing.lock().await;
        assert_eq!(
            engine.sign_now(&provider, at(8, 0)).await,
            SignNowOutcome::Busy
        );
        assert_eq!(provider.sign_calls(), 0);
        assert!(engine.notifier().sent().is_empty());
        assert_eq!(saved(&engine), before, "no attempt was persisted");
    }

    #[tokio::test]
    async fn a_sign_whose_attempt_could_not_be_saved_is_not_posted() {
        let engine = live();
        let provider = working_days(at(8, 0));
        engine
            .store()
            .fail_saves(Some(StateError::Io("write: disk full".into())));

        assert_eq!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::StorageFailed
        );
        assert_eq!(
            engine.cycle(&provider, at(8, 1)).await,
            CycleReport::StorageFailed
        );
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(engine.notifier().bodies(), [STORAGE_FAILED_MESSAGE]);
        assert_eq!(engine.snapshot().last_error, Some(ErrorKind::Storage));
        assert_eq!(saved(&engine).attempt(&entry_id()), None);

        // Once saving works again, the sign goes out normally.
        engine.store().fail_saves(None);
        assert!(matches!(
            engine.cycle(&provider, at(8, 2)).await,
            CycleReport::Signed(_)
        ));
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn a_manual_sign_whose_attempt_could_not_be_saved_is_not_posted() {
        let engine = live();
        let provider = working_days(at(7, 40));
        engine
            .store()
            .fail_saves(Some(StateError::Io("write: disk full".into())));
        assert_eq!(
            engine.sign_now(&provider, at(7, 40)).await,
            SignNowOutcome::Failed {
                error: ErrorKind::Storage
            }
        );
        let mut decided = state(false);
        let sign = SignRef::new(
            d(2),
            0,
            &PlannedSign {
                kind: SignKind::In,
                theoretical: at(8, 0),
                planned: at(8, 0),
            },
        );
        decided.raise_decision(sign, DecisionReason::CatchUp, at(8, 30));
        let decider = engine_with(decided);
        decider
            .store()
            .fail_saves(Some(StateError::Io("write: disk full".into())));
        assert_eq!(
            decider
                .resolve(&provider, &entry_id(), Resolution::SignNow, at(9, 0))
                .await,
            ResolveOutcome::Failed {
                error: ErrorKind::Storage
            }
        );
        assert_eq!(provider.sign_calls(), 0);
    }

    const IN: SignKind = SignKind::In;
    const OUT: SignKind = SignKind::Out;

    fn ledger_ids(engine: &TestEngine) -> Vec<String> {
        saved(engine).attempts.into_iter().map(|a| a.id).collect()
    }

    fn with_breaks(mut state: AppState) -> AppState {
        state.settings.sign_breaks = true;
        state
    }

    #[tokio::test]
    async fn a_manual_sign_never_takes_the_place_of_a_planned_sign() {
        let engine = live();
        let mut provider = working_days(at(13, 21)).with_registered(d(2), &[(8, 5, IN)]);
        assert_eq!(
            engine.sign_now(&provider, at(13, 21)).await,
            SignNowOutcome::Signed {
                kind: OUT,
                at: at(13, 21)
            }
        );
        provider.sign_at = at(13, 22);
        assert_eq!(
            engine.sign_now(&provider, at(13, 22)).await,
            SignNowOutcome::Signed {
                kind: IN,
                at: at(13, 22)
            }
        );
        assert_eq!(
            ledger_ids(&engine),
            ["2026-12-02T13:21-out-manual", "2026-12-02T13:22-in-manual"]
        );
        assert_eq!(
            engine.cycle(&provider, at(13, 23)).await,
            CycleReport::Waiting {
                at: at(17, 0),
                kind: OUT
            }
        );
        let snapshot = engine.snapshot();
        let woffu = |at, kind| WoffuSign { at, kind };
        assert_eq!(
            snapshot.woffu_signs,
            [
                woffu(at(8, 5), IN),
                woffu(at(13, 21), OUT),
                woffu(at(13, 22), IN)
            ]
        );
        assert_eq!(snapshot.theoretical_minutes, Some(480));
        assert_eq!(
            statuses(&snapshot),
            [EntryStatus::NotNeeded, EntryStatus::Planned]
        );
        assert_eq!(snapshot.next_sign.map(|e| e.kind), Some(OUT));

        provider.sign_at = at(17, 2);
        assert!(matches!(
            engine.cycle(&provider, at(17, 2)).await,
            CycleReport::Signed(sign) if sign.id() == exit_id()
        ));
        assert_eq!(provider.sign_calls(), 3);
        let woffu = provider.signs.lock().unwrap()[&d(2)].clone();
        assert_eq!(woffu.last().map(|s| (s.at, s.kind)), Some((at(17, 2), OUT)));
        assert!(matches!(
            engine.cycle(&provider, at(17, 3)).await,
            CycleReport::Complete
        ));
        assert_eq!(provider.sign_calls(), 3);
        let snapshot = engine.snapshot();
        assert_eq!(
            statuses(&snapshot),
            [EntryStatus::NotNeeded, EntryStatus::Done]
        );
        assert_eq!(snapshot.woffu_signs.len(), 4);
        assert_eq!(snapshot.next_sign, None);
    }

    fn statuses(snapshot: &StatusSnapshot) -> Vec<EntryStatus> {
        snapshot.plan.iter().map(|e| e.status).collect()
    }

    #[tokio::test]
    async fn snapshot_keeps_a_due_sign_that_is_still_needed_or_decided_as_planned() {
        // Due and still needed, before the cycle signs it.
        let engine = live();
        let provider = working_days(at(8, 0));
        engine.cycle(&provider, at(7, 59)).await;
        engine
            .store()
            .fail_saves(Some(StateError::Io("disk full".into())));
        engine.cycle(&provider, at(8, 0)).await;
        assert_eq!(
            statuses(&engine.snapshot()),
            [EntryStatus::Planned, EntryStatus::Planned]
        );

        // Past its window with a catch-up decision.
        let engine = live();
        engine.cycle(&working_days(at(9, 30)), at(9, 30)).await;
        assert_eq!(
            statuses(&engine.snapshot()),
            [EntryStatus::Planned, EntryStatus::Planned]
        );

        // Signed by hand in Woffu: nothing was needed from Puntual.
        let engine = live();
        let provider = working_days(at(9, 30)).with_registered(d(2), &[(7, 50, IN)]);
        engine.cycle(&provider, at(9, 30)).await;
        let snapshot = engine.snapshot();
        assert_eq!(
            statuses(&snapshot),
            [EntryStatus::NotNeeded, EntryStatus::Planned]
        );
        assert_eq!(snapshot.next_sign.map(|e| e.kind), Some(OUT));
    }

    #[tokio::test]
    async fn a_manual_exit_before_the_planned_one_is_never_signed_again() {
        let engine = live();
        let provider = working_days(at(16, 0)).with_registered(d(2), &[(8, 0, IN)]);
        assert!(matches!(
            engine.sign_now(&provider, at(16, 0)).await,
            SignNowOutcome::Signed { kind: OUT, .. }
        ));
        assert_eq!(
            engine.cycle(&provider, at(17, 2)).await,
            CycleReport::Complete
        );
        assert_eq!(provider.sign_calls(), 1);
        assert!(saved(&engine).pending.is_empty());
    }

    #[tokio::test]
    async fn a_break_return_is_not_signed_after_the_user_left_by_hand() {
        let engine = engine_with(with_breaks(state(false)));
        let provider = working_days(at(13, 0)).with_registered(d(2), &[(8, 0, IN)]);
        engine.sign_now(&provider, at(13, 0)).await;
        assert_eq!(
            engine.cycle(&provider, at(14, 1)).await,
            CycleReport::Waiting {
                at: at(15, 0),
                kind: IN
            }
        );
        assert_eq!(
            engine.cycle(&provider, at(15, 1)).await,
            CycleReport::Waiting {
                at: at(17, 0),
                kind: OUT
            }
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn a_break_return_is_signed_after_puntual_signed_the_break() {
        let engine = engine_with(with_breaks(state(false)));
        let mut provider = working_days(at(14, 1)).with_registered(d(2), &[(8, 0, IN)]);
        assert!(matches!(
            engine.cycle(&provider, at(14, 1)).await,
            CycleReport::Signed(sign) if sign.id() == "2026-12-02T14:00-out"
        ));
        provider.sign_at = at(15, 1);
        assert!(matches!(
            engine.cycle(&provider, at(15, 1)).await,
            CycleReport::Signed(sign) if sign.id() == "2026-12-02T15:00-in"
        ));
        assert_eq!(provider.sign_calls(), 2);
    }

    #[tokio::test]
    async fn the_first_entry_is_not_signed_when_woffu_already_has_a_sign_today() {
        let engine = live();
        let provider = working_days(at(8, 0)).with_registered(d(2), &[(7, 30, IN), (7, 45, OUT)]);
        assert_eq!(
            engine.cycle(&provider, at(8, 0)).await,
            CycleReport::Waiting {
                at: at(17, 0),
                kind: OUT
            }
        );
        assert_eq!(
            engine.cycle(&provider, at(9, 30)).await,
            CycleReport::Waiting {
                at: at(17, 0),
                kind: OUT
            }
        );
        assert_eq!(provider.sign_calls(), 0);
        assert!(engine.notifier().sent().is_empty());
    }

    #[tokio::test]
    async fn a_manual_sign_saved_under_the_planned_exit_still_loads_and_blocks_it() {
        // The ledger an earlier version wrote for the reporter's day.
        let json = serde_json::json!({
            "version": 1,
            "settings": {
                "window": {"in_early": 0, "in_late": 0, "out_early": 0, "out_late": 0},
                "seed": 7, "catchUpMinutes": 10, "signBreaks": false, "dryRun": false,
                "autostart": true, "pausedOn": null
            },
            "pending": [],
            "attempts": [{
                "id": "2026-12-02T17:00-out",
                "sign": {
                    "date": "2026-12-02", "index": 1, "kind": "out",
                    "theoretical": "2026-12-02T17:00:00", "planned": "2026-12-02T17:00:00"
                },
                "at": "2026-12-02T13:21:45",
                "outcome": "confirmed"
            }],
            "notified": [],
            "sessionExpiredAt": null
        });
        let engine = engine_with(serde_json::from_value(json).unwrap());
        let provider = working_days(at(17, 2))
            .with_registered(d(2), &[(8, 5, IN), (13, 21, OUT), (13, 22, IN)]);
        assert!(matches!(
            engine.cycle(&provider, at(17, 2)).await,
            CycleReport::Blocked(sign) if sign.id() == exit_id()
        ));
        assert_eq!(provider.sign_calls(), 0);
        assert_eq!(
            saved(&engine).decision(&exit_id()).unwrap().reason,
            DecisionReason::Unconfirmed
        );
    }

    #[tokio::test]
    async fn a_confirmed_manual_sign_settles_due_decisions_of_its_kind() {
        let mut decided = state(false);
        let plan = [
            PlannedSign {
                kind: IN,
                theoretical: at(8, 0),
                planned: at(8, 0),
            },
            PlannedSign {
                kind: OUT,
                theoretical: at(17, 0),
                planned: at(17, 0),
            },
        ];
        decided.raise_decision(
            SignRef::new(d(2), 0, &plan[0]),
            DecisionReason::CatchUp,
            at(8, 30),
        );
        decided.raise_decision(
            SignRef::new(d(2), 1, &plan[1]),
            DecisionReason::Missed,
            at(8, 30),
        );
        let engine = engine_with(decided);
        let provider = working_days(at(9, 35));
        assert!(matches!(
            engine.sign_now(&provider, at(9, 35)).await,
            SignNowOutcome::Signed { kind: IN, .. }
        ));
        let pending: Vec<_> = saved(&engine).pending.into_iter().map(|p| p.id).collect();
        assert_eq!(pending, [exit_id()]);
    }

    #[tokio::test]
    async fn missed_check_reads_the_woffu_state_of_each_day() {
        // Yesterday ended inside: its exit is missing.
        let engine = live();
        let provider =
            working_days(at(8, 5)).with_registered(d(1), &[(8, 0, IN), (13, 0, OUT), (13, 30, IN)]);
        let report = engine.check_missed(&provider, at(8, 5)).await.unwrap();
        assert_eq!(report.raised, ["2026-12-01T17:00-out"]);

        // Yesterday had no sign at all: only its entry is missing.
        let engine = live();
        let provider = working_days(at(8, 5));
        let report = engine.check_missed(&provider, at(8, 5)).await.unwrap();
        assert_eq!(report.raised, ["2026-12-01T08:00-in"]);

        // Manual signs only, yesterday complete: nothing is missing.
        for (signs, now) in [
            (&[(9, 0, IN)][..], at(10, 0)),
            (&[(8, 0, IN), (16, 0, OUT)][..], at(17, 30)),
        ] {
            let engine = live();
            let provider = working_days(now)
                .with_registered(d(1), &[(8, 0, IN), (17, 0, OUT)])
                .with_registered(d(2), signs);
            let report = engine.check_missed(&provider, now).await.unwrap();
            assert_eq!(report.missing, 0, "{signs:?}");
        }
    }

    fn decided_on(sign: SignRef) -> TestEngine {
        let mut decided = state(false);
        decided.raise_decision(sign, DecisionReason::CatchUp, at(17, 15));
        engine_with(decided)
    }

    fn exit_ref() -> SignRef {
        SignRef::new(
            d(2),
            1,
            &PlannedSign {
                kind: OUT,
                theoretical: at(17, 0),
                planned: at(17, 0),
            },
        )
    }

    #[tokio::test]
    async fn resolving_follows_the_woffu_state() {
        // The user already left by hand: the exit is registered.
        let engine = decided_on(exit_ref());
        let provider = working_days(at(17, 16)).with_registered(d(2), &[(8, 0, IN), (16, 0, OUT)]);
        assert_eq!(
            engine
                .resolve(&provider, &exit_id(), Resolution::SignNow, at(17, 16))
                .await,
            ResolveOutcome::AlreadyRegistered
        );
        assert_eq!(provider.sign_calls(), 0);

        // No sign today: an exit cannot go first.
        let engine = decided_on(exit_ref());
        let provider = working_days(at(17, 16));
        assert_eq!(
            engine
                .resolve(&provider, &exit_id(), Resolution::SignNow, at(17, 16))
                .await,
            ResolveOutcome::OutOfOrder
        );
        assert_eq!(provider.sign_calls(), 0);

        // Inside, whatever the count of signs: the exit is signed.
        let engine = decided_on(exit_ref());
        let provider = working_days(at(17, 16))
            .with_registered(d(2), &[(8, 0, IN), (13, 0, OUT), (13, 30, IN)]);
        assert_eq!(
            engine
                .resolve(&provider, &exit_id(), Resolution::SignNow, at(17, 16))
                .await,
            ResolveOutcome::Signed
        );
        assert_eq!(provider.sign_calls(), 1);
    }

    fn woffu_adds(provider: &FakeProvider, at: NaiveDateTime, kind: SignKind) {
        let mut signs = provider.signs.lock().unwrap();
        signs
            .entry(at.date())
            .or_default()
            .push(RegisteredSign { at, kind });
    }

    fn yesterday_complete(provider: FakeProvider) -> FakeProvider {
        provider.with_registered(d(1), &[(8, 0, IN), (17, 0, OUT)])
    }

    #[tokio::test]
    async fn a_break_return_is_not_signed_after_the_user_toggled_by_hand() {
        let engine = engine_with(with_breaks(state(false)));
        let mut provider = working_days(at(14, 1)).with_registered(d(2), &[(8, 0, IN)]);
        assert!(matches!(
            engine.cycle(&provider, at(14, 1)).await,
            CycleReport::Signed(sign) if sign.id() == "2026-12-02T14:00-out"
        ));
        for (h, m, kind) in [(14, 30, IN), (14, 45, OUT)] {
            provider.sign_at = at(h, m);
            assert!(matches!(
                engine.sign_now(&provider, at(h, m)).await,
                SignNowOutcome::Signed { kind: signed, .. } if signed == kind
            ));
        }
        assert_eq!(
            engine.cycle(&provider, at(15, 1)).await,
            CycleReport::Waiting {
                at: at(17, 0),
                kind: OUT
            }
        );
        assert_eq!(provider.sign_calls(), 3);
    }

    #[tokio::test]
    async fn a_break_return_is_signed_when_woffu_has_the_unconfirmed_break_exit() {
        let mut seeded = with_breaks(state(false));
        let exit = SignRef::new(
            d(2),
            1,
            &PlannedSign {
                kind: OUT,
                theoretical: at(14, 0),
                planned: at(14, 0),
            },
        );
        seeded.record_attempt(exit, at(14, 1), AttemptOutcome::Unconfirmed);
        seeded.flag_unconfirmed(exit, at(14, 1), None);
        let engine = engine_with(seeded);
        let provider = working_days(at(15, 1)).with_registered(d(2), &[(8, 0, IN), (14, 0, OUT)]);
        assert!(matches!(
            engine.cycle(&provider, at(15, 1)).await,
            CycleReport::Signed(sign) if sign.id() == "2026-12-02T15:00-in"
        ));
        assert_eq!(provider.sign_calls(), 1);
    }

    #[tokio::test]
    async fn a_confirmed_sign_is_history_after_the_user_toggles_by_hand() {
        for (breaks, signed, exit, back) in [
            (true, at(14, 1), "2026-12-02T14:00-out", at(14, 50)),
            (false, at(17, 1), "2026-12-02T17:00-out", at(17, 30)),
        ] {
            let mut seeded = state(false);
            seeded.settings.sign_breaks = breaks;
            let engine = engine_with(seeded);
            let provider =
                yesterday_complete(working_days(signed)).with_registered(d(2), &[(8, 0, IN)]);
            assert!(matches!(
                engine.cycle(&provider, signed).await,
                CycleReport::Signed(sign) if sign.id() == exit
            ));
            woffu_adds(&provider, back, IN);
            let later = back + Duration::minutes(1);
            let report = engine.cycle(&provider, later).await;
            assert!(
                !matches!(report, CycleReport::Blocked(_)),
                "{exit}: {report:?}"
            );
            assert!(saved(&engine).pending.is_empty(), "{exit}");
            assert_eq!(engine.notifier().bodies().len(), 1, "{exit}");
            let missed = engine.check_missed(&provider, later).await.unwrap();
            assert_eq!(missed.missing, 0, "{exit}");
            assert_eq!(engine.snapshot().plan[1].status, EntryStatus::Done);
            assert_eq!(provider.sign_calls(), 1);
        }
    }

    #[tokio::test]
    async fn a_manual_sign_never_shares_the_id_of_a_planned_sign() {
        let engine = live();
        let mut provider = working_days(at(17, 0)).with_registered(d(2), &[(8, 0, IN)]);
        assert!(matches!(
            engine.sign_now(&provider, at(17, 0)).await,
            SignNowOutcome::Signed { kind: OUT, .. }
        ));
        let ids = ledger_ids(&engine);
        assert_eq!(ids.len(), 1);
        assert_ne!(ids[0], exit_id());
        assert_eq!(
            engine.cycle(&provider, at(17, 1)).await,
            CycleReport::Complete
        );
        assert_eq!(
            statuses(&engine.snapshot()),
            [EntryStatus::NotNeeded, EntryStatus::NotNeeded]
        );

        // Back inside by hand: the planned exit is still signed on its own.
        woffu_adds(&provider, at(17, 1), IN);
        provider.sign_at = at(17, 2);
        assert!(matches!(
            engine.cycle(&provider, at(17, 2)).await,
            CycleReport::Signed(sign) if sign.id() == exit_id()
        ));
        assert_eq!(provider.sign_calls(), 2);
    }

    #[tokio::test]
    async fn a_fully_missed_day_raises_its_entry_today() {
        let engine = live();
        let provider = yesterday_complete(working_days(at(17, 15)));
        assert_eq!(
            engine.cycle(&provider, at(17, 15)).await,
            CycleReport::Complete
        );
        let decision = saved(&engine).decision(&entry_id()).cloned();
        assert_eq!(decision.map(|d| d.reason), Some(DecisionReason::Missed));
        assert_eq!(
            engine.notifier().bodies(),
            ["Falta la entrada de las 08:00 de hoy."]
        );
        assert_eq!(
            statuses(&engine.snapshot()),
            [EntryStatus::Planned, EntryStatus::NotNeeded]
        );
        let report = engine.check_missed(&provider, at(17, 16)).await.unwrap();
        assert_eq!((report.missing, report.raised.len()), (1, 0));
        assert_eq!(provider.sign_calls(), 0);

        // A fresh check finds it too.
        let engine = live();
        let report = engine.check_missed(&provider, at(17, 15)).await.unwrap();
        assert_eq!(report.raised, [entry_id()]);

        // Not on a paused day.
        let mut paused = state(false);
        paused.settings.paused_on = Some(d(2));
        let engine = engine_with(paused);
        assert_eq!(
            engine.cycle(&provider, at(17, 15)).await,
            CycleReport::Paused
        );
        let report = engine.check_missed(&provider, at(17, 15)).await.unwrap();
        assert_eq!(report.missing, 0);
        assert!(saved(&engine).pending.is_empty());
    }

    // --- status, settings and loading ---------------------------------------

    #[tokio::test]
    async fn snapshot_shows_the_plan_next_sign_and_pending_count() {
        let engine = live();
        let provider = working_days(at(7, 30));
        engine.cycle(&provider, at(7, 30)).await;
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.date, Some(d(2)));
        assert_eq!(snapshot.checked_at, Some(at(7, 30)));
        assert_eq!(snapshot.day, Some(DayKind::Working));
        assert_eq!(snapshot.plan.len(), 2);
        let next = snapshot.next_sign.clone().unwrap();
        assert_eq!(
            (next.kind, next.planned, next.status),
            (SignKind::In, at(8, 0), EntryStatus::Planned)
        );
        assert_eq!(snapshot.pending_count, 0);
        assert!(!snapshot.paused && !snapshot.dry_run && !snapshot.session_expired);
        assert_eq!(snapshot.last_error, None);

        engine.cycle(&provider, at(8, 0)).await;
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.plan[0].status, EntryStatus::Done);
        assert_eq!(snapshot.next_sign.unwrap().kind, SignKind::Out);

        let json = serde_json::to_value(engine.snapshot()).unwrap();
        for key in [
            "nextSign",
            "pendingCount",
            "dryRun",
            "pausedOn",
            "lastError",
            "dayNames",
            "woffuSigns",
            "theoreticalMinutes",
        ] {
            assert!(json.get(key).is_some(), "missing {key}");
        }
        let text = json.to_string();
        assert!(!text.contains("seed") && !text.contains("token"));
    }

    #[tokio::test]
    async fn snapshot_marks_dry_run_and_unconfirmed_entries() {
        let engine = engine_with(state(true));
        let provider = working_days(at(8, 0));
        engine.cycle(&provider, at(8, 0)).await;
        engine.cycle(&provider, at(8, 1)).await;
        let snapshot = engine.snapshot();
        assert!(snapshot.dry_run);
        assert_eq!(snapshot.plan[0].status, EntryStatus::DryRun);
        assert_eq!(snapshot.next_sign.unwrap().kind, SignKind::Out);

        let engine = live();
        let mut provider = working_days(at(8, 0));
        provider.drop_signs = true;
        engine.cycle(&provider, at(8, 0)).await;
        engine.cycle(&provider, at(8, 1)).await;
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.plan[0].status, EntryStatus::Unconfirmed);
        assert_eq!(snapshot.pending_count, 1);
        assert_eq!(snapshot.pending[0].id, entry_id());
    }

    #[test]
    fn settings_keep_the_seed_and_reject_invalid_windows() {
        let engine = live();
        let mut changed = engine.settings();
        changed.seed = 1;
        changed.sign_breaks = true;
        changed.dry_run = false;
        engine.set_settings(changed, at(9, 0)).unwrap();
        let saved = saved(&engine).settings;
        assert_eq!(saved.seed, 7);
        assert!(saved.sign_breaks);
        assert_eq!(engine.settings(), saved);

        let mut invalid = engine.settings();
        invalid.window.in_late = 5;
        invalid.window.out_late = 1;
        assert_eq!(
            engine.set_settings(invalid, at(9, 1)),
            Err(JitterError::OutLateBelowInLate)
        );
        assert_eq!(engine.settings(), saved);
    }

    #[test]
    fn first_run_saves_a_fresh_dry_run_state_with_a_stable_seed() {
        let (engine, error) = Engine::load(
            MemoryStateStore::default(),
            RecordingNotifier::default(),
            fast(),
        );
        assert_eq!(error, None);
        let first = saved(&engine);
        assert!(first.settings.dry_run && first.settings.autostart);
        assert_eq!(engine.store().save_count(), 1);
        let restarted = reload(&engine);
        assert_eq!(restarted.settings().seed, first.settings.seed);
    }

    #[test]
    fn unreadable_state_starts_fresh_and_reports_why() {
        let (engine, error) = Engine::load(
            MemoryStateStore::failing_next_load(StateError::Corrupt("bad".into())),
            RecordingNotifier::default(),
            fast(),
        );
        assert_eq!(error, Some(StateError::Corrupt("bad".into())));
        assert_eq!(saved(&engine).version, crate::domain::state::STATE_VERSION);
        assert!(engine.settings().dry_run);
    }

    #[tokio::test]
    async fn state_that_could_not_be_read_is_never_overwritten() {
        // The file is there but reading it failed (a lock held by antivirus or
        // a sync tool, a permission glitch): it must survive this run.
        let mut kept = state(false);
        kept.settings.autostart = false;
        let (engine, error) = Engine::load(
            MemoryStateStore::with_state(kept.clone())
                .with_load_error(StateError::Io("read: busy".into())),
            RecordingNotifier::default(),
            fast(),
        );
        assert_eq!(error, Some(StateError::Io("read: busy".into())));
        // Runs on safe defaults in memory: dry run, so nothing is posted.
        assert!(engine.settings().dry_run);
        // 08:03 is due whatever the random seed: the default window plans the
        // entry between 07:54 and 08:01, with 10 minutes to catch up.
        let provider = working_days(at(8, 3));
        assert!(matches!(
            engine.cycle(&provider, at(8, 3)).await,
            CycleReport::WouldSign(_)
        ));
        engine.set_paused_today(true, at(8, 4));
        assert_eq!(engine.store().save_count(), 0);
        assert_eq!(saved(&engine), kept);
        assert_eq!(engine.snapshot().last_error, Some(ErrorKind::Storage));
        assert!(!engine.state_loaded());
        assert_eq!(provider.sign_calls(), 0);
    }

    #[test]
    fn a_readable_or_missing_state_counts_as_loaded() {
        assert!(live().state_loaded());
        let (corrupt, _) = Engine::load(
            MemoryStateStore::failing_next_load(StateError::Corrupt("bad".into())),
            RecordingNotifier::default(),
            fast(),
        );
        assert!(corrupt.state_loaded(), "the corrupt file was set aside");
    }

    #[test]
    fn random_seeds_differ() {
        assert_ne!(random_seed(), random_seed());
    }

    #[test]
    fn engine_futures_can_run_on_a_multi_threaded_runtime() {
        fn assert_send<T: Send>(_: &T) {}
        let engine = live();
        let provider = working_days(at(8, 0));
        assert_send(&engine.cycle(&provider, at(8, 0)));
        assert_send(&engine.check_missed(&provider, at(8, 0)));
        assert_send(&engine.resolve(&provider, "x", Resolution::Ignore, at(8, 0)));
        assert_send(&engine.sign_now(&provider, at(8, 0)));
        fn assert_sync<T: Send + Sync>() {}
        assert_sync::<TestEngine>();
    }
}
