import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import type { LoginFailureReason } from "@/lib/ipc";

export type OnboardingReason = "noSession" | "expired" | "keychainUnavailable" | "storedSessionInvalid";

export interface OnboardingScreenProps {
  reason: OnboardingReason;
  /** Last `login-failed` reason, if any. */
  failure: LoginFailureReason | null;
  /** The login window is being opened. */
  busy: boolean;
  /** `open_woffu_login` itself failed. */
  openFailed?: boolean;
  onLogin: () => void;
  onRetry: () => void;
}

const REASON_TEXT: Record<OnboardingReason, string> = {
  noSession: "Aún no has iniciado sesión en Woffu.",
  expired: "Tu sesión de Woffu ha caducado. Inicia sesión de nuevo para continuar.",
  keychainUnavailable:
    "No se pudo acceder al llavero del sistema. Desbloquéalo y vuelve a intentarlo; es posible que tu sesión siga guardada.",
  storedSessionInvalid: "La sesión guardada no es válida. Inicia sesión de nuevo.",
};

const FAILURE_TEXT: Record<LoginFailureReason, string> = {
  timeout: "No se completó el inicio de sesión a tiempo. Inténtalo de nuevo.",
  keychainUnavailable:
    "No se pudo guardar la sesión en el llavero del sistema. Desbloquéalo e inténtalo de nuevo.",
};

/** First-run / signed-out screen. Pure props to JSX. */
export function OnboardingScreen({ reason, failure, busy, openFailed, onLogin, onRetry }: OnboardingScreenProps) {
  const canLogin = reason !== "keychainUnavailable";
  return (
    <section aria-label="Inicio de sesión" className="flex flex-col gap-4 p-5">
      <h2 className="text-lg font-semibold">Bienvenido a Puntual</h2>
      <p className="text-sm text-muted-foreground">
        Puntual ficha por ti en Woffu a tu horario teórico, con unos minutos de variación, y te avisa si
        falta una entrada o una salida.
      </p>
      <p className="text-sm font-medium">{REASON_TEXT[reason]}</p>
      {failure && (
        <Alert variant="destructive" role="alert">
          <AlertDescription>{FAILURE_TEXT[failure]}</AlertDescription>
        </Alert>
      )}
      {openFailed && (
        <Alert variant="destructive" role="alert">
          <AlertDescription>No se pudo abrir la ventana de inicio de sesión.</AlertDescription>
        </Alert>
      )}
      {canLogin ? (
        <Button size="lg" disabled={busy} onClick={onLogin}>
          Iniciar sesión en Woffu
        </Button>
      ) : (
        <Button size="lg" onClick={onRetry}>
          Reintentar
        </Button>
      )}
      <p className="text-xs text-muted-foreground">
        El inicio de sesión abre la página de Woffu (contraseña, Microsoft, etc.). Puntual nunca ve tu
        contraseña: solo guarda la sesión en el llavero del sistema.
      </p>
    </section>
  );
}
