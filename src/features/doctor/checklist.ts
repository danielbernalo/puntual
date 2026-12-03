import { formatTime } from "@/app/format";
import type { PlanEntry, SessionStatus, StatusSnapshot } from "@/lib/ipc";

export type CheckStatus = "ok" | "warn" | "error" | "pending";
export type FixAction =
  | "login"
  | "refresh"
  | "openSettings"
  | "enableAutostart"
  | "requestNotifications";
export type ItemId =
  | "session"
  | "calendar"
  | "schedule"
  | "nextSign"
  | "dryRun"
  | "autostart"
  | "notifications";

/** State of a system capability queried through a plugin. */
export type Capability = "loading" | "on" | "off" | "unavailable";
export type NotificationState = "loading" | "granted" | "denied" | "unavailable";

export interface ChecklistInput {
  snapshot: StatusSnapshot;
  session: SessionStatus;
  /** Local date, YYYY-MM-DD. */
  today: string;
  autostart: Capability;
  notifications: NotificationState;
}

export interface ChecklistItem {
  id: ItemId;
  label: string;
  status: CheckStatus;
  message: string;
  fix?: { action: FixAction; label: string };
}

const NON_WORKING = new Set(["weekend", "holiday", "vacation", "absence", "companyEvent"]);

function sessionItem({ session, snapshot }: ChecklistInput): ChecklistItem {
  const label = "Sesión de Woffu";
  const login = { action: "login", label: "Iniciar sesión" } as const;
  if (session.error === "keychainUnavailable") {
    return { id: "session", label, status: "error", message: "No se pudo acceder al llavero del sistema.", fix: login };
  }
  if (session.error === "storedSessionInvalid") {
    return { id: "session", label, status: "error", message: "La sesión guardada no es válida.", fix: login };
  }
  if (!session.loggedIn) {
    return { id: "session", label, status: "error", message: "No hay sesión iniciada.", fix: login };
  }
  if (session.expired || snapshot.sessionExpired) {
    return { id: "session", label, status: "warn", message: "La sesión ha caducado.", fix: login };
  }
  return { id: "session", label, status: "ok", message: "Sesión activa." };
}

function calendarItem({ snapshot, today }: ChecklistInput): ChecklistItem {
  const label = "Calendario sincronizado";
  const retry = { action: "refresh", label: "Actualizar" } as const;
  if (snapshot.lastError === "network") {
    return { id: "calendar", label, status: "error", message: "Sin conexión con Woffu. Comprueba tu conexión; se reintentará automáticamente.", fix: retry };
  }
  if (snapshot.lastError === "unexpected") {
    return { id: "calendar", label, status: "error", message: "Woffu respondió de forma inesperada. Se reintentará automáticamente.", fix: retry };
  }
  if (snapshot.date === null) {
    return { id: "calendar", label, status: "error", message: "Todavía no se ha sincronizado el calendario.", fix: retry };
  }
  if (snapshot.date !== today) {
    return { id: "calendar", label, status: "warn", message: "El calendario no está al día. Espera a la próxima sincronización.", fix: retry };
  }
  return { id: "calendar", label, status: "ok", message: "Calendario al día." };
}

function scheduleItem({ snapshot }: ChecklistInput): ChecklistItem {
  const label = "Horario cargado";
  if (snapshot.day !== null && NON_WORKING.has(snapshot.day)) {
    return { id: "schedule", label, status: "ok", message: "Hoy es un día no laborable; no hay horario que cargar." };
  }
  if (snapshot.plan.length > 0) {
    return { id: "schedule", label, status: "ok", message: "Horario de hoy cargado." };
  }
  return { id: "schedule", label, status: "warn", message: "No hay horario cargado para hoy.", fix: { action: "refresh", label: "Actualizar" } };
}

const FINISHED = new Set<PlanEntry["status"]>(["done", "dryRun", "notNeeded"]);

function nextSignItem({ snapshot }: ChecklistInput): ChecklistItem {
  const label = "Próximo fichaje planificado";
  const { nextSign, plan, day, paused } = snapshot;
  if (paused) {
    return { id: "nextSign", label, status: "warn", message: "Hoy está pausado; no se fichará." };
  }
  if (nextSign) {
    return { id: "nextSign", label, status: "ok", message: `${nextSign.kind === "in" ? "Entrada" : "Salida"} a las ${formatTime(nextSign.planned)}` };
  }
  if (day !== null && NON_WORKING.has(day)) {
    return { id: "nextSign", label, status: "ok", message: "Sin fichajes hoy: día no laborable." };
  }
  if (plan.length > 0 && plan.every((e) => FINISHED.has(e.status))) {
    return { id: "nextSign", label, status: "ok", message: "Jornada completa" };
  }
  return { id: "nextSign", label, status: "warn", message: "No hay ningún fichaje planificado.", fix: { action: "refresh", label: "Actualizar" } };
}

function dryRunItem({ snapshot }: ChecklistInput): ChecklistItem {
  const label = "Modo prueba";
  if (snapshot.dryRun) {
    return { id: "dryRun", label, status: "warn", message: "Modo prueba activado: no se registran fichajes reales en Woffu.", fix: { action: "openSettings", label: "Abrir Ajustes" } };
  }
  return { id: "dryRun", label, status: "ok", message: "Desactivado: los fichajes son reales." };
}

function autostartItem({ autostart }: ChecklistInput): ChecklistItem {
  const label = "Inicio con el sistema";
  switch (autostart) {
    case "loading":
      return { id: "autostart", label, status: "pending", message: "Comprobando…" };
    case "on":
      return { id: "autostart", label, status: "ok", message: "Puntual se inicia con el sistema." };
    case "off":
      return { id: "autostart", label, status: "warn", message: "Puntual no se inicia con el sistema.", fix: { action: "enableAutostart", label: "Activar" } };
    case "unavailable":
      return { id: "autostart", label, status: "warn", message: "Solo disponible en la versión instalada" };
  }
}

function notificationsItem({ notifications }: ChecklistInput): ChecklistItem {
  const label = "Notificaciones permitidas";
  switch (notifications) {
    case "loading":
      return { id: "notifications", label, status: "pending", message: "Comprobando…" };
    case "granted":
      return { id: "notifications", label, status: "ok", message: "Las notificaciones están permitidas." };
    case "denied":
      return { id: "notifications", label, status: "warn", message: "Las notificaciones no están permitidas.", fix: { action: "requestNotifications", label: "Permitir" } };
    case "unavailable":
      return { id: "notifications", label, status: "warn", message: "No se pudo comprobar el permiso de notificaciones." };
  }
}

/** Derives the diagnostic checklist from its inputs. Pure. */
export function deriveChecklist(input: ChecklistInput): ChecklistItem[] {
  return [
    sessionItem(input),
    calendarItem(input),
    scheduleItem(input),
    nextSignItem(input),
    dryRunItem(input),
    autostartItem(input),
    notificationsItem(input),
  ];
}
