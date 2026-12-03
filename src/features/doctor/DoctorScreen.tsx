import { useCallback, useEffect, useMemo, useState } from "react";
import type { DoctorScreenProps } from "@/app/types";
import { openWoffuLogin, updateSettings } from "@/lib/ipc";
import { askNotifications, readAutostart, readNotifications } from "./api";
import { deriveChecklist, type Capability, type FixAction, type NotificationState } from "./checklist";
import { DoctorView } from "./DoctorView";

function localToday(now: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${p(now.getMonth() + 1)}-${p(now.getDate())}`;
}

/** Container: owns IPC and plugin state for the Diagnóstico tab. */
export function DoctorScreen({ snapshot, session, navigate, refresh, applySettings }: DoctorScreenProps) {
  const [autostart, setAutostartState] = useState<Capability>("loading");
  const [notifications, setNotifications] = useState<NotificationState>("loading");
  const [busy, setBusy] = useState<FixAction | null>(null);

  useEffect(() => {
    let live = true;
    void readAutostart().then((s) => live && setAutostartState(s));
    void readNotifications().then((s) => live && setNotifications(s));
    return () => {
      live = false;
    };
  }, []);

  const items = useMemo(
    () => deriveChecklist({ snapshot, session, today: localToday(new Date()), autostart, notifications }),
    [snapshot, session, autostart, notifications],
  );

  const onFix = useCallback(
    async (action: FixAction) => {
      setBusy(action);
      try {
        switch (action) {
          case "login":
            await openWoffuLogin().catch(() => undefined);
            break;
          case "refresh":
            await refresh().catch(() => undefined);
            break;
          case "openSettings":
            navigate("settings");
            break;
          case "enableAutostart":
            // Persist through Settings so the startup sync does not revert the OS registration.
            try {
              applySettings(await updateSettings({ autostart: true }));
            } catch {
              // The state read below reports the real outcome.
            }
            setAutostartState(await readAutostart());
            break;
          case "requestNotifications":
            setNotifications(await askNotifications());
            break;
        }
      } finally {
        setBusy(null);
      }
    },
    [navigate, refresh, applySettings],
  );

  return <DoctorView items={items} busy={busy} onFix={onFix} />;
}
