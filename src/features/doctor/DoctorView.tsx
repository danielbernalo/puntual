import { AlertTriangle, CheckCircle2, Loader2, XCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";
import type { CheckStatus, ChecklistItem, FixAction } from "./checklist";

export interface DoctorViewProps {
  items: ChecklistItem[];
  /** Action currently running, if any. */
  busy: FixAction | null;
  onFix: (action: FixAction) => void;
}

const STATUS: Record<CheckStatus, { label: string; icon: typeof CheckCircle2; className: string }> = {
  ok: { label: "Correcto", icon: CheckCircle2, className: "text-green-600 dark:text-green-400" },
  warn: { label: "Advertencia", icon: AlertTriangle, className: "text-amber-600 dark:text-amber-400" },
  error: { label: "Error", icon: XCircle, className: "text-destructive" },
  pending: { label: "Comprobando", icon: Loader2, className: "text-muted-foreground animate-spin" },
};

/** Presentational diagnostic checklist. Pure props to JSX. */
export function DoctorView({ items, busy, onFix }: DoctorViewProps) {
  return (
    <section data-testid="doctor-screen" aria-label="Diagnóstico" className="flex flex-col gap-3 p-4">
      <h2 className="text-base font-semibold">Diagnóstico</h2>
      <ul className="flex flex-col gap-2">
        {items.map((item) => {
          const { icon: Icon, label, className } = STATUS[item.status];
          return (
            <li key={item.id} data-testid={`check-${item.id}`} data-status={item.status}>
              <Card className="flex flex-row items-start gap-3 p-3">
                <Icon aria-label={label} role="img" className={cn("mt-0.5 size-5 shrink-0", className)} />
                <div className="flex min-w-0 flex-1 flex-col gap-1">
                  <span className="text-sm font-medium">{item.label}</span>
                  <span className="text-xs text-muted-foreground">{item.message}</span>
                </div>
                {item.fix && (
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busy !== null}
                    aria-label={`${item.fix.label}: ${item.label}`}
                    onClick={() => onFix(item.fix!.action)}
                  >
                    {item.fix.label}
                  </Button>
                )}
              </Card>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
