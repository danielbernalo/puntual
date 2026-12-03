import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsScreen } from "./SettingsScreen";
import { invalidSettingsMessage } from "./settings";
import type { ScreenProps } from "@/app/types";
import { createBackend } from "@/test/backend";
import { session, settings, snapshot } from "@/test/fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

let backend: ReturnType<typeof createBackend>;

function setup(overrides: Partial<ScreenProps> = {}) {
  const props: ScreenProps = {
    snapshot: snapshot(),
    session: session(),
    settings: settings(),
    refresh: vi.fn().mockResolvedValue(undefined),
    refreshSnapshot: vi.fn().mockResolvedValue(undefined),
    refreshSession: vi.fn().mockResolvedValue(undefined),
    applySettings: vi.fn(),
    navigate: vi.fn(),
    ...overrides,
  };
  render(<SettingsScreen {...props} />);
  return props;
}

const updates = () => backend.calls().filter(([command]) => command === "update_settings");

beforeEach(() => {
  backend = createBackend();
});

describe("Cuenta", () => {
  it("shows the company host", () => {
    setup();
    expect(screen.getByText("acme.woffu.com")).toBeInTheDocument();
  });

  it("asks for confirmation before logging out", async () => {
    const props = setup();
    await userEvent.click(screen.getByRole("button", { name: "Cerrar sesión" }));
    expect(backend.calls().some(([c]) => c === "logout")).toBe(false);
    const dialog = screen.getByRole("alertdialog");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cerrar sesión" }));
    await waitFor(() => expect(props.refreshSession).toHaveBeenCalled());
    expect(backend.calls().some(([c]) => c === "logout")).toBe(true);
  });

  it("cancels the logout", async () => {
    setup();
    await userEvent.click(screen.getByRole("button", { name: "Cerrar sesión" }));
    await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancelar" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(backend.calls().some(([c]) => c === "logout")).toBe(false);
  });

  it("shows a message when logout fails", async () => {
    backend.on("logout", () => {
      throw "boom";
    });
    setup();
    await userEvent.click(screen.getByRole("button", { name: "Cerrar sesión" }));
    await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cerrar sesión" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Ocurrió un error inesperado.");
  });
});

describe("confirmation dialog", () => {
  it.each([
    ["logout", () => screen.getByRole("button", { name: "Cerrar sesión" })],
    ["dry run off", () => screen.getByRole("switch", { name: "Modo prueba" })],
  ])("opens as a modal over the page for %s", async (_name, trigger) => {
    setup();
    await userEvent.click(trigger());
    const dialog = screen.getByRole("alertdialog");
    expect(dialog.closest("section")).toBeNull();
    expect(dialog).toContainElement(document.activeElement as HTMLElement);
  });

  it("closes with Escape without doing anything", async () => {
    setup();
    await userEvent.click(screen.getByRole("button", { name: "Cerrar sesión" }));
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(backend.calls().some(([c]) => c === "logout")).toBe(false);
  });
});

describe("Modo prueba", () => {
  it("explains that Puntual only notifies while it is on", () => {
    setup();
    expect(screen.getByRole("switch", { name: "Modo prueba" })).toBeChecked();
    expect(screen.getByText(/solo avisa y nunca ficha/i)).toBeInTheDocument();
  });

  it("asks for explicit confirmation before turning it off", async () => {
    const props = setup();
    await userEvent.click(screen.getByRole("switch", { name: "Modo prueba" }));
    expect(updates()).toHaveLength(0);
    const dialog = screen.getByRole("alertdialog");
    expect(dialog).toHaveTextContent(/fichajes reales/i);
    backend.on("update_settings", () => settings({ dryRun: false }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Desactivar modo prueba" }));
    await waitFor(() => expect(props.applySettings).toHaveBeenCalledWith(settings({ dryRun: false })));
    expect(updates()).toEqual([["update_settings", { settings: { dryRun: false } }]]);
    expect(props.refreshSnapshot).toHaveBeenCalled();
  });

  it("keeps it on when the confirmation is cancelled", async () => {
    setup();
    await userEvent.click(screen.getByRole("switch", { name: "Modo prueba" }));
    await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancelar" }));
    expect(updates()).toHaveLength(0);
    expect(screen.getByRole("switch", { name: "Modo prueba" })).toBeChecked();
  });

  it("turns it on without confirmation", async () => {
    const props = setup({ settings: settings({ dryRun: false }) });
    backend.on("update_settings", () => settings({ dryRun: true }));
    await userEvent.click(screen.getByRole("switch", { name: "Modo prueba" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    await waitFor(() => expect(props.applySettings).toHaveBeenCalledWith(settings({ dryRun: true })));
    expect(updates()).toEqual([["update_settings", { settings: { dryRun: true } }]]);
  });
});

describe("Interruptores", () => {
  it("saves autostart", async () => {
    const props = setup();
    backend.on("update_settings", () => settings({ autostart: false }));
    await userEvent.click(screen.getByRole("switch", { name: "Iniciar con el sistema" }));
    await waitFor(() => expect(props.applySettings).toHaveBeenCalled());
    expect(updates()).toEqual([["update_settings", { settings: { autostart: false } }]]);
  });

  it("saves sign breaks", async () => {
    const props = setup();
    backend.on("update_settings", () => settings({ signBreaks: true }));
    await userEvent.click(screen.getByRole("switch", { name: "Fichar pausas" }));
    await waitFor(() => expect(props.applySettings).toHaveBeenCalled());
    expect(updates()).toEqual([["update_settings", { settings: { signBreaks: true } }]]);
  });
});

describe("Ventana de variación", () => {
  it("shows the saved values with ranges 0-15", () => {
    setup();
    const entradaAntes = screen.getByRole("slider", { name: "Entrada: minutos antes" });
    expect(entradaAntes).toHaveValue("6");
    expect(entradaAntes).toHaveAttribute("max", "15");
    expect(screen.getByRole("slider", { name: "Salida: minutos después" })).toHaveValue("8");
  });

  it("keeps Guardar disabled until something changes", () => {
    setup();
    expect(screen.getByRole("button", { name: "Guardar cambios" })).toBeDisabled();
  });

  it("saves the whole window and refreshes", async () => {
    const props = setup();
    const saved = settings({ window: { in_early: 10, in_late: 1, out_early: 0, out_late: 8 } });
    backend.on("update_settings", () => saved);
    fireEvent.change(screen.getByRole("slider", { name: "Entrada: minutos antes" }), { target: { value: "10" } });
    await userEvent.click(screen.getByRole("button", { name: "Guardar cambios" }));
    await waitFor(() => expect(props.applySettings).toHaveBeenCalledWith(saved));
    expect(updates()).toEqual([
      [
        "update_settings",
        { settings: { window: { in_early: 10, in_late: 1, out_early: 0, out_late: 8 }, catchUpMinutes: 10 } },
      ],
    ]);
    expect(props.refreshSnapshot).toHaveBeenCalled();
  });

  it("saves the catch-up margin", async () => {
    const props = setup();
    backend.on("update_settings", () => settings({ catchUpMinutes: 30 }));
    fireEvent.change(screen.getByRole("slider", { name: "Margen para fichar con retraso" }), {
      target: { value: "30" },
    });
    await userEvent.click(screen.getByRole("button", { name: "Guardar cambios" }));
    await waitFor(() => expect(props.applySettings).toHaveBeenCalled());
    expect(updates()[0][1]).toMatchObject({ settings: { catchUpMinutes: 30 } });
  });

  it("shows the backend reason in Spanish when the window is refused", async () => {
    setup();
    backend.on("update_settings", () => {
      throw { error: "invalidSettings", detail: { reason: "outLateBelowInLate" } };
    });
    fireEvent.change(screen.getByRole("slider", { name: "Entrada: minutos después" }), { target: { value: "12" } });
    await userEvent.click(screen.getByRole("button", { name: "Guardar cambios" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "La salida debe poder retrasarse al menos tanto como la entrada.",
    );
    expect(screen.getByRole("button", { name: "Guardar cambios" })).toBeEnabled();
  });
});

describe("invalidSettingsMessage", () => {
  it("maps every reason", () => {
    expect(invalidSettingsMessage({ reason: "windowTooWide", limit: 30 })).toBe(
      "Cada ventana puede durar como máximo 30 minutos.",
    );
    expect(invalidSettingsMessage({ reason: "catchUpTooLong", limit: 60 })).toBe(
      "El margen para fichar con retraso puede ser como máximo de 60 minutos.",
    );
    expect(invalidSettingsMessage({ reason: "outLateBelowInLate" })).toBe(
      "La salida debe poder retrasarse al menos tanto como la entrada.",
    );
  });
});

describe("failures of an immediate toggle", () => {
  it("shows the error and leaves the switch as saved", async () => {
    setup();
    backend.on("update_settings", () => {
      throw { error: "keychainUnavailable" };
    });
    await userEvent.click(screen.getByRole("switch", { name: "Fichar pausas" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("No se pudo acceder al llavero del sistema.");
    expect(screen.getByRole("switch", { name: "Fichar pausas" })).not.toBeChecked();
  });
});
