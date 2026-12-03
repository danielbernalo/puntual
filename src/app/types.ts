import type { SessionStatus, SettingsView, StatusSnapshot } from "@/lib/ipc";

export type TabId = "today" | "calendar" | "pending" | "doctor";
/** Every screen of the window; "settings" sits behind the header gear. */
export type View = TabId | "settings";

/**
 * Props every screen receives from the shell. Screens never edit the shell:
 * they own their IPC calls and call the callbacks to refresh shared state.
 */
export interface ScreenProps {
  snapshot: StatusSnapshot;
  session: SessionStatus;
  settings: SettingsView;
  /** Reloads snapshot, session and settings from the backend. */
  refresh: () => Promise<void>;
  /** Reloads only the snapshot (e.g. after resolving a decision). */
  refreshSnapshot: () => Promise<void>;
  /** Reloads only the session (e.g. after logout). */
  refreshSession: () => Promise<void>;
  /** Stores settings returned by `update_settings` without another round trip. */
  applySettings: (settings: SettingsView) => void;
  navigate: (view: View) => void;
}

export type PendingScreenProps = ScreenProps;
export type SettingsScreenProps = ScreenProps;
export type CalendarScreenProps = ScreenProps;
export type DoctorScreenProps = ScreenProps;
