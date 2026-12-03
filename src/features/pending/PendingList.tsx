import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { formatShortDate } from "@/app/format";
import type { IsoDate, PendingDecision } from "@/lib/ipc";
import { decisionHint, decisionTitle } from "./pending";

export interface PendingListProps {
  decisions: PendingDecision[];
  /** Today's date; the date badge is hidden for decisions of today. */
  today: IsoDate | null;
  /** Id of the decision being resolved right now. */
  busyId: string | null;
  /** Per-decision message (outcome or error) by id. */
  messages: Record<string, string>;
  onSignNow: (id: string) => void;
  onIgnore: (id: string) => void;
}

export function PendingList({ decisions, today, busyId, messages, onSignNow, onIgnore }: PendingListProps) {
  return (
    <section data-testid="pending-screen" aria-label="Pendientes" className="flex flex-col gap-3 p-4">
      <h2 className="text-base font-semibold">Pendientes</h2>
      {decisions.length === 0 ? (
        <p className="py-8 text-center text-sm text-muted-foreground">No hay nada pendiente</p>
      ) : (
        decisions.map((decision) => {
          const busy = busyId === decision.id;
          const hint = decisionHint(decision);
          const message = messages[decision.id];
          const showDate = today !== null && decision.sign.date !== today;
          return (
            <Card key={decision.id} size="sm" role="article" aria-label={decisionTitle(decision)} className="px-3">
              <div className="flex items-start justify-between gap-2">
                <p className="text-sm font-medium">{decisionTitle(decision)}</p>
                {showDate && (
                  <Badge variant="outline" className="tabular-nums">
                    {formatShortDate(decision.sign.date)}
                  </Badge>
                )}
              </div>
              {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
              {message && (
                <p role="alert" className="text-xs text-destructive">
                  {message}
                </p>
              )}
              <div className="flex gap-2">
                <Button size="sm" disabled={busy} onClick={() => onSignNow(decision.id)}>
                  Fichar ahora
                </Button>
                <Button size="sm" variant="outline" disabled={busy} onClick={() => onIgnore(decision.id)}>
                  Ignorar
                </Button>
              </div>
            </Card>
          );
        })
      )}
    </section>
  );
}
