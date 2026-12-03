import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { PendingList, type PendingListProps } from "./PendingList";
import { PendingScreen } from "./PendingScreen";
import { correctionSteps, woffuUrl } from "./pending";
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

describe("woffuUrl", () => {
  it("builds the company URL for a Woffu host", () => {
    expect(woffuUrl("acme.woffu.com")).toBe("https://acme.woffu.com/");
    expect(woffuUrl("ACME-es.Woffu.com")).toBe("https://acme-es.woffu.com/");
  });

  it("refuses anything that is not a single *.woffu.com host", () => {
    for (const host of [
      null,
      "",
      "woffu.com",
      "evil.com",
      "acme.woffu.com.evil.com",
      "acme.woffu.com/path",
      "a.b.woffu.com",
      "acme.woffu.com:8443",
      "-acme.woffu.com",
      "https://acme.woffu.com",
      "app.woffu.com",
      "WWW.woffu.com",
    ]) {
      expect(woffuUrl(host), String(host)).toBeNull();
    }
  });
});

describe("correctionSteps", () => {
  it("names the day, the sign kind and the theoretical time", () => {
    expect(correctionSteps(decision("missed", { date: "2026-12-02", kind: "out", planned: "2026-12-02T17:00:00" }))).toBe(
      "En Woffu, abre Presencia, elige el 02/12, pulsa Modificar y añade la salida de las 17:00. Si tu empresa lo pide, quedará pendiente de validar.",
    );
  });
});

function setupList(overrides: Partial<PendingListProps> = {}) {
  const props: PendingListProps = {
    decisions: [decision("missed", { id: "x" })],
    today: "2026-12-03",
    busyId: null,
    messages: {},
    onSignNow: vi.fn(),
    onIgnore: vi.fn(),
    canOpenWoffu: true,
    openedIds: [],
    onCorrectInWoffu: vi.fn(),
    onCorrected: vi.fn(),
    ...overrides,
  };
  render(<PendingList {...props} />);
  return props;
}

describe("PendingList: correct in Woffu", () => {
  it("offers Corregir en Woffu next to the existing actions", () => {
    setupList();
    const card = screen.getByRole("article");
    expect(within(card).getByRole("button", { name: "Corregir en Woffu" })).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: "Fichar ahora" })).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: "Ignorar" })).toBeInTheDocument();
  });

  it("says Revisar en Woffu for an unconfirmed sign", () => {
    setupList({ decisions: [decision("unconfirmed", { id: "x" })] });
    expect(screen.getByRole("button", { name: "Revisar en Woffu" })).toBeInTheDocument();
  });

  it("hides the button when Woffu cannot be opened", () => {
    setupList({ canOpenWoffu: false });
    expect(screen.queryByRole("button", { name: /en Woffu/ })).not.toBeInTheDocument();
  });

  it("calls the handler with the decision id", async () => {
    const props = setupList();
    await userEvent.click(screen.getByRole("button", { name: "Corregir en Woffu" }));
    expect(props.onCorrectInWoffu).toHaveBeenCalledWith("x");
  });

  it("shows the steps and Ya lo corregí once Woffu was opened for that card", async () => {
    const props = setupList({
      decisions: [decision("missed", { id: "x" }), decision("catchUp", { id: "y" })],
      openedIds: ["x"],
    });
    const [opened, other] = screen.getAllByRole("article");
    expect(within(opened).getByText(/abre Presencia, elige el 03\/12/)).toBeInTheDocument();
    expect(within(other).queryByText(/abre Presencia/)).not.toBeInTheDocument();
    expect(within(other).queryByRole("button", { name: "Ya lo corregí" })).not.toBeInTheDocument();
    await userEvent.click(within(opened).getByRole("button", { name: "Ya lo corregí" }));
    expect(props.onCorrected).toHaveBeenCalledWith("x");
  });

  it("disables Corregir en Woffu while the card is busy", () => {
    setupList({ busyId: "x" });
    expect(screen.getByRole("button", { name: "Corregir en Woffu" })).toBeDisabled();
  });
});

describe("PendingScreen: correct in Woffu", () => {
  let backend: ReturnType<typeof createBackend>;
  const base = (overrides: Partial<ScreenProps> = {}): ScreenProps => ({
    snapshot: snapshot({ date: "2026-12-03", pending: [decision("missed", { id: "x" })], pendingCount: 1 }),
    session: session(),
    settings: settings(),
    refresh: vi.fn().mockResolvedValue(undefined),
    refreshSnapshot: vi.fn().mockResolvedValue(undefined),
    refreshSession: vi.fn().mockResolvedValue(undefined),
    applySettings: vi.fn(),
    navigate: vi.fn(),
    ...overrides,
  });

  beforeEach(() => {
    backend = createBackend();
  });

  it("asks the backend to open the company Woffu without resolving the decision", async () => {
    render(<PendingScreen {...base()} />);
    await userEvent.click(screen.getByRole("button", { name: "Corregir en Woffu" }));
    // The backend builds the address from the stored session; the window passes none.
    expect(backend.calls().filter(([cmd]) => cmd === "open_woffu")).toEqual([["open_woffu", undefined]]);
    expect(backend.calls().filter(([cmd]) => cmd === "resolve_decision")).toEqual([]);
    expect(await screen.findByRole("button", { name: "Ya lo corregí" })).toBeInTheDocument();
  });

  it("resolves the decision as handled when the user says it is corrected", async () => {
    const props = base();
    render(<PendingScreen {...props} />);
    await userEvent.click(screen.getByRole("button", { name: "Corregir en Woffu" }));
    await userEvent.click(await screen.findByRole("button", { name: "Ya lo corregí" }));
    await waitFor(() => expect(props.refreshSnapshot).toHaveBeenCalled());
    expect(backend.calls()).toContainEqual(["resolve_decision", { id: "x", action: "ignore" }]);
  });

  it("shows a message when the browser cannot be opened", async () => {
    backend.on("open_woffu", () => {
      throw { error: "unavailable" };
    });
    render(<PendingScreen {...base()} />);
    await userEvent.click(screen.getByRole("button", { name: "Corregir en Woffu" }));
    expect(await screen.findByText("No se pudo abrir Woffu en el navegador.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Ya lo corregí" })).not.toBeInTheDocument();
  });

  it.each([
    ["noSession", "No hay sesión iniciada en Woffu."],
    ["keychainUnavailable", "No se pudo acceder al llavero del sistema."],
  ])("explains why Woffu could not be opened: %s", async (code, message) => {
    backend.on("open_woffu", () => {
      throw { error: code };
    });
    render(<PendingScreen {...base()} />);
    await userEvent.click(screen.getByRole("button", { name: "Corregir en Woffu" }));
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByText("No se pudo abrir Woffu en el navegador.")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Ya lo corregí" })).not.toBeInTheDocument();
  });

  it("does not offer the button without a valid Woffu host", () => {
    render(<PendingScreen {...base({ session: session({ host: "evil.com" }) })} />);
    expect(screen.queryByRole("button", { name: /en Woffu/ })).not.toBeInTheDocument();
  });
});
