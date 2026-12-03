import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CalendarScreen } from "./CalendarScreen";
import { createBackend, type Backend } from "@/test/backend";
import { session, settings, snapshot } from "@/test/fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

const NOW = new Date("2026-12-03T10:00:00");

function monthDays(year: number, month: number) {
  const last = new Date(year, month, 0).getDate();
  const pad = (n: number) => String(n).padStart(2, "0");
  return Array.from({ length: last }, (_, i) => {
    const date = `${year}-${pad(month)}-${pad(i + 1)}`;
    const weekday = new Date(year, month - 1, i + 1).getDay();
    const kind = weekday === 0 || weekday === 6 ? "weekend" : "working";
    return { date, kind, names: [] as string[] };
  });
}

function december() {
  return monthDays(2026, 12).map((day) => {
    if (day.date === "2026-12-08") return { ...day, kind: "holiday", names: ["Inmaculada Concepción"] };
    if (day.date === "2026-12-09") return { ...day, kind: "vacation", names: ["Vacaciones"] };
    if (day.date === "2026-12-10") return { ...day, kind: "absence", names: ["Baja médica"] };
    if (day.date === "2026-12-11") return { ...day, kind: "unknown", names: [] };
    return day;
  });
}

let backend: Backend;
const navigate = vi.fn();

function setup() {
  backend = createBackend({
    calendar_month: (args) => {
      const { year, month } = args as { year: number; month: number };
      return year === 2026 && month === 12 ? december() : monthDays(year, month);
    },
    day_detail: (args) => {
      const { date } = args as { date: string };
      return {
        date,
        kind: "working",
        names: [],
        slots: [
          { start: "08:00", end: "14:00" },
          { start: "15:00", end: "17:00" },
        ],
        signs: [
          { time: "08:02", kind: "in" },
          { time: "14:01", kind: "out" },
        ],
      };
    },
  });
  return render(
    <CalendarScreen
      snapshot={snapshot()}
      session={session()}
      settings={settings()}
      refresh={vi.fn()}
      refreshSnapshot={vi.fn()}
      refreshSession={vi.fn()}
      applySettings={vi.fn()}
      navigate={navigate}
      now={NOW}
    />,
  );
}

const day = (name: RegExp) => screen.findByRole("button", { name });

beforeEach(() => {
  navigate.mockReset();
});

describe("CalendarScreen", () => {
  it("shows a loading skeleton, then the month in Spanish with Monday first", async () => {
    setup();
    expect(screen.getByRole("status", { name: "Cargando calendario" })).toBeInTheDocument();
    expect(await screen.findByText("diciembre 2026")).toBeInTheDocument();
    const headers = screen.getAllByRole("columnheader").map((h) => h.textContent);
    expect(headers).toEqual(["L", "M", "X", "J", "V", "S", "D"]);
    expect(backend.calls()[0]).toEqual(["calendar_month", { year: 2026, month: 12 }]);
    expect(screen.queryByRole("status", { name: "Cargando calendario" })).not.toBeInTheDocument();
  });

  it("places the 1st under its weekday (Tuesday)", async () => {
    setup();
    const first = await day(/^1 de diciembre/);
    const cells = screen.getAllByRole("gridcell");
    expect(cells[0]).toBeEmptyDOMElement();
    expect(cells[1]).toContainElement(first);
  });

  it("marks each day with its kind", async () => {
    setup();
    const kind = async (name: RegExp) => (await day(name)).getAttribute("data-kind");
    expect(await kind(/^2 de diciembre/)).toBe("working");
    expect(await kind(/^5 de diciembre/)).toBe("weekend");
    expect(await kind(/^8 de diciembre/)).toBe("holiday");
    expect(await kind(/^9 de diciembre/)).toBe("vacation");
    expect(await kind(/^10 de diciembre/)).toBe("absence");
    expect(await kind(/^11 de diciembre/)).toBe("unknown");
  });

  it("names the kind and the holiday in the accessible name of a day", async () => {
    setup();
    expect(await day(/^8 de diciembre, festivo: Inmaculada Concepción/)).toBeInTheDocument();
    expect(await day(/^2 de diciembre, laborable/)).toBeInTheDocument();
  });

  it("highlights today", async () => {
    setup();
    expect(await day(/^3 de diciembre/)).toHaveAttribute("aria-current", "date");
  });

  it("shows a legend for every dot color", async () => {
    setup();
    await screen.findByText("diciembre 2026");
    const legend = screen.getByRole("list", { name: "Leyenda" });
    const labels = within(legend)
      .getAllByRole("listitem")
      .map((li) => li.textContent);
    expect(labels).toEqual(["Laborable", "Festivo", "Vacaciones", "Ausencia", "Fin de semana", "Sin datos"]);
  });

  it("shows the schedule and the registered signs of the clicked day", async () => {
    const user = userEvent.setup();
    setup();
    await user.click(await day(/^2 de diciembre/));
    const detail = await screen.findByRole("region", { name: "Detalle del 2 de diciembre" });
    expect(backend.calls()).toContainEqual(["day_detail", { date: "2026-12-02" }]);
    expect(within(detail).getByText("08:00–14:00")).toBeInTheDocument();
    expect(within(detail).getByText("15:00–17:00")).toBeInTheDocument();
    expect(within(detail).getByText("Entrada")).toBeInTheDocument();
    expect(within(detail).getByText("08:02")).toBeInTheDocument();
    expect(within(detail).getByText("Salida")).toBeInTheDocument();
    expect(within(detail).getByText("14:01")).toBeInTheDocument();
    expect(await day(/^2 de diciembre/)).toHaveAttribute("aria-pressed", "true");
  });

  it("shows the holiday name and no schedule for a holiday", async () => {
    const user = userEvent.setup();
    setup();
    backend.on("day_detail", () => ({
      date: "2026-12-08",
      kind: "holiday",
      names: ["Inmaculada Concepción"],
      slots: [],
      signs: [],
    }));
    await user.click(await day(/^8 de diciembre/));
    const detail = await screen.findByRole("region", { name: "Detalle del 8 de diciembre" });
    expect(within(detail).getByText("Festivo · Inmaculada Concepción")).toBeInTheDocument();
    expect(within(detail).getByText("Sin horario")).toBeInTheDocument();
    expect(within(detail).getByText("Sin fichajes")).toBeInTheDocument();
  });

  it("goes to the previous and next month", async () => {
    const user = userEvent.setup();
    setup();
    await screen.findByText("diciembre 2026");
    await user.click(screen.getByRole("button", { name: "Mes siguiente" }));
    expect(await screen.findByText("enero 2027")).toBeInTheDocument();
    expect(backend.calls()).toContainEqual(["calendar_month", { year: 2027, month: 1 }]);
    await user.click(screen.getByRole("button", { name: "Mes anterior" }));
    await user.click(screen.getByRole("button", { name: "Mes anterior" }));
    expect(await screen.findByText("noviembre 2026")).toBeInTheDocument();
    expect(backend.calls()).toContainEqual(["calendar_month", { year: 2026, month: 11 }]);
  });

  it("prompts to sign in when there is no session", async () => {
    const user = userEvent.setup();
    setup();
    backend.on("calendar_month", () => {
      throw { error: "noSession" };
    });
    // Re-render path: navigate months to trigger a new load.
    await screen.findByText("diciembre 2026");
    await user.click(screen.getByRole("button", { name: "Mes siguiente" }));
    expect(await screen.findByText("Inicia sesión en Woffu para ver el calendario.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Ir a Hoy" }));
    expect(navigate).toHaveBeenCalledWith("today");
  });

  it("shows an error with a retry for other failures, without raw text", async () => {
    const user = userEvent.setup();
    setup();
    await screen.findByText("diciembre 2026");
    backend.on("calendar_month", () => {
      throw { error: "unavailable", detail: "token abc123" };
    });
    await user.click(screen.getByRole("button", { name: "Mes siguiente" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("No se pudo cargar el calendario.");
    expect(screen.queryByText(/abc123/)).not.toBeInTheDocument();
    backend.on("calendar_month", () => monthDays(2027, 1));
    await user.click(screen.getByRole("button", { name: "Reintentar" }));
    await waitFor(() => expect(screen.queryByRole("alert")).not.toBeInTheDocument());
    expect(screen.getByText("enero 2027")).toBeInTheDocument();
  });

  it("shows an error in the detail without losing the grid", async () => {
    const user = userEvent.setup();
    setup();
    backend.on("day_detail", () => {
      throw { error: "unavailable" };
    });
    await user.click(await day(/^2 de diciembre/));
    expect(await screen.findByRole("alert")).toHaveTextContent("No se pudo cargar el detalle del día.");
    expect(screen.getByText("diciembre 2026")).toBeInTheDocument();
  });
});
