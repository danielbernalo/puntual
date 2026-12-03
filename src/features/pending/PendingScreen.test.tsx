import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { PendingList, type PendingListProps } from "./PendingList";
import { PendingScreen } from "./PendingScreen";
import type { ScreenProps } from "@/app/types";
import { createBackend } from "@/test/backend";
import { pendingDecision, session, settings, snapshot } from "@/test/fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

function decision(
  reason: "catchUp" | "unconfirmed" | "missed" | "rejected",
  overrides: { date?: string; kind?: "in" | "out"; planned?: string; id?: string } = {},
) {
  const date = overrides.date ?? "2026-12-03";
  const planned = overrides.planned ?? `${date}T08:00:00`;
  return pendingDecision({
    id: overrides.id ?? `${reason}-id`,
    reason,
    sign: { date, index: 0, kind: overrides.kind ?? "in", theoretical: planned, planned },
  });
}

function setupList(overrides: Partial<PendingListProps> = {}) {
  const props: PendingListProps = {
    decisions: [],
    today: "2026-12-03",
    busyId: null,
    messages: {},
    onSignNow: vi.fn(),
    onIgnore: vi.fn(),
    canOpenWoffu: false,
    openedIds: [],
    onCorrectInWoffu: vi.fn(),
    onCorrected: vi.fn(),
    ...overrides,
  };
  render(<PendingList {...props} />);
  return props;
}

describe("PendingList", () => {
  it("shows the empty state", () => {
    setupList();
    expect(screen.getByText("No hay nada pendiente")).toBeInTheDocument();
  });

  it("titles a catch-up decision with kind and planned time", () => {
    setupList({ decisions: [decision("catchUp")] });
    expect(screen.getByText("Entrada 08:00 no fichada (PC apagada)")).toBeInTheDocument();
  });

  it("titles a missed decision and shows the date when it is not today", () => {
    setupList({
      decisions: [decision("missed", { date: "2026-12-02", kind: "out", planned: "2026-12-02T17:00:00" })],
    });
    expect(screen.getByText("Falta la salida de las 17:00")).toBeInTheDocument();
    expect(screen.getByText("02/12")).toBeInTheDocument();
  });

  it("does not show a date for today", () => {
    setupList({ decisions: [decision("missed")] });
    expect(screen.queryByText("03/12")).not.toBeInTheDocument();
  });

  it("warns on an unconfirmed sign to check Woffu first", () => {
    setupList({ decisions: [decision("unconfirmed", { planned: "2026-12-03T08:02:00" })] });
    expect(screen.getByText("Woffu no confirmó el fichaje de las 08:02")).toBeInTheDocument();
    expect(screen.getByText(/puede haberse registrado/i)).toBeInTheDocument();
    expect(screen.getByText(/revisa Woffu antes de fichar de nuevo/i)).toBeInTheDocument();
  });

  it("titles a rejected decision", () => {
    setupList({ decisions: [decision("rejected", { kind: "out", planned: "2026-12-03T17:00:00" })] });
    expect(screen.getByText("Woffu rechazó la salida de las 17:00")).toBeInTheDocument();
  });

  it("never offers Registrar", () => {
    setupList({ decisions: [decision("missed")] });
    expect(screen.queryByRole("button", { name: /Registrar/ })).not.toBeInTheDocument();
  });

  it("calls the handlers with the decision id", async () => {
    const props = setupList({ decisions: [decision("missed", { id: "a" }), decision("catchUp", { id: "b" })] });
    const cards = screen.getAllByRole("article");
    await userEvent.click(within(cards[1]).getByRole("button", { name: /Fichar ahora/ }));
    await userEvent.click(within(cards[0]).getByRole("button", { name: /Ignorar/ }));
    expect(props.onSignNow).toHaveBeenCalledWith("b");
    expect(props.onIgnore).toHaveBeenCalledWith("a");
  });

  it("disables the buttons of the busy card only", () => {
    setupList({ decisions: [decision("missed", { id: "a" }), decision("catchUp", { id: "b" })], busyId: "a" });
    const cards = screen.getAllByRole("article");
    expect(within(cards[0]).getByRole("button", { name: /Fichar ahora/ })).toBeDisabled();
    expect(within(cards[0]).getByRole("button", { name: /Ignorar/ })).toBeDisabled();
    expect(within(cards[1]).getByRole("button", { name: /Fichar ahora/ })).toBeEnabled();
  });

  it("shows the message of a card", () => {
    setupList({ decisions: [decision("missed", { id: "a" })], messages: { a: "Solo se puede fichar hoy." } });
    expect(screen.getByRole("alert")).toHaveTextContent("Solo se puede fichar hoy.");
  });
});

describe("PendingScreen", () => {
  let backend: ReturnType<typeof createBackend>;
  const base = (): ScreenProps => ({
    snapshot: snapshot({ date: "2026-12-03", pending: [decision("missed", { id: "x" })], pendingCount: 1 }),
    session: session(),
    settings: settings(),
    refresh: vi.fn().mockResolvedValue(undefined),
    refreshSnapshot: vi.fn().mockResolvedValue(undefined),
    refreshSession: vi.fn().mockResolvedValue(undefined),
    applySettings: vi.fn(),
    navigate: vi.fn(),
  });

  beforeEach(() => {
    backend = createBackend();
  });

  it("resolves with signNow and refreshes the snapshot", async () => {
    const props = base();
    render(<PendingScreen {...props} />);
    await userEvent.click(screen.getByRole("button", { name: /Fichar ahora/ }));
    await waitFor(() => expect(props.refreshSnapshot).toHaveBeenCalled());
    expect(backend.calls()).toContainEqual(["resolve_decision", { id: "x", action: "signNow" }]);
  });

  it("resolves with ignore", async () => {
    const props = base();
    render(<PendingScreen {...props} />);
    await userEvent.click(screen.getByRole("button", { name: /Ignorar/ }));
    await waitFor(() => expect(props.refreshSnapshot).toHaveBeenCalled());
    expect(backend.calls()).toContainEqual(["resolve_decision", { id: "x", action: "ignore" }]);
  });

  it("shows a Spanish message when Woffu fails", async () => {
    backend.on("resolve_decision", () => ({ outcome: "failed", error: "network" }));
    render(<PendingScreen {...base()} />);
    await userEvent.click(screen.getByRole("button", { name: /Fichar ahora/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("No se pudo conectar con Woffu");
    expect(screen.getByRole("button", { name: /Fichar ahora/ })).toBeEnabled();
  });

  it("shows a message when the sign is not for today", async () => {
    backend.on("resolve_decision", () => ({ outcome: "notToday" }));
    render(<PendingScreen {...base()} />);
    await userEvent.click(screen.getByRole("button", { name: /Fichar ahora/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/solo se puede fichar/i);
  });

  it("shows the command error when the call is rejected", async () => {
    backend.on("resolve_decision", () => {
      throw { error: "noSession" };
    });
    render(<PendingScreen {...base()} />);
    await userEvent.click(screen.getByRole("button", { name: /Fichar ahora/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("No hay sesión iniciada en Woffu.");
  });

  it("marks only the clicked card busy while the call is pending", async () => {
    let release: (v: unknown) => void = () => {};
    backend.on("resolve_decision", () => new Promise((r) => (release = r)));
    const props = base();
    props.snapshot = snapshot({
      date: "2026-12-03",
      pending: [decision("missed", { id: "a" }), decision("catchUp", { id: "b" })],
      pendingCount: 2,
    });
    render(<PendingScreen {...props} />);
    const cards = screen.getAllByRole("article");
    await userEvent.click(within(cards[0]).getByRole("button", { name: /Fichar ahora/ }));
    expect(within(cards[0]).getByRole("button", { name: /Fichar ahora/ })).toBeDisabled();
    expect(within(cards[1]).getByRole("button", { name: /Fichar ahora/ })).toBeEnabled();
    release({ outcome: "signed" });
    await waitFor(() => expect(props.refreshSnapshot).toHaveBeenCalled());
  });
});
