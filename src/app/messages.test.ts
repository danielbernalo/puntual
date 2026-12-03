import { describe, expect, it } from "vitest";
import { commandErrorMessage, signNowMessage } from "./messages";
import { CommandError } from "@/lib/ipc";

describe("commandErrorMessage", () => {
  it("explains that the service is unavailable", () => {
    expect(commandErrorMessage(new CommandError("unavailable"))).toBe(
      "No se pudo conectar con Woffu. Comprueba tu conexión e inténtalo de nuevo.",
    );
  });
});

describe("signNowMessage", () => {
  it("says Puntual is checking the signs when a cycle holds the lock", () => {
    expect(signNowMessage({ outcome: "busy" })).toBe(
      "Puntual está comprobando tus fichajes, inténtalo en unos segundos",
    );
  });
});
