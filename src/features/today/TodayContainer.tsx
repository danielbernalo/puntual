import { useState } from "react";
import { CommandError, setPausedToday, signNow } from "@/lib/ipc";
import { commandErrorMessage, signNowMessage } from "@/app/messages";
import type { ScreenProps } from "@/app/types";
import { TodayScreen, type Notice } from "./TodayScreen";

export function TodayContainer({
  snapshot,
  session,
  refreshSnapshot,
  navigate,
  now,
}: Pick<ScreenProps, "snapshot" | "session" | "refreshSnapshot" | "navigate"> & { now: Date }) {
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setNotice(null);
    try {
      await action();
    } catch (error) {
      const failure = error instanceof CommandError ? error : new CommandError("unknown");
      setNotice({ tone: "error", text: commandErrorMessage(failure) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <TodayScreen
      snapshot={snapshot}
      session={session}
      now={now}
      busy={busy}
      notice={notice}
      onSignNow={() =>
        void run(async () => {
          const outcome = await signNow();
          setNotice({
            tone: outcome.outcome === "failed" ? "error" : "info",
            text: signNowMessage(outcome),
          });
        })
      }
      onTogglePause={(paused) =>
        void run(async () => {
          await setPausedToday(paused);
          await refreshSnapshot();
        })
      }
      onResolve={() => navigate("pending")}
    />
  );
}
