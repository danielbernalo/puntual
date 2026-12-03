import { CommandError, type ErrorKind, type SignKind, type SignNowOutcome } from "@/lib/ipc";
import { formatTime } from "./format";

export const SIGN_KIND_LABEL: Record<SignKind, string> = { in: "Entrada", out: "Salida" };

/** Short Spanish text for the last scheduler/sign failure. */
export function errorKindMessage(kind: ErrorKind): string {
  switch (kind) {
    case "sessionExpired":
      return "La sesión de Woffu ha caducado. Inicia sesión de nuevo.";
    case "network":
      return "No se pudo conectar con Woffu. Se reintentará automáticamente.";
    case "unexpected":
      return "Woffu respondió de forma inesperada. Se reintentará automáticamente.";
    case "storage":
      return "No se pudo guardar el estado de Puntual en el disco.";
    case "signRejected":
      return "Woffu rechazó el fichaje. Puede estar restringido por red o dispositivo.";
  }
}

/** Spanish text for a rejected command. */
export function commandErrorMessage(error: CommandError): string {
  switch (error.code) {
    case "noSession":
      return "No hay sesión iniciada en Woffu.";
    case "keychainUnavailable":
      return "No se pudo acceder al llavero del sistema.";
    case "unavailable":
      return "No se pudo conectar con Woffu. Comprueba tu conexión e inténtalo de nuevo.";
    case "invalidSettings":
      return "Los ajustes no son válidos.";
    case "unknown":
      return "Ocurrió un error inesperado.";
  }
}

/** Spanish text for the result of "Fichar ahora". */
export function signNowMessage(outcome: SignNowOutcome): string {
  switch (outcome.outcome) {
    case "busy":
      return "Puntual está comprobando tus fichajes, inténtalo en unos segundos";
    case "signed":
      return `${SIGN_KIND_LABEL[outcome.kind]} registrada a las ${formatTime(outcome.at)}.`;
    case "wouldSign":
      return `Modo prueba: se habría fichado la ${SIGN_KIND_LABEL[outcome.kind].toLowerCase()}. No se envió nada a Woffu.`;
    case "unconfirmed":
      return `La ${SIGN_KIND_LABEL[outcome.kind].toLowerCase()} se envió pero Woffu no la confirmó. Revisa Pendientes.`;
    case "failed":
      return errorKindMessage(outcome.error);
  }
}
