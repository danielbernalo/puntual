import { useState } from "react";
import { CommandError, resolveDecision, type Resolution } from "@/lib/ipc";
import { commandErrorMessage } from "@/app/messages";
import type { PendingScreenProps } from "@/app/types";
import { PendingList } from "./PendingList";
import { resolveOutcomeMessage } from "./pending";

/** Container: owns the IPC calls and the per-card state. */
export function PendingScreen({ snapshot, refreshSnapshot }: PendingScreenProps) {
  const [busyId, setBusyId] = useState<string | null>(null);
  const [messages, setMessages] = useState<Record<string, string>>({});

  const resolve = async (id: string, action: Resolution) => {
    setBusyId(id);
    setMessages(({ [id]: _dropped, ...rest }) => rest);
    let message: string | null = null;
    try {
      message = resolveOutcomeMessage(await resolveDecision(id, action));
    } catch (error) {
      message = commandErrorMessage(error instanceof CommandError ? error : new CommandError("unknown"));
    }
    if (message) setMessages((current) => ({ ...current, [id]: message }));
    try {
      await refreshSnapshot();
    } catch {
      // The next status-changed event refreshes it anyway.
    }
    setBusyId(null);
  };

  return (
    <PendingList
      decisions={snapshot.pending}
      today={snapshot.date}
      busyId={busyId}
      messages={messages}
      onSignNow={(id) => void resolve(id, "signNow")}
      onIgnore={(id) => void resolve(id, "ignore")}
    />
  );
}
