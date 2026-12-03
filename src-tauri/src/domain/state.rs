//! What Puntual keeps between runs: settings, pending decisions, the ledger of
//! sign attempts and the keys of notifications already sent.
//!
//! Pure data and rules; reading and writing it is a port (`StateStore`).

use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use super::planner::{JitterWindow, PlannedSign, SignKind};

/// Format version of [`AppState`]. Bump it when the shape changes.
pub const STATE_VERSION: u32 = 1;

/// Entries about days older than this are dropped on save.
pub const RETENTION_DAYS: i64 = 14;

/// User settings that survive restarts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub window: JitterWindow,
    /// Private per-install seed for the jitter, generated once.
    pub seed: u64,
    /// How long after its planned time a sign may still be done automatically.
    pub catch_up_minutes: u32,
    /// Sign every slot instead of only the day's entry and exit.
    pub sign_breaks: bool,
    /// Plan and notify "would sign" without ever posting a sign.
    pub dry_run: bool,
    /// Start Puntual when the user logs in.
    pub autostart: bool,
    /// Automatic signing is paused for this date only.
    pub paused_on: Option<NaiveDate>,
}

impl Settings {
    pub fn new(seed: u64) -> Self {
        Self {
            window: JitterWindow::NATURAL,
            seed,
            catch_up_minutes: 10,
            sign_breaks: false,
            dry_run: true,
            autostart: true,
            paused_on: None,
        }
    }

    pub fn is_paused(&self, date: NaiveDate) -> bool {
        self.paused_on == Some(date)
    }
}

/// One planned sign of one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignRef {
    pub date: NaiveDate,
    /// Position in the day's plan; equals the number of signs before it.
    pub index: usize,
    pub kind: SignKind,
    pub theoretical: NaiveDateTime,
    pub planned: NaiveDateTime,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
}

impl SignRef {
    pub fn new(date: NaiveDate, index: usize, sign: &PlannedSign) -> Self {
        Self {
            date,
            index,
            kind: sign.kind,
            theoretical: sign.theoretical,
            planned: sign.planned,
            manual: false,
        }
    }

    /// Stable identifier, e.g. `2026-12-02T08:00-in`. It depends on the
    /// theoretical time, not the jittered one, so it survives a change of seed
    /// or window.
    pub fn id(&self) -> String {
        let kind = match self.kind {
            SignKind::In => "in",
            SignKind::Out => "out",
        };
        let manual = if self.manual { "-manual" } else { "" };
        format!(
            "{}-{kind}{manual}",
            self.theoretical.format("%Y-%m-%dT%H:%M")
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionReason {
    /// The catch-up window passed before the sign could be made: the
    /// computer was off or asleep, Woffu was unreachable, or signing was
    /// paused.
    CatchUp,
    /// A sign was posted but could not be confirmed.
    Unconfirmed,
    /// The sign is missing today or on the previous working day.
    Missed,
    /// Woffu refused the sign POST while it still answered reads (for example
    /// signing restricted by network or device).
    Rejected,
}

/// A sign Puntual will not do on its own: the user decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDecision {
    pub id: String,
    pub sign: SignRef,
    pub reason: DecisionReason,
    pub created_at: NaiveDateTime,
    /// Latest outcome of acting on it, for the UI.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AttemptOutcome {
    Confirmed,
    /// Posted (or about to be posted) and not confirmed: never posted again
    /// automatically.
    Unconfirmed,
    /// Dry run: Puntual notified it would sign, and did not post.
    DryRun,
    /// Woffu refused the POST: never posted again automatically, as it would
    /// be refused again.
    Rejected,
}

/// A sign Puntual posted, or would have posted in dry run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub id: String,
    pub sign: SignRef,
    pub at: NaiveDateTime,
    pub outcome: AttemptOutcome,
}

/// A decision already raised and notified; it is never raised again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifiedKey {
    pub id: String,
    pub date: NaiveDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub version: u32,
    pub settings: Settings,
    pub pending: Vec<PendingDecision>,
    pub attempts: Vec<Attempt>,
    pub notified: Vec<NotifiedKey>,
    /// When the user was last told the session expired; cleared once a cycle
    /// succeeds again.
    pub session_expired_at: Option<NaiveDateTime>,
}

impl AppState {
    pub fn new(seed: u64) -> Self {
        Self {
            version: STATE_VERSION,
            settings: Settings::new(seed),
            pending: Vec::new(),
            attempts: Vec::new(),
            notified: Vec::new(),
            session_expired_at: None,
        }
    }

    pub fn decision(&self, id: &str) -> Option<&PendingDecision> {
        self.pending.iter().find(|p| p.id == id)
    }

    pub fn decision_mut(&mut self, id: &str) -> Option<&mut PendingDecision> {
        self.pending.iter_mut().find(|p| p.id == id)
    }

    pub fn attempt(&self, id: &str) -> Option<&Attempt> {
        self.attempts.iter().find(|a| a.id == id)
    }

    /// Adds a pending decision unless one was already raised for this sign,
    /// even if the user dismissed it since. Returns `true` when it was added,
    /// i.e. when the user should be notified.
    pub fn raise_decision(
        &mut self,
        sign: SignRef,
        reason: DecisionReason,
        now: NaiveDateTime,
    ) -> bool {
        let id = sign.id();
        if self.notified.iter().any(|n| n.id == id) || self.decision(&id).is_some() {
            return false;
        }
        self.notified.push(NotifiedKey {
            id: id.clone(),
            date: sign.date,
        });
        self.pending.push(PendingDecision {
            id,
            sign,
            reason,
            created_at: now,
            note: None,
        });
        true
    }

    /// After a sign POST that could not be confirmed: makes sure the user has
    /// a decision for it, even one dismissed before, with reason
    /// [`DecisionReason::Unconfirmed`] and `note`. Returns `true` when the
    /// decision is new, i.e. when the user should be notified.
    pub fn flag_unconfirmed(
        &mut self,
        sign: SignRef,
        now: NaiveDateTime,
        note: Option<String>,
    ) -> bool {
        if let Some(decision) = self.decision_mut(&sign.id()) {
            decision.reason = DecisionReason::Unconfirmed;
            decision.note = note;
            return false;
        }
        let id = sign.id();
        if !self.notified.iter().any(|n| n.id == id) {
            self.notified.push(NotifiedKey {
                id: id.clone(),
                date: sign.date,
            });
        }
        self.pending.push(PendingDecision {
            id,
            sign,
            reason: DecisionReason::Unconfirmed,
            created_at: now,
            note,
        });
        true
    }

    pub fn remove_decision(&mut self, id: &str) -> Option<PendingDecision> {
        let position = self.pending.iter().position(|p| p.id == id)?;
        Some(self.pending.remove(position))
    }

    /// Records the latest attempt for a sign, replacing an earlier one.
    pub fn record_attempt(&mut self, sign: SignRef, at: NaiveDateTime, outcome: AttemptOutcome) {
        let id = sign.id();
        self.attempts.retain(|a| a.id != id);
        self.attempts.push(Attempt {
            id,
            sign,
            at,
            outcome,
        });
    }

    /// Drops entries about days more than [`RETENTION_DAYS`] before `today`.
    pub fn prune(&mut self, today: NaiveDate) {
        let oldest = today - Duration::days(RETENTION_DAYS);
        self.pending.retain(|p| p.sign.date >= oldest);
        self.attempts.retain(|a| a.sign.date >= oldest);
        self.notified.retain(|n| n.date >= oldest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn at(day: u32, h: u32, m: u32) -> NaiveDateTime {
        d(day).and_hms_opt(h, m, 0).unwrap()
    }

    fn sign(day: u32, index: usize, h: u32) -> SignRef {
        SignRef {
            date: d(day),
            index,
            kind: if index.is_multiple_of(2) {
                SignKind::In
            } else {
                SignKind::Out
            },
            theoretical: at(day, h, 0),
            planned: at(day, h, 0) - Duration::minutes(3),
            manual: false,
        }
    }

    #[test]
    fn fresh_state_is_versioned_and_safe_by_default() {
        let state = AppState::new(42);
        assert_eq!(state.version, STATE_VERSION);
        assert_eq!(
            state.settings,
            Settings {
                window: JitterWindow::NATURAL,
                seed: 42,
                catch_up_minutes: 10,
                sign_breaks: false,
                dry_run: true,
                autostart: true,
                paused_on: None,
            }
        );
        assert!(state.pending.is_empty() && state.attempts.is_empty());
        assert!(state.notified.is_empty() && state.session_expired_at.is_none());
    }

    #[test]
    fn pause_applies_to_its_date_only() {
        let mut settings = Settings::new(1);
        assert!(!settings.is_paused(d(2)));
        settings.paused_on = Some(d(2));
        assert!(settings.is_paused(d(2)));
        assert!(!settings.is_paused(d(3)));
    }

    #[test]
    fn sign_id_uses_the_theoretical_time_and_kind() {
        let morning = sign(2, 0, 8);
        assert_eq!(morning.id(), "2026-12-02T08:00-in");
        let rejittered = SignRef {
            planned: at(2, 8, 1),
            ..morning
        };
        assert_eq!(rejittered.id(), morning.id());
        assert_eq!(sign(2, 1, 17).id(), "2026-12-02T17:00-out");
    }

    #[test]
    fn a_manual_sign_has_its_own_id_and_old_states_still_load() {
        let manual = SignRef {
            manual: true,
            ..sign(2, 1, 17)
        };
        assert_eq!(manual.id(), "2026-12-02T17:00-out-manual");
        let json = serde_json::to_value(manual).unwrap();
        assert_eq!(json["manual"], true);
        assert_eq!(serde_json::from_value::<SignRef>(json).unwrap(), manual);
        let planned = serde_json::to_value(sign(2, 1, 17)).unwrap();
        assert!(planned.get("manual").is_none());
        assert_eq!(
            serde_json::from_value::<SignRef>(planned).unwrap(),
            sign(2, 1, 17)
        );
    }

    #[test]
    fn a_decision_is_raised_once_even_after_it_is_dismissed() {
        let mut state = AppState::new(1);
        let entry = sign(2, 0, 8);
        assert!(state.raise_decision(entry, DecisionReason::CatchUp, at(2, 9, 30)));
        assert!(!state.raise_decision(entry, DecisionReason::Missed, at(2, 10, 0)));
        assert_eq!(state.pending.len(), 1);
        let pending = state.decision(&entry.id()).unwrap();
        assert_eq!(pending.reason, DecisionReason::CatchUp);
        assert_eq!(pending.created_at, at(2, 9, 30));
        assert_eq!(pending.note, None);

        assert_eq!(state.remove_decision(&entry.id()).unwrap().sign, entry);
        assert!(state.pending.is_empty());
        assert!(!state.raise_decision(entry, DecisionReason::Missed, at(2, 11, 0)));
        assert!(state.pending.is_empty());
        assert_eq!(state.remove_decision(&entry.id()), None);
    }

    #[test]
    fn an_unconfirmed_post_always_leaves_a_decision() {
        let mut state = AppState::new(1);
        let entry = sign(2, 0, 8);
        let note = Some("sin confirmar".to_string());
        // No decision yet: created and notified.
        assert!(state.flag_unconfirmed(entry, at(2, 8, 0), note.clone()));
        let pending = state.decision(&entry.id()).unwrap();
        assert_eq!(pending.reason, DecisionReason::Unconfirmed);
        assert_eq!(pending.note, note);
        // An existing decision is updated, not duplicated nor notified again.
        state.decision_mut(&entry.id()).unwrap().reason = DecisionReason::CatchUp;
        assert!(!state.flag_unconfirmed(entry, at(2, 9, 0), None));
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending[0].reason, DecisionReason::Unconfirmed);
        assert_eq!(state.pending[0].note, None);
        // Dismissed before: a new unconfirmed POST brings it back.
        state.remove_decision(&entry.id());
        assert!(state.flag_unconfirmed(entry, at(2, 10, 0), None));
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.notified.len(), 1);
    }

    #[test]
    fn the_latest_attempt_replaces_an_earlier_one() {
        let mut state = AppState::new(1);
        let entry = sign(2, 0, 8);
        state.record_attempt(entry, at(2, 8, 0), AttemptOutcome::Unconfirmed);
        state.record_attempt(entry, at(2, 8, 1), AttemptOutcome::Confirmed);
        assert_eq!(state.attempts.len(), 1);
        let attempt = state.attempt(&entry.id()).unwrap();
        assert_eq!(
            (attempt.at, attempt.outcome),
            (at(2, 8, 1), AttemptOutcome::Confirmed)
        );
        assert!(state.attempt(&sign(2, 1, 17).id()).is_none());
    }

    #[test]
    fn prune_drops_days_older_than_the_retention() {
        let mut state = AppState::new(1);
        // 2026-12-16 minus 14 days is 2026-12-02: kept; 2026-12-01 is dropped.
        for day in [1, 2] {
            state.raise_decision(sign(day, 0, 8), DecisionReason::Missed, at(day, 9, 0));
            state.record_attempt(sign(day, 1, 17), at(day, 17, 0), AttemptOutcome::Confirmed);
        }
        state.prune(d(16));
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending[0].sign.date, d(2));
        assert_eq!(state.attempts.len(), 1);
        assert_eq!(state.attempts[0].sign.date, d(2));
        assert_eq!(state.notified.len(), 1);
        assert_eq!(state.notified[0].date, d(2));
    }

    #[test]
    fn serialises_with_camel_case_names_and_round_trips() {
        let mut state = AppState::new(7);
        state.raise_decision(sign(2, 0, 8), DecisionReason::CatchUp, at(2, 9, 30));
        state.record_attempt(sign(2, 1, 17), at(2, 17, 2), AttemptOutcome::DryRun);
        let json = serde_json::to_value(&state).unwrap();
        assert_eq!(json["version"], 1);
        assert_eq!(json["settings"]["dryRun"], true);
        assert_eq!(json["settings"]["catchUpMinutes"], 10);
        assert_eq!(json["pending"][0]["reason"], "catchUp");
        assert_eq!(json["pending"][0]["createdAt"], "2026-12-02T09:30:00");
        assert_eq!(json["attempts"][0]["outcome"], "dryRun");
        assert_eq!(json["sessionExpiredAt"], serde_json::Value::Null);
        let back: AppState = serde_json::from_value(json).unwrap();
        assert_eq!(back, state);
    }
}
