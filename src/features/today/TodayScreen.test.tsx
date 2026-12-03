import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { TodayScreen, type TodayScreenProps } from "./TodayScreen";
import { pendingDecision, planEntry, session, snapshot, woffuSign } from "@/test/fixtures";

const NOW = new Date("2026-12-03T10:00:00");

function setup(overrides: Partial<TodayScreenProps> = {}) {
  const props: TodayScreenProps = {
    snapshot: snapshot({ plan: [planEntry()] }),
    session: session(),
    now: NOW,
    busy: false,
    notice: null,
    onSignNow: vi.fn(),
    onTogglePause: vi.fn(),
    onResolve: vi.fn(),
    ...overrides,
  };
  render(<TodayScreen {...props} />);
  return props;
}

const fullDay = [
  planEntry({ kind: "in", theoretical: "2026-12-03T08:00:00", planned: "2026-12-03T08:02:00", status: "done" }),
  planEntry({ kind: "out", theoretical: "2026-12-03T14:00:00", planned: "2026-12-03T14:03:00", status: "planned" }),
  planEntry({ kind: "in", theoretical: "2026-12-03T15:00:00", planned: "2026-12-03T15:00:00", status: "planned" }),
  planEntry({ kind: "out", theoretical: "2026-12-03T17:00:00", planned: "2026-12-03T17:04:00", status: "planned" }),
];

describe("TodayScreen", () => {
  it("shows Trabajando after an entry and the scheduled total", () => {
    setup({
      snapshot: snapshot({
        plan: fullDay,
        woffuSigns: [woffuSign({ at: "2026-12-03T08:02:00", kind: "in" })],
        theoreticalMinutes: 480,
      }),
    });
    expect(screen.getByText("Trabajando")).toBeInTheDocument();
    expect(screen.getByText(/de 8h/)).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: "Progreso de la jornada" })).toHaveAttribute(
      "aria-valuenow",
      "118",
    );
  });

  it("reads the state and the worked time from Woffu, not from the plan rows", () => {
    // The reporter's day: entry by hand, then "Fichar ahora" twice.
    setup({
      now: new Date("2026-12-03T13:23:00"),
      snapshot: snapshot({
        plan: [
          planEntry({ kind: "in", theoretical: "2026-12-03T08:00:00", planned: "2026-12-03T07:56:00", status: "notNeeded" }),
          planEntry({ kind: "out", theoretical: "2026-12-03T17:00:00", planned: "2026-12-03T17:02:00", status: "planned" }),
        ],
        woffuSigns: [
          woffuSign({ at: "2026-12-03T08:05:33", kind: "in" }),
          woffuSign({ at: "2026-12-03T13:21:46", kind: "out" }),
          woffuSign({ at: "2026-12-03T13:22:37", kind: "in" }),
        ],
        theoreticalMinutes: 480,
      }),
    });
    expect(screen.getByText("Trabajando")).toBeInTheDocument();
    expect(screen.getByText("5h 17min de 8h")).toBeInTheDocument();
    const rows = within(screen.getByRole("table", { name: "Plan de fichajes" })).getAllByRole("row");
    expect(within(rows[1]).getByText("No hizo falta")).toBeInTheDocument();
    expect(within(rows[2]).getByText("Pendiente")).toBeInTheDocument();
    const signs = screen.getByRole("list", { name: "Fichajes en Woffu" });
    expect(within(signs).getAllByRole("listitem").map((item) => item.textContent)).toEqual([
      "Entrada 08:05",
      "Salida 13:21",
      "Entrada 13:22",
    ]);
    expect(screen.getByRole("heading", { name: "Fichajes en Woffu" })).toBeInTheDocument();
  });

  it("shows Fuera after a manual exit even if the plan rows are done", () => {
    setup({
      now: new Date("2026-12-03T16:30:00"),
      snapshot: snapshot({
        plan: [planEntry({ status: "done" }), planEntry({ kind: "out", theoretical: "2026-12-03T17:00:00", status: "planned" })],
        woffuSigns: [woffuSign({ at: "2026-12-03T08:00:00", kind: "in" }), woffuSign({ at: "2026-12-03T16:00:00", kind: "out" })],
        theoreticalMinutes: 480,
      }),
    });
    expect(screen.getByText("Fuera")).toBeInTheDocument();
    expect(screen.getByText("8h de 8h")).toBeInTheDocument();
  });

  it("caps the bar at full width but shows the real worked time", () => {
    setup({
      snapshot: snapshot({
        woffuSigns: [woffuSign({ at: "2026-12-03T08:00:00", kind: "in" })],
        theoreticalMinutes: 60,
      }),
    });
    expect(screen.getByText("2h de 1h")).toBeInTheDocument();
    const bar = screen.getByRole("progressbar", { name: "Progreso de la jornada" });
    expect(bar.firstElementChild).toHaveStyle({ width: "100%" });
  });

  it("labels a simulated sign as Modo prueba", () => {
    setup({ snapshot: snapshot({ plan: [planEntry({ status: "dryRun" })] }) });
    const table = screen.getByRole("table", { name: "Plan de fichajes" });
    expect(within(table).getByText("Modo prueba")).toBeInTheDocument();
  });

  it("shows Fuera before the first sign", () => {
    setup({ snapshot: snapshot({ plan: [planEntry()] }) });
    expect(screen.getByText("Fuera")).toBeInTheDocument();
  });

  it("shows Pausado hoy when paused and offers Reanudar", async () => {
    const props = setup({ snapshot: snapshot({ plan: fullDay, paused: true }) });
    expect(screen.getByText("Pausado hoy")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Reanudar" }));
    expect(props.onTogglePause).toHaveBeenCalledWith(false);
  });

  it("pauses from Pausar hoy", async () => {
    const props = setup();
    await userEvent.click(screen.getByRole("button", { name: "Pausar hoy" }));
    expect(props.onTogglePause).toHaveBeenCalledWith(true);
  });

  it("lists the plan with TEÓRICO, PLANIFICADO and REAL columns", () => {
    setup({ snapshot: snapshot({ plan: fullDay }) });
    const table = screen.getByRole("table", { name: "Plan de fichajes" });
    expect(within(table).getByRole("columnheader", { name: "TEÓRICO" })).toBeInTheDocument();
    expect(within(table).getByRole("columnheader", { name: "PLANIFICADO" })).toBeInTheDocument();
    expect(within(table).getByRole("columnheader", { name: "REAL" })).toBeInTheDocument();
    const rows = within(table).getAllByRole("row");
    expect(rows).toHaveLength(5);
    expect(within(rows[1]).getByText("Entrada")).toBeInTheDocument();
    expect(within(rows[1]).getByText("08:00")).toBeInTheDocument();
    expect(within(rows[1]).getByText("08:02")).toBeInTheDocument();
    expect(within(rows[1]).getByText("Hecho")).toBeInTheDocument();
    expect(within(rows[2]).getByText("Pendiente")).toBeInTheDocument();
  });

  it("shows the Modo prueba badge in dry run only", () => {
    setup({ snapshot: snapshot({ dryRun: true, plan: [planEntry()] }) });
    expect(screen.getByText("Modo prueba")).toBeInTheDocument();
  });

  it("does not show the badge outside dry run", () => {
    setup();
    expect(screen.queryByText("Modo prueba")).not.toBeInTheDocument();
  });

  it("shows a holiday as a big chip with no plan rows", () => {
    setup({
      snapshot: snapshot({ day: "holiday", dayNames: ["Inmaculada Concepción"], plan: [planEntry()] }),
    });
    expect(screen.getByText("Festivo · Inmaculada Concepción")).toBeInTheDocument();
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
  });

  it.each([
    ["vacation", [], "Vacaciones"],
    ["weekend", [], "Fin de semana"],
    ["absence", ["Cita médica"], "Ausencia · Cita médica"],
  ] as const)("names a %s day", (day, dayNames, label) => {
    setup({ snapshot: snapshot({ day, dayNames: [...dayNames] }) });
    expect(screen.getByText(label)).toBeInTheDocument();
  });

  it("warns about yesterday's missed sign and navigates to Pendientes", async () => {
    const props = setup({
      snapshot: snapshot({ pending: [pendingDecision()], pendingCount: 1, plan: [planEntry()] }),
    });
    expect(screen.getByText("⚠ Ayer: falta salida 17:00")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Resolver" }));
    expect(props.onResolve).toHaveBeenCalled();
  });

  it("calls sign now", async () => {
    const props = setup();
    await userEvent.click(screen.getByRole("button", { name: "Fichar ahora" }));
    expect(props.onSignNow).toHaveBeenCalled();
  });

  it("disables Fichar ahora without a session or while busy", () => {
    setup({ session: session({ loggedIn: false }) });
    expect(screen.getByRole("button", { name: "Fichar ahora" })).toBeDisabled();
  });

  it("disables Fichar ahora while busy", () => {
    setup({ busy: true });
    expect(screen.getByRole("button", { name: "Fichar ahora" })).toBeDisabled();
  });

  it("shows the notice from the last action", () => {
    setup({ notice: { tone: "error", text: "No hay sesión iniciada en Woffu." } });
    expect(screen.getByRole("status")).toHaveTextContent("No hay sesión iniciada en Woffu.");
  });

  it("shows a Spanish banner for the last error", () => {
    setup({ snapshot: snapshot({ lastError: "network", plan: [planEntry()] }) });
    expect(screen.getByRole("alert")).toHaveTextContent("No se pudo conectar con Woffu");
  });
});
