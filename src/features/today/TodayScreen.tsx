import { Alert, AlertDescription } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { formatDuration, formatTime } from "@/app/format";
import { SIGN_KIND_LABEL, errorKindMessage } from "@/app/messages";
import type { SessionStatus, StatusSnapshot } from "@/lib/ipc";
import { cn } from "@/lib/utils";
import { REAL_LABEL, isNonWorking, stateLabel, warningText, workdayProgress } from "./today";

export interface Notice {
  tone: "info" | "error";
  text: string;
}

export interface TodayScreenProps {
  snapshot: StatusSnapshot;
  session: SessionStatus;
  now: Date;
  /** A sign or pause request is in flight. */
  busy: boolean;
  notice: Notice | null;
  onSignNow: () => void;
  /** `true` pauses today, `false` resumes. */
  onTogglePause: (paused: boolean) => void;
  /** "Resolver": go to Pendientes. */
  onResolve: () => void;
}

/** The Hoy screen. Pure props to JSX. */
export function TodayScreen({
  snapshot,
  session,
  now,
  busy,
  notice,
  onSignNow,
  onTogglePause,
  onResolve,
}: TodayScreenProps) {
  const nonWorking = isNonWorking(snapshot);
  const label = stateLabel(snapshot);
  const { workedMinutes, totalMinutes } = workdayProgress(snapshot.woffuSigns, snapshot.theoreticalMinutes, now);
  const today = snapshot.date ?? "";
  const canSign = session.loggedIn && !session.expired;
  const extra = snapshot.pending.length - 1;

  return (
    <section aria-label="Hoy" className="flex flex-col gap-3 p-4">
      <div className="flex items-center gap-2">
        <Badge
          className={cn(
            "px-3 py-1 text-sm",
            nonWorking && "px-4 py-2 text-base",
            label === "Trabajando" && "bg-progress text-white",
          )}
          variant={label === "Trabajando" ? "default" : "secondary"}
        >
          {label}
        </Badge>
        {snapshot.dryRun && <Badge variant="outline">Modo prueba</Badge>}
      </div>

      {snapshot.lastError && (
        <Alert variant="destructive" role="alert">
          <AlertDescription>{errorKindMessage(snapshot.lastError)}</AlertDescription>
        </Alert>
      )}

      {!nonWorking && totalMinutes > 0 && (
        <div className="flex flex-col gap-1">
          <div
            role="progressbar"
            aria-label="Progreso de la jornada"
            aria-valuemin={0}
            aria-valuemax={totalMinutes}
            aria-valuenow={Math.min(workedMinutes, totalMinutes)}
            className="h-2 overflow-hidden rounded-full bg-muted"
          >
            <div
              className="h-full bg-progress"
              style={{ width: `${Math.min(100, Math.round((workedMinutes / totalMinutes) * 100))}%` }}
            />
          </div>
          <p className="text-xs text-muted-foreground tabular-nums">
            {formatDuration(workedMinutes)} de {formatDuration(totalMinutes)}
          </p>
        </div>
      )}

      {!nonWorking && snapshot.plan.length > 0 && (
        <Card className="p-0">
          <table aria-label="Plan de fichajes" className="w-full text-sm">
            <thead>
              <tr className="text-left text-[11px] uppercase text-muted-foreground">
                <th scope="col" className="px-3 py-2 font-medium">
                  <span className="sr-only">Fichaje</span>
                </th>
                <th scope="col" className="px-2 py-2 font-medium">TEÓRICO</th>
                <th scope="col" className="px-2 py-2 font-medium">PLANIFICADO</th>
                <th scope="col" className="px-2 py-2 font-medium">REAL</th>
              </tr>
            </thead>
            <tbody>
              {snapshot.plan.map((entry, index) => (
                <tr key={`${entry.kind}-${index}`} className="border-t border-border">
                  <th scope="row" className="px-3 py-2 text-left font-medium">
                    {SIGN_KIND_LABEL[entry.kind]}
                  </th>
                  <td className="px-2 py-2 tabular-nums">{formatTime(entry.theoretical)}</td>
                  <td className="px-2 py-2 tabular-nums">{formatTime(entry.planned)}</td>
                  <td
                    className={cn(
                      "px-2 py-2",
                      entry.status === "done" && "text-ok",
                      (entry.status === "rejected" || entry.status === "unconfirmed") && "text-warn",
                    )}
                  >
                    {REAL_LABEL[entry.status]}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Card>
      )}

      {!nonWorking && snapshot.woffuSigns.length > 0 && (
        <div className="flex flex-col gap-1">
          <h2 id="woffu-signs" className="text-[11px] font-medium uppercase text-muted-foreground">
            Fichajes en Woffu
          </h2>
          <ul aria-labelledby="woffu-signs" className="flex flex-wrap gap-x-3 gap-y-1 text-sm tabular-nums">
            {snapshot.woffuSigns.map((sign) => (
              <li key={`${sign.at}-${sign.kind}`}>
                {SIGN_KIND_LABEL[sign.kind]} {formatTime(sign.at)}
              </li>
            ))}
          </ul>
        </div>
      )}

      {snapshot.pending.length > 0 && (
        <div className="flex items-center justify-between gap-2 rounded-lg border border-warn/40 bg-warn/10 px-3 py-2">
          <p className="text-sm">
            {warningText(snapshot.pending[0], today)}
            {extra > 0 && <span className="text-muted-foreground"> (+{extra} más)</span>}
          </p>
          <Button size="sm" variant="outline" onClick={onResolve}>
            Resolver
          </Button>
        </div>
      )}

      {notice && (
        <p
          role="status"
          className={cn("text-sm", notice.tone === "error" ? "text-destructive" : "text-muted-foreground")}
        >
          {notice.text}
        </p>
      )}

      <div className="flex gap-2">
        <Button className="flex-1" disabled={!canSign || busy} onClick={onSignNow}>
          Fichar ahora
        </Button>
        <Button
          className="flex-1"
          variant="outline"
          disabled={busy}
          onClick={() => onTogglePause(!snapshot.paused)}
        >
          {snapshot.paused ? "Reanudar" : "Pausar hoy"}
        </Button>
      </div>
    </section>
  );
}
