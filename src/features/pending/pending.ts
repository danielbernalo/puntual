import { formatTime } from "@/app/format";
import { SIGN_KIND_LABEL, errorKindMessage } from "@/app/messages";
import type { PendingDecision, ResolveOutcome } from "@/lib/ipc";

const lower = (text: string) => text.toLowerCase();

/** Spanish card title by reason, using the planned time and the sign kind. */
export function decisionTitle(decision: PendingDecision): string {
  const time = formatTime(decision.sign.planned);
  const kind = SIGN_KIND_LABEL[decision.sign.kind];
  switch (decision.reason) {
    case "catchUp":
      return `${kind} ${time} no fichada (PC apagada)`;
    case "missed":
      return `Falta la ${lower(kind)} de las ${time}`;
    case "unconfirmed":
      return `Woffu no confirmó el fichaje de las ${time}`;
    case "rejected":
      return `Woffu rechazó la ${lower(kind)} de las ${time}`;
  }
}

/** Extra explanation under the title, when the reason needs one. */
export function decisionHint(decision: PendingDecision): string | null {
  switch (decision.reason) {
    case "unconfirmed":
      return "Puede haberse registrado. Revisa Woffu antes de fichar de nuevo.";
    case "rejected":
      return "Woffu no aceptó el fichaje. Puede estar restringido por red o dispositivo.";
    case "missed":
      return "No se fichó a tiempo.";
    case "catchUp":
      return null;
  }
}

/** Message for the outcome of a resolution; null when the card simply goes away. */
export function resolveOutcomeMessage(outcome: ResolveOutcome): string | null {
  switch (outcome.outcome) {
    case "ignored":
    case "signed":
      return null;
    case "notFound":
      return "Esta decisión ya no existe.";
    case "wouldSign":
      return "Modo prueba: no se envió nada a Woffu.";
    case "alreadyRegistered":
      return "Woffu ya tiene este fichaje registrado.";
    case "unconfirmed":
      return "Woffu no confirmó el fichaje. Revisa Woffu antes de intentarlo de nuevo.";
    case "notToday":
      return "Solo se puede fichar ahora un fichaje de hoy. Ignóralo si ya no hace falta.";
    case "outOfOrder":
      return "Antes hay que resolver el fichaje anterior.";
    case "failed":
      return errorKindMessage(outcome.error);
  }
}
