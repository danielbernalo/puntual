import { useEffect, useRef, useState } from "react";
import { AppShell } from "@/app/AppShell";
import type { ScreenProps, View } from "@/app/types";
import { useAppState } from "@/app/useAppState";
import { CalendarScreen } from "@/features/calendar/CalendarScreen";
import { DoctorScreen } from "@/features/doctor/DoctorScreen";
import { OnboardingContainer, needsLogin } from "@/features/onboarding/OnboardingContainer";
import { PendingScreen } from "@/features/pending/PendingScreen";
import { SettingsScreen } from "@/features/settings/SettingsScreen";
import { TodayContainer } from "@/features/today/TodayContainer";

/** Re-render each minute so the header date and progress stay current. */
function useNow(): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 60_000);
    return () => clearInterval(id);
  }, []);
  return now;
}

export default function App() {
  const state = useAppState();
  const now = useNow();
  const [view, setView] = useState<View>("today");
  const { snapshot, session, settings } = state;

  // Back to Hoy whenever a sign-in completes (signed out -> signed in).
  const wasLoggedOut = useRef(true);
  const loggedOut = session !== null && needsLogin(session);
  useEffect(() => {
    if (session === null) return;
    if (wasLoggedOut.current && !loggedOut) setView("today");
    wasLoggedOut.current = loggedOut;
  }, [session, loggedOut]);

  if (snapshot === null || session === null || settings === null) {
    return (
      <AppShell now={now} view={view} pendingCount={0} showTabs={false} onNavigate={setView}>
        <p role="status" className="p-4 text-sm text-muted-foreground">
          {state.failed ? "No se pudo cargar el estado de Puntual." : "Cargando…"}
        </p>
        {state.failed && (
          <button className="mx-4 text-sm underline" onClick={() => void state.refresh()}>
            Reintentar
          </button>
        )}
      </AppShell>
    );
  }

  if (loggedOut) {
    return (
      <AppShell now={now} view={view} pendingCount={0} showTabs={false} onNavigate={setView}>
        <OnboardingContainer session={session} onRetry={() => void state.refresh()} />
      </AppShell>
    );
  }

  const screenProps: ScreenProps = {
    snapshot,
    session,
    settings,
    refresh: state.refresh,
    refreshSnapshot: state.refreshSnapshot,
    refreshSession: state.refreshSession,
    applySettings: state.applySettings,
    navigate: setView,
  };

  return (
    <AppShell
      now={now}
      view={view}
      pendingCount={snapshot.pendingCount}
      showTabs
      onNavigate={setView}
    >
      {view === "today" && (
        <TodayContainer
          snapshot={snapshot}
          session={session}
          refreshSnapshot={state.refreshSnapshot}
          navigate={setView}
          now={now}
        />
      )}
      {view === "calendar" && <CalendarScreen {...screenProps} />}
      {view === "pending" && <PendingScreen {...screenProps} />}
      {view === "doctor" && <DoctorScreen {...screenProps} />}
      {view === "settings" && <SettingsScreen {...screenProps} />}
    </AppShell>
  );
}
