// Typed client for the Rust core. Types mirror the serde output of
// src-tauri (camelCase unless noted). The Woffu token never crosses this
// boundary: `SessionStatus` carries no secret.
//
// Autostart: the Rust plugin is registered in every build, but the OS
// registration is only synced in release builds (desktop/autostart.rs skips
// debug builds), so `autostart` from the plugin JS API may read false in dev.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** "YYYY-MM-DD" */
export type IsoDate = string;
/** "YYYY-MM-DDTHH:MM:SS" (local, no offset) */
export type IsoDateTime = string;

export type SignKind = "in" | "out";
export type DayKind =
  | "working"
  | "weekend"
  | "holiday"
  | "vacation"
  | "absence"
  | "companyEvent"
  | "unknown";
export type EntryStatus = "done" | "dryRun" | "unconfirmed" | "rejected" | "planned" | "notNeeded";
export type ErrorKind = "sessionExpired" | "network" | "unexpected" | "storage" | "signRejected";
export type DecisionReason = "catchUp" | "unconfirmed" | "missed" | "rejected";
export type Resolution = "signNow" | "ignore";

export interface PlanEntry {
  kind: SignKind;
  theoretical: IsoDateTime;
  planned: IsoDateTime;
  status: EntryStatus;
}

export interface WoffuSign {
  at: IsoDateTime;
  kind: SignKind;
}

export interface SignRef {
  date: IsoDate;
  index: number;
  kind: SignKind;
  theoretical: IsoDateTime;
  planned: IsoDateTime;
  manual?: boolean;
}

export interface PendingDecision {
  id: string;
  sign: SignRef;
  reason: DecisionReason;
  createdAt: IsoDateTime;
  note: string | null;
}

export interface StatusSnapshot {
  date: IsoDate | null;
  checkedAt: IsoDateTime | null;
  day: DayKind | null;
  dayNames: string[];
  plan: PlanEntry[];
  nextSign: PlanEntry | null;
  woffuSigns: WoffuSign[];
  theoreticalMinutes: number | null;
  pending: PendingDecision[];
  pendingCount: number;
  paused: boolean;
  pausedOn: IsoDate | null;
  dryRun: boolean;
  sessionExpired: boolean;
  lastError: ErrorKind | null;
}

/** Jitter window in minutes. Keys are snake_case in Rust (no serde rename). */
export interface JitterWindow {
  in_early: number;
  in_late: number;
  out_early: number;
  out_late: number;
}

export interface SettingsView {
  window: JitterWindow;
  catchUpMinutes: number;
  signBreaks: boolean;
  dryRun: boolean;
  autostart: boolean;
  pausedOn: IsoDate | null;
}

/** Partial change; omitted fields stay as they are. */
export interface SettingsPatch {
  window?: JitterWindow;
  catchUpMinutes?: number;
  signBreaks?: boolean;
  dryRun?: boolean;
  autostart?: boolean;
}

export type SessionError = "keychainUnavailable" | "storedSessionInvalid";

export interface SessionStatus {
  loggedIn: boolean;
  host: string | null;
  userId: string | null;
  /** RFC 3339 */
  expiresAt: string | null;
  expired: boolean;
  error?: SessionError;
}

export type SignNowOutcome =
  | { outcome: "busy" }
  | { outcome: "signed"; kind: SignKind; at: IsoDateTime }
  | { outcome: "wouldSign"; kind: SignKind }
  | { outcome: "unconfirmed"; kind: SignKind }
  | { outcome: "failed"; error: ErrorKind };

export type ResolveOutcome =
  | { outcome: "notFound" }
  | { outcome: "ignored" }
  | { outcome: "signed" }
  | { outcome: "wouldSign" }
  | { outcome: "alreadyRegistered" }
  | { outcome: "unconfirmed" }
  | { outcome: "notToday" }
  | { outcome: "outOfOrder" }
  | { outcome: "failed"; error: ErrorKind };

export type InvalidSettings =
  | { reason: "windowTooWide"; limit: number }
  | { reason: "outLateBelowInLate" }
  | { reason: "catchUpTooLong"; limit: number };

/** Serialized `CommandError` as the backend rejects with it. */
export type CommandErrorPayload =
  | { error: "noSession" }
  | { error: "keychainUnavailable" }
  | { error: "unavailable" }
  | { error: "invalidSettings"; detail: InvalidSettings };

export type CommandErrorCode = CommandErrorPayload["error"] | "unknown";

/** Typed rejection of any command. `detail` is set for `invalidSettings`. */
export class CommandError extends Error {
  readonly code: CommandErrorCode;
  readonly detail?: InvalidSettings;

  constructor(code: CommandErrorCode, detail?: InvalidSettings) {
    super(code);
    this.name = "CommandError";
    this.code = code;
    this.detail = detail;
  }
}

const KNOWN_CODES = ["noSession", "keychainUnavailable", "unavailable", "invalidSettings"];

/** Turns whatever `invoke` rejected with into a `CommandError`. Never keeps raw text. */
export function toCommandError(rejection: unknown): CommandError {
  if (rejection instanceof CommandError) return rejection;
  if (typeof rejection === "object" && rejection !== null && "error" in rejection) {
    const { error, detail } = rejection as { error: unknown; detail?: InvalidSettings };
    if (typeof error === "string" && KNOWN_CODES.includes(error)) {
      return new CommandError(error as CommandErrorCode, detail);
    }
  }
  return new CommandError("unknown");
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (rejection) {
    throw toCommandError(rejection);
  }
}

// --- Commands (all registered in src-tauri/src/lib.rs) ---

export const openWoffuLogin = () => call<void>("open_woffu_login");
export const sessionStatus = () => call<SessionStatus>("session_status");
export const logout = () => call<void>("logout");
export const openWoffu = () => call<void>("open_woffu");
export const statusSnapshot = () => call<StatusSnapshot>("status_snapshot");
export const pendingDecisions = () => call<PendingDecision[]>("pending_decisions");
export const resolveDecision = (id: string, action: Resolution) =>
  call<ResolveOutcome>("resolve_decision", { id, action });
export const signNow = () => call<SignNowOutcome>("sign_now");
export const setPausedToday = (paused: boolean) => call<void>("set_paused_today", { paused });
export const getSettings = () => call<SettingsView>("get_settings");
export const updateSettings = (settings: SettingsPatch) =>
  call<SettingsView>("update_settings", { settings });

// --- Events ---

export type LoginFailureReason = "timeout" | "keychainUnavailable";
export interface LoginFailure {
  reason: LoginFailureReason;
}

export type Unsubscribe = () => void;

async function subscribe<T>(event: string, handler: (payload: T) => void): Promise<Unsubscribe> {
  const unlisten = await listen<T>(event, (e) => handler(e.payload));
  return unlisten;
}

/** Emitted after every change with the fresh snapshot. */
export const onStatusChanged = (handler: (snapshot: StatusSnapshot) => void) =>
  subscribe<StatusSnapshot>("status-changed", handler);
/** Emitted after a login is saved or after logout (no payload). */
export const onSessionChanged = (handler: () => void) =>
  subscribe<null>("session-changed", () => handler());
/** Emitted when a login timed out or could not be saved. */
export const onLoginFailed = (handler: (failure: LoginFailure) => void) =>
  subscribe<LoginFailure>("login-failed", handler);
