import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { OnboardingScreen, type OnboardingScreenProps } from "./OnboardingScreen";

function setup(overrides: Partial<OnboardingScreenProps> = {}) {
  const props: OnboardingScreenProps = {
    reason: "noSession",
    failure: null,
    busy: false,
    onLogin: vi.fn(),
    onRetry: vi.fn(),
    ...overrides,
  };
  render(<OnboardingScreen {...props} />);
  return props;
}

describe("OnboardingScreen", () => {
  it("explains Puntual and the login, and starts it", async () => {
    const props = setup();
    expect(screen.getByText(/página de Woffu/)).toBeInTheDocument();
    expect(screen.getByText(/llavero del sistema/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Iniciar sesión en Woffu" }));
    expect(props.onLogin).toHaveBeenCalled();
  });

  it("says the session expired", () => {
    setup({ reason: "expired" });
    expect(screen.getByText(/ha caducado/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Iniciar sesión en Woffu" })).toBeInTheDocument();
  });

  it("does not offer a fresh login when the keychain is unavailable", async () => {
    const props = setup({ reason: "keychainUnavailable" });
    expect(screen.getByText(/No se pudo acceder al llavero/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Iniciar sesión en Woffu" })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Reintentar" }));
    expect(props.onRetry).toHaveBeenCalled();
  });

  it("says the stored session is not valid", () => {
    setup({ reason: "storedSessionInvalid" });
    expect(screen.getByText(/no es válida/)).toBeInTheDocument();
  });

  it.each([
    ["timeout", /No se completó el inicio de sesión a tiempo/],
    ["keychainUnavailable", /No se pudo guardar la sesión/],
  ] as const)("shows the %s login failure", (failure, message) => {
    setup({ failure });
    expect(screen.getByRole("alert")).toHaveTextContent(message);
  });

  it("disables the button while the login window is opening", () => {
    setup({ busy: true });
    expect(screen.getByRole("button", { name: "Iniciar sesión en Woffu" })).toBeDisabled();
  });
});
