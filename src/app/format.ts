const WEEKDAYS = ["Dom", "Lun", "Mar", "Mié", "Jue", "Vie", "Sáb"];
const MONTHS = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];

const pad = (n: number) => String(n).padStart(2, "0");

/** "Jue 03 dic 2026" */
export function formatHeaderDate(date: Date): string {
  return `${WEEKDAYS[date.getDay()]} ${pad(date.getDate())} ${MONTHS[date.getMonth()]} ${date.getFullYear()}`;
}

/** "HH:MM" of a backend "YYYY-MM-DDTHH:MM:SS" value. */
export function formatTime(dateTime: string): string {
  return dateTime.slice(11, 16);
}

/** Backend local date-time (no offset) as a Date in the local zone. */
export function parseLocal(dateTime: string): Date {
  return new Date(dateTime);
}

/** Minutes between two backend date-times (b - a). */
export function minutesBetween(a: string, b: string): number {
  return Math.round((parseLocal(b).getTime() - parseLocal(a).getTime()) / 60000);
}

/** 480 -> "8h", 450 -> "7h 30min", 45 -> "45min" */
export function formatDuration(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  if (h === 0) return `${m}min`;
  return m === 0 ? `${h}h` : `${h}h ${pad(m)}min`;
}

/** Previous calendar day of an ISO date ("YYYY-MM-DD"). */
export function previousDay(isoDate: string): string {
  const d = new Date(`${isoDate}T00:00:00`);
  d.setDate(d.getDate() - 1);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** "03/12" of an ISO date. */
export function formatShortDate(isoDate: string): string {
  return `${isoDate.slice(8, 10)}/${isoDate.slice(5, 7)}`;
}
