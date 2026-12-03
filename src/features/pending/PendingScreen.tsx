import { useState } from "react";
import { CommandError, openWoffu, resolveDecision, toCommandError, type Resolution } from "@/lib/ipc";
import { commandErrorMessage } from "@/app/messages";
import type { PendingScreenProps } from "@/app/types";
import { PendingList } from "./PendingList";
import { resolveOutcomeMessage, woffuUrl } from "./pending";

/** Container: owns the IPC calls and the per-card state. */
export function PendingScreen({ snapshot, session, refreshSnapshot }: PendingScreenProps) {
  const [busyId, setBusyId] = useState<string | null>(null);
  const [messages, setMessages] = useState<Record<string, string>>({});
  const [openedIds, setOpenedIds] = useState<string[]>([]);
  // Only decides whether to offer the button; the backend builds and checks the address.
  const canOpenWoffu = woffuUrl(session.host) !== null;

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

  const correctInWoffu = async (id: string) => {
    if (!canOpenWoffu) return;
    setMessages(({ [id]: _dropped, ...rest }) => rest);
    try {
      await openWoffu();
      setOpenedIds((current) => (current.includes(id) ? current : [...current, id]));
    } catch (rejection) {
      const error = toCommandError(rejection);
      // "unavailable" means the browser could not be opened; other codes say why
      // there was nothing to open (no session, keychain locked).
      const message =
        error.code === "unavailable" || error.code === "unknown"
          ? "No se pudo abrir Woffu en el navegador."
          : commandErrorMessage(error);
      setMessages((current) => ({ ...current, [id]: message }));
    }
  };

  return (
    <PendingList
      decisions={snapshot.pending}
      today={snapshot.date}
      busyId={busyId}
      messages={messages}
      onSignNow={(id) => void resolve(id, "signNow")}
      onIgnore={(id) => void resolve(id, "ignore")}
      canOpenWoffu={canOpenWoffu}
      openedIds={openedIds}
      onCorrectInWoffu={(id) => void correctInWoffu(id)}
      onCorrected={(id) => void resolve(id, "ignore")}
    />
  );
}
