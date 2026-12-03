import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { planEntry, session, settings, snapshot, TODAY } from "@/test/fixtures";
import type { ScreenProps } from "@/app/types";

const plugin = vi.hoisted(() => ({
  isEnabled: vi.fn(),
  enable: vi.fn(),
  disable: vi.fn(),
  isPermissionGranted: vi.fn(),
  requestPermission: vi.fn(),
}));
const ipc = vi.hoisted(() => ({ openWoffuLogin: vi.fn(), updateSettings: vi.fn() }));
vi.mock("@tauri-apps/plugin-autostart", () => ({ isEnabled: plugin.isEnabled, enable: plugin.enable, disable: plugin.disable }));
vi.mock("@tauri-apps/plugin-notification", () => ({ isPermissionGranted: plugin.isPermissionGranted, requestPermission: plugin.requestPermission }));
vi.mock("@/lib/ipc", async (orig) => ({ ...(await orig<typeof import("@/lib/ipc")>()), openWoffuLogin: ipc.openWoffuLogin, updateSettings: ipc.updateSettings }));

import { DoctorScreen } from "./DoctorScreen";
import { DoctorView } from "./DoctorView";

function props(overrides: Partial<ScreenProps> = {}): ScreenProps {
  return {
    snapshot: snapshot({ date: TODAY, day: "working", plan: [planEntry()], nextSign: planEntry() }),
    session: session(),
    settings: settings(),
    refresh: vi.fn().mockResolvedValue(undefined),
    refreshSnapshot: vi.fn().mockResolvedValue(undefined),
    refreshSession: vi.fn().mockResolvedValue(undefined),
    applySettings: vi.fn(),
    navigate: vi.fn(),
    ...overrides,
  };
}

beforeEach(() => {
  vi.useRealTimers();
  Object.values(plugin).forEach((m) => m.mockReset());
  ipc.openWoffuLogin.mockReset().mockResolvedValue(undefined);
  ipc.updateSettings.mockReset().mockResolvedValue(settings({ autostart: true }));
  plugin.isEnabled.mockResolvedValue(true);
  plugin.isPermissionGranted.mockResolvedValue(true);
});

describe("DoctorView", () => {
  it("renders each item with an accessible status icon and message", () => {
    render(
      <DoctorView
        busy={null}
        onFix={() => {}}
        items={[
          { id: "session", label: "Sesión de Woffu", status: "ok", message: "Sesión activa." },
          { id: "dryRun", label: "Modo prueba", status: "warn", message: "Modo prueba activado.", fix: { action: "openSettings", label: "Abrir Ajustes" } },
          { id: "calendar", label: "Calendario sincronizado", status: "error", message: "Sin conexión." },
        ]}
      />,
    );
    expect(screen.getByRole("img", { name: "Correcto" })).toBeInTheDocument();
    expect(screen.getByRole("img", { name: "Advertencia" })).toBeInTheDocument();
    expect(screen.getByRole("img", { name: "Error" })).toBeInTheDocument();
    expect(screen.getByText("Sin conexión.")).toBeInTheDocument();
  });

  it("calls onFix with the item's action", async () => {
    const onFix = vi.fn();
    render(
      <DoctorView busy={null} onFix={onFix} items={[{ id: "dryRun", label: "Modo prueba", status: "warn", message: "x", fix: { action: "openSettings", label: "Abrir Ajustes" } }]} />,
    );
    await userEvent.click(screen.getByRole("button", { name: /Abrir Ajustes/ }));
    expect(onFix).toHaveBeenCalledWith("openSettings");
  });
});

describe("DoctorScreen container", () => {
  it("shows the autostart warning without crashing when the plugin fails (dev)", async () => {
    plugin.isEnabled.mockRejectedValue(new Error("plugin not found"));
    render(<DoctorScreen {...props()} />);
    expect(await screen.findByText("Solo disponible en la versión instalada")).toBeInTheDocument();
    expect(screen.getByTestId("doctor-screen")).toBeInTheDocument();
  });

  it("requests notification permission as the fix", async () => {
    plugin.isPermissionGranted.mockResolvedValue(false);
    plugin.requestPermission.mockResolvedValue("granted");
    render(<DoctorScreen {...props()} />);
    await userEvent.click(await screen.findByRole("button", { name: /Permitir/ }));
    expect(plugin.requestPermission).toHaveBeenCalled();
    await waitFor(() => expect(screen.getByTestId("check-notifications")).toHaveAttribute("data-status", "ok"));
  });

  it("enables autostart through the persisted settings, not the plugin directly", async () => {
    plugin.isEnabled.mockResolvedValueOnce(false).mockResolvedValue(true);
    const applySettings = vi.fn();
    render(<DoctorScreen {...props({ applySettings })} />);
    await userEvent.click(await screen.findByRole("button", { name: /Activar/ }));
    expect(ipc.updateSettings).toHaveBeenCalledWith({ autostart: true });
    expect(plugin.enable).not.toHaveBeenCalled();
    await waitFor(() => expect(applySettings).toHaveBeenCalledWith(settings({ autostart: true })));
    await waitFor(() => expect(screen.getByTestId("check-autostart")).toHaveAttribute("data-status", "ok"));
  });

  it("opens the Woffu login when the session is missing", async () => {
    render(<DoctorScreen {...props({ session: session({ loggedIn: false }) })} />);
    await userEvent.click(await screen.findByRole("button", { name: /Iniciar sesión/ }));
    expect(ipc.openWoffuLogin).toHaveBeenCalled();
  });

  it("navigates to settings from the dry-run item", async () => {
    const p = props({ snapshot: snapshot({ date: TODAY, day: "working", plan: [planEntry()], nextSign: planEntry(), dryRun: true }) });
    render(<DoctorScreen {...p} />);
    await userEvent.click(await screen.findByRole("button", { name: /Abrir Ajustes/ }));
    expect(p.navigate).toHaveBeenCalledWith("settings");
  });
});
