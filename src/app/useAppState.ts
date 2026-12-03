import { useCallback, useEffect, useRef, useState } from "react";
import {
  getSettings,
  onSessionChanged,
  onStatusChanged,
  sessionStatus,
  statusSnapshot,
  type SessionStatus,
  type SettingsView,
  type StatusSnapshot,
  type Unsubscribe,
} from "@/lib/ipc";

export interface AppState {
  snapshot: StatusSnapshot | null;
  session: SessionStatus | null;
  settings: SettingsView | null;
  /** The first load failed. */
  failed: boolean;
  refresh: () => Promise<void>;
  refreshSnapshot: () => Promise<void>;
  refreshSession: () => Promise<void>;
  applySettings: (settings: SettingsView) => void;
}

/**
 * Central store: loads snapshot + session + settings on mount and keeps them
 * fresh from "status-changed" (payload is the snapshot) and "session-changed".
 */
export function useAppState(): AppState {
  const [snapshot, setSnapshot] = useState<StatusSnapshot | null>(null);
  const [session, setSession] = useState<SessionStatus | null>(null);
  const [settings, setSettings] = useState<SettingsView | null>(null);
  const [failed, setFailed] = useState(false);
  const alive = useRef(true);

  const refreshSnapshot = useCallback(async () => {
    const next = await statusSnapshot();
    if (alive.current) setSnapshot(next);
  }, []);
  const refreshSession = useCallback(async () => {
    const next = await sessionStatus();
    if (alive.current) setSession(next);
  }, []);
  const refreshSettings = useCallback(async () => {
    const next = await getSettings();
    if (alive.current) setSettings(next);
  }, []);
  const refresh = useCallback(async () => {
    try {
      await Promise.all([refreshSnapshot(), refreshSession(), refreshSettings()]);
      if (alive.current) setFailed(false);
    } catch {
      if (alive.current) setFailed(true);
    }
  }, [refreshSnapshot, refreshSession, refreshSettings]);

  useEffect(() => {
    alive.current = true;
    const unsubscribers: Promise<Unsubscribe>[] = [
      onStatusChanged((next) => alive.current && setSnapshot(next)),
      onSessionChanged(() => void refresh()),
    ];
    void refresh();
    return () => {
      alive.current = false;
      unsubscribers.forEach((pending) => void pending.then((stop) => stop()));
    };
  }, [refresh]);

  return {
    snapshot,
    session,
    settings,
    failed,
    refresh,
    refreshSnapshot,
    refreshSession,
    applySettings: setSettings,
  };
}
