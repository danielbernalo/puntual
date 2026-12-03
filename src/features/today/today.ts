import type { PendingDecision, PlanEntry, StatusSnapshot, WoffuSign } from "@/lib/ipc";
import { SIGN_KIND_LABEL } from "@/app/messages";
import { formatShortDate, formatTime, parseLocal, previousDay } from "@/app/format";

const NON_WORKING_LABEL = {
  weekend: "Fin de semana",
  holiday: "Festivo",
  vacation: "Vacaciones",
  absence: "Ausencia",
  companyEvent: "Evento de empresa",
} as const;

export function isNonWorking(snapshot: StatusSnapshot): boolean {
  return snapshot.day !== null && snapshot.day !== "working";
}

/** State chip text: Trabajando / Fuera / Pausado hoy / non-working names. */
export function stateLabel(snapshot: StatusSnapshot): string {
  if (snapshot.day === null) return "Sin comprobar";
  if (snapshot.day === "unknown") return "Sin datos del calendario";
  if (snapshot.day !== "working") {
    const base = NON_WORKING_LABEL[snapshot.day];
    const names = snapshot.dayNames.join(", ");
    return names && snapshot.day !== "vacation" ? `${base} · ${names}` : base;
  }
  if (snapshot.paused) return "Pausado hoy";
  const last = snapshot.woffuSigns[snapshot.woffuSigns.length - 1];
  return last?.kind === "in" ? "Trabajando" : "Fuera";
}

export interface Progress {
  workedMinutes: number;
  totalMinutes: number;
}

export function workdayProgress(signs: WoffuSign[], theoreticalMinutes: number | null, now: Date): Progress {
  let workedMs = 0;
  let since: number | null = null;
  for (const sign of signs) {
    const at = parseLocal(sign.at).getTime();
    if (sign.kind === "in") {
      since ??= at;
    } else if (since !== null) {
      workedMs += Math.max(0, at - since);
      since = null;
    }
  }
  if (since !== null) workedMs += Math.max(0, now.getTime() - since);
  return { workedMinutes: Math.round(workedMs / 60000), totalMinutes: theoreticalMinutes ?? 0 };
}

export const REAL_LABEL: Record<PlanEntry["status"], string> = {
  done: "Hecho",
  dryRun: "Modo prueba",
  unconfirmed: "Sin confirmar",
  rejected: "Rechazado",
  planned: "Pendiente",
  notNeeded: "No hizo falta",
};

/** "⚠ Ayer: falta salida 17:00" for the first pending decision. */
export function warningText(decision: PendingDecision, today: string): string {
  const date = decision.sign.date;
  const when = date === today ? "Hoy" : date === previousDay(today) ? "Ayer" : formatShortDate(date);
  const kind = SIGN_KIND_LABEL[decision.sign.kind].toLowerCase();
  const time = formatTime(decision.sign.theoretical);
  switch (decision.reason) {
    case "unconfirmed":
      return `⚠ ${when}: ${kind} ${time} sin confirmar`;
    case "rejected":
      return `⚠ ${when}: ${kind} ${time} rechazada por Woffu`;
    default:
      return `⚠ ${when}: falta ${kind} ${time}`;
  }
}
