import type { PendingDecision, PlanEntry, StatusSnapshot } from "@/lib/ipc";
import { SIGN_KIND_LABEL } from "@/app/messages";
import { formatShortDate, formatTime, minutesBetween, previousDay } from "@/app/format";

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

/** The sign counts as made (a dry run simulates it). */
const isMade = (entry: PlanEntry) => entry.status === "done" || entry.status === "dryRun";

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
  const made = snapshot.plan.filter(isMade);
  return made.length > 0 && made[made.length - 1].kind === "in" ? "Trabajando" : "Fuera";
}

export interface Progress {
  workedMinutes: number;
  totalMinutes: number;
}

/**
 * Worked vs scheduled minutes. The backend sends no real sign times, so the
 * planned time of a made sign stands in for the real one.
 */
export function workdayProgress(plan: PlanEntry[], now: Date): Progress {
  let total = 0;
  let worked = 0;
  const nowMs = now.getTime();
  for (let i = 0; i + 1 < plan.length; i += 2) {
    const entry = plan[i];
    const exit = plan[i + 1];
    if (entry.kind !== "in" || exit.kind !== "out") continue;
    total += minutesBetween(entry.theoretical, exit.theoretical);
    if (!isMade(entry)) continue;
    const start = new Date(entry.planned).getTime();
    const end = isMade(exit) ? new Date(exit.planned).getTime() : Math.min(nowMs, new Date(exit.planned).getTime());
    worked += Math.max(0, Math.round((end - start) / 60000));
  }
  return { workedMinutes: Math.min(worked, total), totalMinutes: total };
}

export const REAL_LABEL: Record<PlanEntry["status"], string> = {
  done: "Hecho",
  dryRun: "Simulado",
  unconfirmed: "Sin confirmar",
  rejected: "Rechazado",
  planned: "Pendiente",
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
