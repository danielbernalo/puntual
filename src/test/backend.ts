// Fake Rust backend for UI tests. The test file must mock the two Tauri
// modules first:
//   vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
//   vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { act } from "@testing-library/react";
import { Mock } from "vitest";
import { session, settings, snapshot } from "./fixtures";

type Handler = (args: Record<string, unknown> | undefined) => unknown;

export interface Backend {
  /** Delivers an event to every active listener, inside act(). */
  emit: (event: string, payload?: unknown) => void;
  /** Every `invoke` so far as [command, args]. */
  calls: () => [string, unknown][];
  /** Replaces the handler of one command. A thrown/rejected value rejects the invoke. */
  on: (command: string, handler: Handler) => void;
  /** Number of active listeners for an event. */
  listeners: (event: string) => number;
}

export function createBackend(handlers: Record<string, Handler> = {}): Backend {
  const table: Record<string, Handler> = {
    status_snapshot: () => snapshot(),
    session_status: () => session(),
    get_settings: () => settings(),
    pending_decisions: () => [],
    sign_now: () => ({ outcome: "signed", kind: "in", at: "2026-12-03T08:03:00" }),
    set_paused_today: () => undefined,
    resolve_decision: () => ({ outcome: "signed" }),
    update_settings: () => settings(),
    open_woffu_login: () => undefined,
    logout: () => undefined,
    open_woffu: () => undefined,
    ...handlers,
  };
  const calls: [string, unknown][] = [];
  const listeners = new Map<string, Set<(e: { payload: unknown }) => void>>();

  (invoke as unknown as Mock).mockReset();
  (invoke as unknown as Mock).mockImplementation(async (command: string, args?: never) => {
    calls.push([command, args]);
    const handler = table[command];
    if (!handler) throw new Error(`unmocked command ${command}`);
    return handler(args);
  });
  (listen as unknown as Mock).mockReset();
  (listen as unknown as Mock).mockImplementation(async (event: string, cb: never) => {
    const set = listeners.get(event) ?? new Set();
    set.add(cb);
    listeners.set(event, set);
    return () => set.delete(cb);
  });

  return {
    emit: (event, payload = null) => {
      act(() => {
        listeners.get(event)?.forEach((cb) => cb({ payload }));
      });
    },
    calls: () => calls,
    on: (command, handler) => {
      table[command] = handler;
    },
    listeners: (event) => listeners.get(event)?.size ?? 0,
  };
}
