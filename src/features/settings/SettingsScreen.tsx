import { useState } from "react";
import { CommandError, logout, updateSettings, type SettingsPatch } from "@/lib/ipc";
import { commandErrorMessage } from "@/app/messages";
import type { SettingsScreenProps } from "@/app/types";
import { SettingsForm, type Confirmation } from "./SettingsForm";
import { draftFrom, invalidSettingsMessage, isDirty, type Draft } from "./settings";

function failureMessage(error: unknown): string {
  const failure = error instanceof CommandError ? error : new CommandError("unknown");
  if (failure.code === "invalidSettings" && failure.detail) return invalidSettingsMessage(failure.detail);
  return commandErrorMessage(failure);
}

/** Container: owns the IPC calls, the slider draft and the confirmations. */
export function SettingsScreen({
  settings,
  session,
  refreshSnapshot,
  refreshSession,
  applySettings,
}: SettingsScreenProps) {
  const [draft, setDraft] = useState<Draft>(() => draftFrom(settings));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (failure) {
      setError(failureMessage(failure));
    } finally {
      setBusy(false);
    }
  };

  const save = (patch: SettingsPatch) =>
    run(async () => {
      applySettings(await updateSettings(patch));
      setConfirmation(null);
      await refreshSnapshot().catch(() => undefined);
    });

  return (
    <SettingsForm
      settings={settings}
      session={session}
      draft={draft}
      dirty={isDirty(draft, settings)}
      busy={busy}
      error={error}
      confirmation={confirmation}
      onDraftChange={setDraft}
      onSave={() => void save({ window: draft.window, catchUpMinutes: draft.catchUpMinutes })}
      onToggleDryRun={(on) => {
        if (on) void save({ dryRun: true });
        else setConfirmation("dryRunOff");
      }}
      onToggleAutostart={(on) => void save({ autostart: on })}
      onToggleSignBreaks={(on) => void save({ signBreaks: on })}
      onRequestLogout={() => setConfirmation("logout")}
      onCancel={() => setConfirmation(null)}
      onConfirm={() => {
        if (confirmation === "dryRunOff") void save({ dryRun: false });
        else if (confirmation === "logout") {
          void run(async () => {
            await logout();
            setConfirmation(null);
            await refreshSession();
          });
        }
      }}
    />
  );
}
