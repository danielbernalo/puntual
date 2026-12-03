import type {
  PendingDecision,
  PlanEntry,
  SessionStatus,
  SettingsView,
  StatusSnapshot,
  WoffuSign,
} from "@/lib/ipc";

export const TODAY = "2026-12-03";

export function planEntry(overrides: Partial<PlanEntry> = {}): PlanEntry {
  return {
    kind: "in",
    theoretical: `${TODAY}T08:00:00`,
    planned: `${TODAY}T08:03:00`,
    status: "planned",
    ...overrides,
  };
}

export function woffuSign(overrides: Partial<WoffuSign> = {}): WoffuSign {
  return { at: `${TODAY}T08:05:00`, kind: "in", ...overrides };
}

export function pendingDecision(overrides: Partial<PendingDecision> = {}): PendingDecision {
  return {
    id: "2026-12-02T17:00-out",
    sign: {
      date: "2026-12-02",
      index: 1,
      kind: "out",
      theoretical: "2026-12-02T17:00:00",
      planned: "2026-12-02T17:02:00",
    },
    reason: "missed",
    createdAt: "2026-12-03T08:00:00",
    note: null,
    ...overrides,
  };
}

export function snapshot(overrides: Partial<StatusSnapshot> = {}): StatusSnapshot {
  return {
    date: TODAY,
    checkedAt: `${TODAY}T09:00:00`,
    day: "working",
    dayNames: [],
    plan: [],
    nextSign: null,
    woffuSigns: [],
    theoreticalMinutes: null,
    pending: [],
    pendingCount: 0,
    paused: false,
    pausedOn: null,
    dryRun: false,
    sessionExpired: false,
    lastError: null,
    ...overrides,
  };
}

export function session(overrides: Partial<SessionStatus> = {}): SessionStatus {
  return {
    loggedIn: true,
    host: "acme.woffu.com",
    userId: "1000001",
    expiresAt: "2030-03-17T17:46:40+00:00",
    expired: false,
    ...overrides,
  };
}

export function settings(overrides: Partial<SettingsView> = {}): SettingsView {
  return {
    window: { in_early: 6, in_late: 1, out_early: 0, out_late: 8 },
    catchUpMinutes: 10,
    signBreaks: false,
    dryRun: true,
    autostart: true,
    pausedOn: null,
    ...overrides,
  };
}
