import type { InvalidSettings, JitterWindow, SettingsView } from "@/lib/ipc";

/** Slider ranges requested for the jitter windows (the backend allows up to 30). */
export const WINDOW_SLIDER_MAX = 15;
/** Backend limit for the catch-up margin (MAX_CATCH_UP_MINUTES). */
export const CATCH_UP_MAX = 60;

/** Values edited with sliders and saved together with "Guardar cambios". */
export interface Draft {
  window: JitterWindow;
  catchUpMinutes: number;
}

export const draftFrom = (settings: SettingsView): Draft => ({
  window: { ...settings.window },
  catchUpMinutes: settings.catchUpMinutes,
});

export function isDirty(draft: Draft, settings: SettingsView): boolean {
  const w = draft.window;
  const s = settings.window;
  return (
    w.in_early !== s.in_early ||
    w.in_late !== s.in_late ||
    w.out_early !== s.out_early ||
    w.out_late !== s.out_late ||
    draft.catchUpMinutes !== settings.catchUpMinutes
  );
}

/** Spanish text for the reason a settings change was refused. */
export function invalidSettingsMessage(detail: InvalidSettings): string {
  switch (detail.reason) {
    case "windowTooWide":
      return `Cada ventana puede durar como máximo ${detail.limit} minutos.`;
    case "outLateBelowInLate":
      return "La salida debe poder retrasarse al menos tanto como la entrada.";
    case "catchUpTooLong":
      return `El margen para fichar con retraso puede ser como máximo de ${detail.limit} minutos.`;
  }
}
