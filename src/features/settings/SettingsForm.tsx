import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Switch } from "@/components/ui/switch";
import type { JitterWindow, SessionStatus, SettingsView } from "@/lib/ipc";
import { CATCH_UP_MAX, WINDOW_SLIDER_MAX, type Draft } from "./settings";

export type Confirmation = "logout" | "dryRunOff";

export interface SettingsFormProps {
  settings: SettingsView;
  session: SessionStatus;
  draft: Draft;
  dirty: boolean;
  busy: boolean;
  /** Error text of the last action. */
  error: string | null;
  confirmation: Confirmation | null;
  onDraftChange: (draft: Draft) => void;
  onSave: () => void;
  onToggleDryRun: (on: boolean) => void;
  onToggleAutostart: (on: boolean) => void;
  onToggleSignBreaks: (on: boolean) => void;
  onRequestLogout: () => void;
  onConfirm: () => void;
  onCancel: () => void;
}

function Range({
  label,
  value,
  max,
  disabled,
  onChange,
}: {
  label: string;
  value: number;
  max: number;
  disabled: boolean;
  onChange: (value: number) => void;
}) {
  return (
    <label className="flex items-center gap-3 text-sm">
      <span className="w-24 shrink-0 text-muted-foreground">{label.split(": ")[1] ?? label}</span>
      <input
        type="range"
        aria-label={label}
        min={0}
        max={max}
        step={1}
        value={value}
        disabled={disabled}
        onChange={(event) => onChange(Number(event.target.value))}
        className="h-1 flex-1 accent-primary"
      />
      <span className="w-12 text-right tabular-nums">{value} min</span>
    </label>
  );
}

function ToggleRow({
  label,
  description,
  checked,
  disabled,
  onChange,
}: {
  label: string;
  description?: string;
  checked: boolean;
  disabled: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <div className="flex items-start justify-between gap-3">
      <div>
        <p className="text-sm font-medium" aria-hidden="true">
          {label}
        </p>
        {description && <p className="text-xs text-muted-foreground">{description}</p>}
      </div>
      <Switch aria-label={label} checked={checked} disabled={disabled} onCheckedChange={onChange} />
    </div>
  );
}

export function SettingsForm(props: SettingsFormProps) {
  const { settings, session, draft, busy, confirmation } = props;
  const setWindow = (key: keyof JitterWindow, value: number) =>
    props.onDraftChange({ ...draft, window: { ...draft.window, [key]: value } });
  const max = (saved: number) => Math.max(WINDOW_SLIDER_MAX, saved);

  return (
    <section data-testid="settings-screen" aria-label="Ajustes" className="flex flex-col gap-4 p-4">
      <h2 className="text-base font-semibold">Ajustes</h2>

      <Card size="sm" className="gap-2 px-3">
        <h3 className="text-sm font-semibold">Cuenta</h3>
        {session.loggedIn && session.host ? (
          <p className="text-sm">
            Empresa: <span className="font-medium">{session.host}</span>
          </p>
        ) : (
          <p className="text-sm text-muted-foreground">Sin sesión iniciada.</p>
        )}
        {session.loggedIn && (
          <div>
            <Button size="sm" variant="outline" disabled={busy} onClick={props.onRequestLogout}>
              Cerrar sesión
            </Button>
          </div>
        )}
      </Card>

      <Card size="sm" className="gap-3 px-3">
        <h3 className="text-sm font-semibold">General</h3>
        <ToggleRow
          label="Modo prueba"
          description="Con el modo prueba activado, Puntual solo avisa y nunca ficha en Woffu."
          checked={settings.dryRun}
          disabled={busy}
          onChange={props.onToggleDryRun}
        />
        <ToggleRow
          label="Iniciar con el sistema"
          checked={settings.autostart}
          disabled={busy}
          onChange={props.onToggleAutostart}
        />
        <ToggleRow
          label="Fichar pausas"
          description="Ficha también la salida y la entrada de la pausa."
          checked={settings.signBreaks}
          disabled={busy}
          onChange={props.onToggleSignBreaks}
        />
      </Card>

      <Card size="sm" className="gap-3 px-3">
        <h3 className="text-sm font-semibold">Ventana de variación</h3>
        <p className="text-xs text-muted-foreground">
          Puntual ficha unos minutos antes o después de la hora teórica para parecer natural.
        </p>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-xs font-medium">Entrada</legend>
          <Range label="Entrada: minutos antes" value={draft.window.in_early} max={max(settings.window.in_early)} disabled={busy} onChange={(v) => setWindow("in_early", v)} />
          <Range label="Entrada: minutos después" value={draft.window.in_late} max={max(settings.window.in_late)} disabled={busy} onChange={(v) => setWindow("in_late", v)} />
        </fieldset>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-xs font-medium">Salida</legend>
          <Range label="Salida: minutos antes" value={draft.window.out_early} max={max(settings.window.out_early)} disabled={busy} onChange={(v) => setWindow("out_early", v)} />
          <Range label="Salida: minutos después" value={draft.window.out_late} max={max(settings.window.out_late)} disabled={busy} onChange={(v) => setWindow("out_late", v)} />
        </fieldset>
        <div className="flex flex-col gap-1">
          <Range
            label="Margen para fichar con retraso"
            value={draft.catchUpMinutes}
            max={Math.max(CATCH_UP_MAX, settings.catchUpMinutes)}
            disabled={busy}
            onChange={(v) => props.onDraftChange({ ...draft, catchUpMinutes: v })}
          />
          <p className="text-xs text-muted-foreground">
            Si el equipo estaba apagado, Puntual ficha solo si no han pasado más de estos minutos.
          </p>
        </div>
        <div>
          <Button size="sm" disabled={!props.dirty || busy} onClick={props.onSave}>
            Guardar cambios
          </Button>
        </div>
      </Card>

      {props.error && (
        <p role="alert" className="text-sm text-destructive">
          {props.error}
        </p>
      )}

      <AlertDialog open={confirmation !== null} onOpenChange={(open) => !open && !busy && props.onCancel()}>
        <AlertDialogContent>
          <AlertDialogTitle>
            {confirmation === "logout" ? "¿Cerrar sesión?" : "¿Desactivar el modo prueba?"}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {confirmation === "logout"
              ? "Puntual dejará de fichar hasta que vuelvas a iniciar sesión en Woffu."
              : "A partir de ahora Puntual enviará fichajes reales a Woffu."}
          </AlertDialogDescription>
          <div className="flex justify-end gap-2">
            <AlertDialogCancel asChild>
              <Button size="sm" variant="outline" disabled={busy}>
                Cancelar
              </Button>
            </AlertDialogCancel>
            <AlertDialogAction asChild>
              <Button size="sm" variant="destructive" disabled={busy} onClick={props.onConfirm}>
                {confirmation === "logout" ? "Cerrar sesión" : "Desactivar modo prueba"}
              </Button>
            </AlertDialogAction>
          </div>
        </AlertDialogContent>
      </AlertDialog>
    </section>
  );
}
