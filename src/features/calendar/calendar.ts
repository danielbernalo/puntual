import type { DayKind } from "@/lib/ipc";

export const MONTH_NAMES = [
  "enero",
  "febrero",
  "marzo",
  "abril",
  "mayo",
  "junio",
  "julio",
  "agosto",
  "septiembre",
  "octubre",
  "noviembre",
  "diciembre",
];

/** Monday first. */
export const WEEKDAY_LABELS = ["L", "M", "X", "J", "V", "S", "D"];

export const KIND_LABEL: Record<DayKind, string> = {
  working: "laborable",
  weekend: "fin de semana",
  holiday: "festivo",
  vacation: "vacaciones",
  absence: "ausencia",
  companyEvent: "evento de empresa",
  unknown: "sin datos",
};

/** Dot classes per kind (brand tokens: primary, destructive, ok, warn). */
export const KIND_DOT: Record<DayKind, string> = {
  working: "bg-primary",
  holiday: "bg-destructive",
  vacation: "bg-ok",
  absence: "bg-warn",
  weekend: "bg-muted-foreground/40",
  companyEvent: "bg-primary/40",
  unknown: "border border-muted-foreground/50 bg-transparent",
};

export const LEGEND: { kind: DayKind; label: string }[] = [
  { kind: "working", label: "Laborable" },
  { kind: "holiday", label: "Festivo" },
  { kind: "vacation", label: "Vacaciones" },
  { kind: "absence", label: "Ausencia" },
  { kind: "weekend", label: "Fin de semana" },
  { kind: "unknown", label: "Sin datos" },
];

export function monthTitle(year: number, month: number): string {
  return `${MONTH_NAMES[month - 1]} ${year}`;
}

/** Number of empty cells before the 1st when weeks start on Monday. */
export function leadingBlanks(year: number, month: number): number {
  return (new Date(year, month - 1, 1).getDay() + 6) % 7;
}

export function shiftMonth(year: number, month: number, delta: number) {
  const index = year * 12 + (month - 1) + delta;
  return { year: Math.floor(index / 12), month: (index % 12) + 1 };
}

/** "2 de diciembre" from "2026-12-02". */
export function longDate(iso: string): string {
  const [, month, day] = iso.split("-").map(Number);
  return `${day} de ${MONTH_NAMES[month - 1]}`;
}

export function capitalize(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** "festivo: Inmaculada Concepción" / "laborable". */
export function kindDescription(kind: DayKind, names: string[]): string {
  return names.length > 0 ? `${KIND_LABEL[kind]}: ${names.join(", ")}` : KIND_LABEL[kind];
}
