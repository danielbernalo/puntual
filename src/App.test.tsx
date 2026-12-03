import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { createBackend, type Backend } from "@/test/backend";
import { pendingDecision, planEntry, session, snapshot } from "@/test/fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

let backend: Backend;

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2026-12-03T10:00:00"));
});
afterEach(() => vi.useRealTimers());

function tabBar() {
  return screen.getByRole("navigation", { name: "Secciones" });
}

describe("App shell", () => {
  it("shows the product name, today's date in Spanish and the settings button", async () => {
    backend = createBackend();
    render(<App />);
    expect(await screen.findByRole("heading", { name: "Puntual" })).toBeInTheDocument();
    expect(screen.getByText("Jue 03 dic 2026")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Ajustes" })).toBeInTheDocument();
  });

  it("loads the snapshot, the session and the settings on mount", async () => {
    backend = createBackend();
    render(<App />);
    await screen.findByRole("button", { name: "Fichar ahora" });
    const commands = backend.calls().map(([c]) => c);
    expect(commands).toEqual(expect.arrayContaining(["status_snapshot", "session_status", "get_settings"]));
  });

  it("shows the tab bar with the pending count", async () => {
    backend = createBackend({
      status_snapshot: () => snapshot({ pending: [pendingDecision()], pendingCount: 1 }),
    });
    render(<App />);
    const nav = await screen.findByRole("navigation", { name: "Secciones" });
    expect(within(nav).getByRole("button", { name: "Hoy" })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: "Calendario" })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: "Pendientes (1)" })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: "Diag" })).toBeInTheDocument();
  });

  it("omits the count when nothing is pending", async () => {
    backend = createBackend();
    render(<App />);
    await screen.findByRole("navigation", { name: "Secciones" });
    expect(within(tabBar()).getByRole("button", { name: "Pendientes" })).toBeInTheDocument();
  });

  it("navigates between screens and to Ajustes", async () => {
    backend = createBackend();
    render(<App />);
    await screen.findByRole("navigation", { name: "Secciones" });
    await userEvent.click(within(tabBar()).getByRole("button", { name: "Calendario" }));
    expect(screen.getByTestId("calendar-screen")).toBeInTheDocument();
    await userEvent.click(within(tabBar()).getByRole("button", { name: "Pendientes" }));
    expect(screen.getByTestId("pending-screen")).toBeInTheDocument();
    await userEvent.click(within(tabBar()).getByRole("button", { name: "Diag" }));
    expect(screen.getByTestId("doctor-screen")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Ajustes" }));
    expect(screen.getByTestId("settings-screen")).toBeInTheDocument();
  });

  it("Resolver on Hoy goes to Pendientes", async () => {
    backend = createBackend({
      status_snapshot: () =>
        snapshot({ pending: [pendingDecision()], pendingCount: 1, plan: [planEntry()] }),
    });
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Resolver" }));
    expect(screen.getByTestId("pending-screen")).toBeInTheDocument();
  });

  it("refreshes on status-changed with the event snapshot", async () => {
    backend = createBackend();
    render(<App />);
    await screen.findByRole("navigation", { name: "Secciones" });
    backend.emit("status-changed", snapshot({ pending: [pendingDecision()], pendingCount: 1 }));
    expect(
      await within(tabBar()).findByRole("button", { name: "Pendientes (1)" }),
    ).toBeInTheDocument();
  });

  it("reloads the session on session-changed", async () => {
    backend = createBackend();
    render(<App />);
    await screen.findByRole("navigation", { name: "Secciones" });
    const before = backend.calls().filter(([c]) => c === "session_status").length;
    backend.emit("session-changed");
    await waitFor(() =>
      expect(backend.calls().filter(([c]) => c === "session_status").length).toBe(before + 1),
    );
  });

  it("unsubscribes from events on unmount", async () => {
    backend = createBackend();
    const { unmount } = render(<App />);
    await screen.findByRole("navigation", { name: "Secciones" });
    expect(backend.listeners("status-changed")).toBe(1);
    unmount();
    await waitFor(() => expect(backend.listeners("status-changed")).toBe(0));
  });
});

describe("App onboarding", () => {
  it("shows the login screen without a session and hides the tab bar", async () => {
    backend = createBackend({ session_status: () => session({ loggedIn: false, host: null }) });
    render(<App />);
    expect(await screen.findByRole("button", { name: "Iniciar sesión en Woffu" })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "Secciones" })).not.toBeInTheDocument();
  });

  it("opens the Woffu login", async () => {
    backend = createBackend({ session_status: () => session({ loggedIn: false }) });
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Iniciar sesión en Woffu" }));
    expect(backend.calls().map(([c]) => c)).toContain("open_woffu_login");
  });

  it("shows the expired-session message", async () => {
    backend = createBackend({ session_status: () => session({ expired: true }) });
    render(<App />);
    expect(await screen.findByText(/ha caducado/)).toBeInTheDocument();
  });

  it("shows the keychain message instead of a login button", async () => {
    backend = createBackend({
      session_status: () => session({ loggedIn: false, error: "keychainUnavailable" }),
    });
    render(<App />);
    expect(await screen.findByText(/No se pudo acceder al llavero/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Iniciar sesión en Woffu" })).not.toBeInTheDocument();
  });

  it("shows login-failed reasons", async () => {
    backend = createBackend({ session_status: () => session({ loggedIn: false }) });
    render(<App />);
    await screen.findByRole("button", { name: "Iniciar sesión en Woffu" });
    backend.emit("login-failed", { reason: "timeout" });
    expect(await screen.findByRole("alert")).toHaveTextContent("No se completó el inicio de sesión");
  });

  it("goes to Hoy on session-changed once signed in", async () => {
    let signedIn = false;
    backend = createBackend({
      session_status: () => (signedIn ? session() : session({ loggedIn: false })),
    });
    render(<App />);
    await screen.findByRole("button", { name: "Iniciar sesión en Woffu" });
    signedIn = true;
    backend.emit("session-changed");
    expect(await screen.findByRole("button", { name: "Fichar ahora" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "Secciones" })).toBeInTheDocument();
  });
});

describe("App Hoy actions", () => {
  it("signs now and shows the result", async () => {
    backend = createBackend();
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Fichar ahora" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Entrada registrada a las 08:03");
  });

  it("shows the CommandError as a Spanish message", async () => {
    backend = createBackend({
      sign_now: () => {
        throw { error: "noSession" };
      },
    });
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Fichar ahora" }));
    expect(await screen.findByRole("status")).toHaveTextContent("No hay sesión iniciada en Woffu");
  });

  it("pauses today", async () => {
    backend = createBackend();
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Pausar hoy" }));
    await waitFor(() =>
      expect(backend.calls()).toContainEqual(["set_paused_today", { paused: true }]),
    );
  });
});
