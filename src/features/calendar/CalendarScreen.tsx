import { useEffect, useState } from "react";
import { CommandError } from "@/lib/ipc";
import type { CalendarScreenProps } from "@/app/types";
import { calendarMonth, dayDetail } from "./api";
import { shiftMonth } from "./calendar";
import { CalendarView, type DetailState, type MonthState } from "./CalendarView";

function isoDay(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Container: owns the month, the selected day and the IPC calls. */
export function CalendarScreen({ navigate, now }: CalendarScreenProps & { now?: Date }) {
  const [clock] = useState(() => now ?? new Date());
  const [{ year, month }, setMonthOfYear] = useState({
    year: clock.getFullYear(),
    month: clock.getMonth() + 1,
  });
  const [monthState, setMonthState] = useState<MonthState>({ status: "loading" });
  const [reload, setReload] = useState(0);
  const [selected, setSelected] = useState<string | null>(null);
  const [detail, setDetail] = useState<DetailState>({ status: "idle" });

  useEffect(() => {
    let current = true;
    setMonthState({ status: "loading" });
    calendarMonth(year, month).then(
      (days) => current && setMonthState({ status: "ready", days }),
      (error: unknown) =>
        current &&
        setMonthState({
          status: "error",
          reason: error instanceof CommandError && error.code === "noSession" ? "noSession" : "failed",
        }),
    );
    return () => {
      current = false;
    };
  }, [year, month, reload]);

  useEffect(() => {
    if (!selected) return;
    let current = true;
    setDetail({ status: "loading", date: selected });
    dayDetail(selected).then(
      (value) => current && setDetail({ status: "ready", detail: value }),
      () => current && setDetail({ status: "error", date: selected }),
    );
    return () => {
      current = false;
    };
  }, [selected]);

  const move = (delta: number) => {
    setMonthOfYear((m) => shiftMonth(m.year, m.month, delta));
    setSelected(null);
    setDetail({ status: "idle" });
  };

  return (
    <CalendarView
      year={year}
      month={month}
      today={isoDay(clock)}
      monthState={monthState}
      selected={selected}
      detail={detail}
      onPrevious={() => move(-1)}
      onNext={() => move(1)}
      onSelect={setSelected}
      onRetry={() => setReload((n) => n + 1)}
      onSignIn={() => navigate("today")}
    />
  );
}
