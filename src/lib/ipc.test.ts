import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Mock, beforeEach, describe, expect, it, vi } from "vitest";
import * as ipc from "./ipc";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

const invokeMock = invoke as unknown as Mock;
const listenMock = listen as unknown as Mock;

beforeEach(() => {
  invokeMock.mockReset();
  listenMock.mockReset();
});

describe("commands", () => {
  it.each([
    ["openWoffuLogin", () => ipc.openWoffuLogin(), "open_woffu_login", undefined],
    ["sessionStatus", () => ipc.sessionStatus(), "session_status", undefined],
    ["logout", () => ipc.logout(), "logout", undefined],
    ["statusSnapshot", () => ipc.statusSnapshot(), "status_snapshot", undefined],
    ["pendingDecisions", () => ipc.pendingDecisions(), "pending_decisions", undefined],
    ["signNow", () => ipc.signNow(), "sign_now", undefined],
    ["getSettings", () => ipc.getSettings(), "get_settings", undefined],
    [
      "resolveDecision",
      () => ipc.resolveDecision("d1", "signNow"),
      "resolve_decision",
      { id: "d1", action: "signNow" },
    ],
    ["setPausedToday", () => ipc.setPausedToday(true), "set_paused_today", { paused: true }],
    [
      "updateSettings",
      () => ipc.updateSettings({ dryRun: false }),
      "update_settings",
      { settings: { dryRun: false } },
    ],
  ])("%s invokes %s with the expected arguments", async (_name, run, command, args) => {
    invokeMock.mockResolvedValue("ok");
    await expect(run()).resolves.toBe("ok");
    expect(invokeMock).toHaveBeenCalledWith(command, args);
  });

  it("turns a CommandError payload into a typed error", async () => {
    invokeMock.mockRejectedValue({ error: "noSession" });
    const error = await ipc.signNow().catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ipc.CommandError);
    expect((error as ipc.CommandError).code).toBe("noSession");
  });

  it("keeps the detail of invalid settings", async () => {
    const detail = { reason: "windowTooWide", limit: 30 };
    invokeMock.mockRejectedValue({ error: "invalidSettings", detail });
    const error = (await ipc.updateSettings({}).catch((e: unknown) => e)) as ipc.CommandError;
    expect(error.code).toBe("invalidSettings");
    expect(error.detail).toEqual(detail);
  });

  it("keeps the unavailable code", async () => {
    invokeMock.mockRejectedValue({ error: "unavailable" });
    const error = (await ipc.logout().catch((e: unknown) => e)) as ipc.CommandError;
    expect(error.code).toBe("unavailable");
  });

  it("maps unknown rejections to code unknown without keeping their text", async () => {
    invokeMock.mockRejectedValue("secret-looking text");
    const error = (await ipc.logout().catch((e: unknown) => e)) as ipc.CommandError;
    expect(error.code).toBe("unknown");
    expect(error.message).not.toContain("secret");
  });
});

describe("events", () => {
  it("subscribes to status-changed with the payload and returns the unsubscribe", async () => {
    const unlisten = vi.fn();
    listenMock.mockImplementation(async (_event, cb) => {
      cb({ payload: { pendingCount: 2 } });
      return unlisten;
    });
    const handler = vi.fn();
    const stop = await ipc.onStatusChanged(handler);
    expect(listenMock).toHaveBeenCalledWith("status-changed", expect.any(Function));
    expect(handler).toHaveBeenCalledWith({ pendingCount: 2 });
    stop();
    expect(unlisten).toHaveBeenCalled();
  });

  it("subscribes to session-changed without a payload", async () => {
    listenMock.mockImplementation(async (_event, cb) => {
      cb({ payload: null });
      return () => {};
    });
    const handler = vi.fn();
    await ipc.onSessionChanged(handler);
    expect(listenMock).toHaveBeenCalledWith("session-changed", expect.any(Function));
    expect(handler).toHaveBeenCalledWith();
  });

  it("subscribes to login-failed with the reason", async () => {
    listenMock.mockImplementation(async (_event, cb) => {
      cb({ payload: { reason: "timeout" } });
      return () => {};
    });
    const handler = vi.fn();
    await ipc.onLoginFailed(handler);
    expect(listenMock).toHaveBeenCalledWith("login-failed", expect.any(Function));
    expect(handler).toHaveBeenCalledWith({ reason: "timeout" });
  });
});
