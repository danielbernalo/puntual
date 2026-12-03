import { useEffect, useState } from "react";
import { onLoginFailed, openWoffuLogin, type LoginFailureReason, type SessionStatus } from "@/lib/ipc";
import { OnboardingScreen, type OnboardingReason } from "./OnboardingScreen";

/** Why the user is signed out, from what `session_status` says. */
export function onboardingReason(session: SessionStatus): OnboardingReason {
  if (session.error === "keychainUnavailable") return "keychainUnavailable";
  if (session.error === "storedSessionInvalid") return "storedSessionInvalid";
  if (session.loggedIn && session.expired) return "expired";
  return "noSession";
}

/** True when the app must show onboarding instead of the tabs. */
export function needsLogin(session: SessionStatus): boolean {
  return !session.loggedIn || session.expired || session.error !== undefined;
}

export function OnboardingContainer({
  session,
  onRetry,
}: {
  session: SessionStatus;
  onRetry: () => void;
}) {
  const [failure, setFailure] = useState<LoginFailureReason | null>(null);
  const [busy, setBusy] = useState(false);
  const [openFailed, setOpenFailed] = useState(false);

  useEffect(() => {
    const pending = onLoginFailed((f) => {
      setFailure(f.reason);
      setBusy(false);
    });
    return () => void pending.then((stop) => stop());
  }, []);

  const login = async () => {
    setFailure(null);
    setOpenFailed(false);
    setBusy(true);
    try {
      await openWoffuLogin();
    } catch {
      setOpenFailed(true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <OnboardingScreen
      reason={onboardingReason(session)}
      failure={failure}
      busy={busy}
      openFailed={openFailed}
      onLogin={() => void login()}
      onRetry={onRetry}
    />
  );
}
