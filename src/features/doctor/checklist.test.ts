import { describe, expect, it } from "vitest";
import { planEntry, session, snapshot, TODAY } from "@/test/fixtures";
import { deriveChecklist, type ChecklistInput, type ChecklistItem } from "./checklist";

function input(overrides: Partial<ChecklistInput> = {}): ChecklistInput {
  return {
    snapshot: snapshot({ date: TODAY, day: "working", plan: [planEntry()], nextSign: planEntry() }),
    session: session(),
    today: TODAY,
    autostart: "on",
    notifications: "granted",
    ...overrides,
  };
}

function item(id: ChecklistItem["id"], overrides: Partial<ChecklistInput> = {}): ChecklistItem {
  const found = deriveChecklist(input(overrides)).find((i) => i.id === id);
  if (!found) throw new Error(`missing ${id}`);
  return found;
}

describe("deriveChecklist", () => {
  it("returns the seven items in order", () => {
    expect(deriveChecklist(input()).map((i) => i.id)).toEqual([
      "session", "calendar", "schedule", "nextSign", "dryRun", "autostart", "notifications",
    ]);
  });

  it("is all ok on a healthy day", () => {
    expect(deriveChecklist(input()).every((i) => i.status === "ok")).toBe(true);
  });

  describe("session", () => {
    it("ok when logged in", () => expect(item("session").status).toBe("ok"));
    it("warns when expired, fix is login", () => {
      const i = item("session", { session: session({ expired: true }) });
      expect(i.status).toBe("warn");
      expect(i.fix?.action).toBe("login");
    });
    it("also warns when the snapshot reports an expired session", () => {
      const i = item("session", { snapshot: snapshot({ date: TODAY, sessionExpired: true }) });
      expect(i.status).toBe("warn");
    });
    it("errors when missing", () => {
      const i = item("session", { session: session({ loggedIn: false }) });
      expect(i.status).toBe("error");
      expect(i.fix?.action).toBe("login");
    });
    it("errors on keychain problems", () => {
      const i = item("session", { session: session({ loggedIn: false, error: "keychainUnavailable" }) });
      expect(i.status).toBe("error");
      expect(i.message).toMatch(/llavero/);
    });
  });

  describe("calendar", () => {
    it("ok when date is today", () => expect(item("calendar").status).toBe("ok"));
    it("error when never synced", () => {
      const i = item("calendar", { snapshot: snapshot({ date: null }) });
      expect(i.status).toBe("error");
      expect(i.fix?.action).toBe("refresh");
    });
    it("warns when the date is stale", () => {
      expect(item("calendar", { snapshot: snapshot({ date: "2026-12-02" }) }).status).toBe("warn");
    });
    it("error on network failure, advising to check the connection", () => {
      const i = item("calendar", { snapshot: snapshot({ date: TODAY, lastError: "network" }) });
      expect(i.status).toBe("error");
      expect(i.message).toMatch(/conexión/);
    });
    it("error on unexpected failure", () => {
      expect(item("calendar", { snapshot: snapshot({ date: TODAY, lastError: "unexpected" }) }).status).toBe("error");
    });
    it("ignores errors that belong to other items", () => {
      expect(item("calendar", { snapshot: snapshot({ date: TODAY, lastError: "sessionExpired" }) }).status).toBe("ok");
    });
  });

  describe("schedule", () => {
    it("ok with a plan", () => expect(item("schedule").status).toBe("ok"));
    it("ok and explained on a non-working day", () => {
      const i = item("schedule", { snapshot: snapshot({ date: TODAY, day: "weekend", plan: [] }) });
      expect(i.status).toBe("ok");
      expect(i.message).toMatch(/no laborable/i);
    });
    it("warns when a working day has no plan", () => {
      const i = item("schedule", { snapshot: snapshot({ date: TODAY, day: "working", plan: [] }) });
      expect(i.status).toBe("warn");
    });
    it("warns when nothing is loaded yet", () => {
      expect(item("schedule", { snapshot: snapshot({ date: null, day: null, plan: [] }) }).status).toBe("warn");
    });
  });

  describe("nextSign", () => {
    it("ok and shows the time", () => {
      const i = item("nextSign");
      expect(i.status).toBe("ok");
      expect(i.message).toContain("08:03");
    });
    it("ok 'Jornada completa' when all signs are done", () => {
      const done = planEntry({ status: "done" });
      const i = item("nextSign", { snapshot: snapshot({ date: TODAY, day: "working", plan: [done], nextSign: null }) });
      expect(i.status).toBe("ok");
      expect(i.message).toBe("Jornada completa");
    });
    it("ok 'Jornada completa' when a finished day has signs that were not needed", () => {
      const plan = [planEntry({ status: "notNeeded" }), planEntry({ status: "done" })];
      const i = item("nextSign", { snapshot: snapshot({ date: TODAY, day: "working", plan, nextSign: null }) });
      expect(i.status).toBe("ok");
      expect(i.message).toBe("Jornada completa");
    });
    it("warns on a working day with a plan but nothing pending nor done", () => {
      const p = planEntry({ status: "planned" });
      const i = item("nextSign", { snapshot: snapshot({ date: TODAY, day: "working", plan: [p], nextSign: null }) });
      expect(i.status).toBe("warn");
    });
    it("ok on a non-working day", () => {
      const i = item("nextSign", { snapshot: snapshot({ date: TODAY, day: "weekend", plan: [], nextSign: null }) });
      expect(i.status).toBe("ok");
    });
    it("warns when paused today", () => {
      const i = item("nextSign", { snapshot: snapshot({ date: TODAY, day: "working", plan: [planEntry()], nextSign: planEntry(), paused: true }) });
      expect(i.status).toBe("warn");
      expect(i.message).toMatch(/pausad/i);
    });
  });

  describe("dryRun", () => {
    it("ok when off", () => expect(item("dryRun").status).toBe("ok"));
    it("warns when on, fix opens settings", () => {
      const i = item("dryRun", { snapshot: snapshot({ date: TODAY, dryRun: true }) });
      expect(i.status).toBe("warn");
      expect(i.message).toMatch(/no se (registra|ficha)/i);
      expect(i.fix?.action).toBe("openSettings");
    });
  });

  describe("autostart", () => {
    it("ok when on", () => expect(item("autostart").status).toBe("ok"));
    it("warns when off, fix enables", () => {
      const i = item("autostart", { autostart: "off" });
      expect(i.status).toBe("warn");
      expect(i.fix?.action).toBe("enableAutostart");
    });
    it("warns when unavailable (dev)", () => {
      const i = item("autostart", { autostart: "unavailable" });
      expect(i.status).toBe("warn");
      expect(i.message).toBe("Solo disponible en la versión instalada");
      expect(i.fix).toBeUndefined();
    });
    it("is neutral while loading", () => {
      expect(item("autostart", { autostart: "loading" }).status).toBe("pending");
    });
  });

  describe("notifications", () => {
    it("ok when granted", () => expect(item("notifications").status).toBe("ok"));
    it("warns when not granted, fix requests permission", () => {
      const i = item("notifications", { notifications: "denied" });
      expect(i.status).toBe("warn");
      expect(i.fix?.action).toBe("requestNotifications");
    });
    it("warns without crashing when unavailable", () => {
      expect(item("notifications", { notifications: "unavailable" }).status).toBe("warn");
    });
    it("is neutral while loading", () => {
      expect(item("notifications", { notifications: "loading" }).status).toBe("pending");
    });
  });
});
