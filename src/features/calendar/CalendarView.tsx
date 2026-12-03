import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { SIGN_KIND_LABEL } from "@/app/messages";
import { cn } from "@/lib/utils";
import type { CalendarDayView, DayDetailView } from "./api";
import {
  KIND_DOT,
  LEGEND,
  WEEKDAY_LABELS,
  capitalize,
  kindDescription,
  leadingBlanks,
  longDate,
  monthTitle,
} from "./calendar";

export type DetailState =
  | { status: "idle" }
  | { status: "loading"; date: string }
  | { status: "ready"; detail: DayDetailView }
  | { status: "error"; date: string };

export type MonthState =
  | { status: "loading" }
  | { status: "ready"; days: CalendarDayView[] }
  | { status: "error"; reason: "noSession" | "failed" };

export interface CalendarViewProps {
  year: number;
  month: number;
  /** "YYYY-MM-DD" of today, to highlight it. */
  today: string;
  monthState: MonthState;
  selected: string | null;
  detail: DetailState;
  onPrevious: () => void;
  onNext: () => void;
  onSelect: (date: string) => void;
  onRetry: () => void;
  onSignIn: () => void;
}

function Dot({ kind, className }: { kind: CalendarDayView["kind"]; className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={cn("inline-block size-2 shrink-0 rounded-full", KIND_DOT[kind], className)}
    />
  );
}

function Grid({
  year,
  month,
  days,
  today,
  selected,
  onSelect,
}: Pick<CalendarViewProps, "year" | "month" | "today" | "selected" | "onSelect"> & {
  days: CalendarDayView[];
}) {
  const cells: (CalendarDayView | null)[] = [
    ...Array.from({ length: leadingBlanks(year, month) }, () => null),
    ...days,
  ];
  while (cells.length % 7 !== 0) cells.push(null);
  const weeks = Array.from({ length: cells.length / 7 }, (_, i) => cells.slice(i * 7, i * 7 + 7));

  return (
    <div role="grid" aria-label={monthTitle(year, month)} className="flex flex-col gap-1">
      <div role="row" className="grid grid-cols-7 text-center text-xs text-muted-foreground">
        {WEEKDAY_LABELS.map((label) => (
          <div key={label} role="columnheader">
            {label}
          </div>
        ))}
      </div>
      {weeks.map((week, w) => (
        <div key={w} role="row" className="grid grid-cols-7 gap-1">
          {week.map((day, i) => (
            <div key={i} role="gridcell" className="flex justify-center">
              {day && (
                <button
                  type="button"
                  data-kind={day.kind}
                  aria-label={`${longDate(day.date)}, ${kindDescription(day.kind, day.names)}`}
                  aria-pressed={selected === day.date}
                  aria-current={today === day.date ? "date" : undefined}
                  onClick={() => onSelect(day.date)}
                  className={cn(
                    "flex h-11 w-full flex-col items-center justify-center gap-0.5 rounded-md text-sm tabular-nums outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring",
                    today === day.date && "font-semibold ring-1 ring-primary",
                    selected === day.date && "bg-muted",
                  )}
                >
                  <span>{Number(day.date.slice(8))}</span>
                  <Dot kind={day.kind} />
                </button>
              )}
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}

function Legend() {
  return (
    <ul aria-label="Leyenda" className="flex flex-wrap gap-x-3 gap-y-1 text-xs text-muted-foreground">
      {LEGEND.map(({ kind, label }) => (
        <li key={kind} className="flex items-center gap-1">
          <Dot kind={kind} />
          {label}
        </li>
      ))}
    </ul>
  );
}

function Detail({ detail, selected }: { detail: DetailState; selected: string }) {
  return (
    <section
      aria-label={`Detalle del ${longDate(selected)}`}
      className="flex flex-col gap-2 rounded-lg border bg-card p-3 text-sm"
    >
      {detail.status === "loading" && <Skeleton className="h-16 w-full" />}
      {detail.status === "error" && (
        <p role="alert" className="text-destructive">
          No se pudo cargar el detalle del día.
        </p>
      )}
      {detail.status === "ready" && (
        <>
          <h3 className="flex items-center gap-2 font-medium">
            <Dot kind={detail.detail.kind} />
            {[capitalize(kindDescription(detail.detail.kind, []))]
              .concat(detail.detail.names)
              .join(" · ")}
          </h3>
          <div>
            <h4 className="text-xs font-medium text-muted-foreground">Horario</h4>
            {detail.detail.slots.length === 0 ? (
              <p>Sin horario</p>
            ) : (
              <ul className="tabular-nums">
                {detail.detail.slots.map((slot) => (
                  <li key={slot.start}>{`${slot.start}–${slot.end}`}</li>
                ))}
              </ul>
            )}
          </div>
          <div>
            <h4 className="text-xs font-medium text-muted-foreground">Fichajes</h4>
            {detail.detail.signs.length === 0 ? (
              <p>Sin fichajes</p>
            ) : (
              <ul>
                {detail.detail.signs.map((sign, i) => (
                  <li key={i} className="flex gap-2">
                    <span>{SIGN_KIND_LABEL[sign.kind]}</span>
                    <span className="tabular-nums">{sign.time}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </>
      )}
    </section>
  );
}

export function CalendarView(props: CalendarViewProps) {
  const { year, month, monthState, selected, detail } = props;
  return (
    <section aria-label="Calendario" data-testid="calendar-screen" className="flex flex-col gap-3 p-4">
      <header className="flex items-center justify-between">
        <Button variant="ghost" size="icon" aria-label="Mes anterior" onClick={props.onPrevious}>
          <ChevronLeft aria-hidden="true" />
        </Button>
        <h2 className="text-base font-semibold">{monthTitle(year, month)}</h2>
        <Button variant="ghost" size="icon" aria-label="Mes siguiente" onClick={props.onNext}>
          <ChevronRight aria-hidden="true" />
        </Button>
      </header>

      {monthState.status === "loading" && (
        <div role="status" aria-label="Cargando calendario" className="flex flex-col gap-2">
          <Skeleton className="h-5 w-full" />
          {Array.from({ length: 5 }, (_, i) => (
            <Skeleton key={i} className="h-11 w-full" />
          ))}
        </div>
      )}

      {monthState.status === "error" && monthState.reason === "noSession" && (
        <div className="flex flex-col items-start gap-2 text-sm">
          <p>Inicia sesión en Woffu para ver el calendario.</p>
          <Button size="sm" onClick={props.onSignIn}>
            Ir a Hoy
          </Button>
        </div>
      )}

      {monthState.status === "error" && monthState.reason === "failed" && (
        <div className="flex flex-col items-start gap-2 text-sm">
          <p role="alert" className="text-destructive">
            No se pudo cargar el calendario.
          </p>
          <Button size="sm" variant="outline" onClick={props.onRetry}>
            Reintentar
          </Button>
        </div>
      )}

      {monthState.status === "ready" && (
        <>
          <Grid
            year={year}
            month={month}
            days={monthState.days}
            today={props.today}
            selected={selected}
            onSelect={props.onSelect}
          />
          <Legend />
          {selected && <Detail detail={detail} selected={selected} />}
        </>
      )}
    </section>
  );
}
