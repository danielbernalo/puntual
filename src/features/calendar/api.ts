// Read-only calendar commands (src-tauri/src/desktop/calendar.rs). They never
// sign; the Woffu token and user id never cross this boundary.
import { invoke } from "@tauri-apps/api/core";
import { toCommandError, type DayKind, type IsoDate, type SignKind } from "@/lib/ipc";

export interface CalendarDayView {
  date: IsoDate;
  kind: DayKind;
  /** Holiday, absence or event names. */
  names: string[];
}

export interface SlotView {
  /** "HH:MM" */
  start: string;
  end: string;
}

export interface SignView {
  /** "HH:MM" */
  time: string;
  kind: SignKind;
}

export interface DayDetailView {
  date: IsoDate;
  kind: DayKind;
  names: string[];
  slots: SlotView[];
  signs: SignView[];
}

async function call<T>(command: string, args: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (rejection) {
    throw toCommandError(rejection);
  }
}

/** `month` is 1-12. */
export function calendarMonth(year: number, month: number): Promise<CalendarDayView[]> {
  return call("calendar_month", { year, month });
}

export function dayDetail(date: IsoDate): Promise<DayDetailView> {
  return call("day_detail", { date });
}
