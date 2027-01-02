import type { AgentRequest as CoreRequest, AnswerDraft, RequestBody as CoreBody, RequestKind, RequestScope } from "cac-web";

import type { Whole } from "@/lib/core/answers";
import type { MessageKey } from "@/lib/i18n";

/** Los pedidos de los agentes («Por atender»). El contrato es el del core. */
export type { AnswerDraft, RequestKind, RequestScope };

/** Cada tipo trae sólo lo suyo. */
export type RequestBody = Omit<CoreBody, "options"> & { options?: { label: string; consequence: string; recommended?: boolean }[] };
type IfAny = "answer" | "publishedAt";
export type AgentRequest = Omit<Whole<CoreRequest>, IfAny | "body"> & Pick<CoreRequest, IfAny> & { body: RequestBody };

/** Uno de un tipo que esta versión no conoce (`unknown`) se lee sin él. */
export const KIND_LABEL: Partial<Record<RequestKind, MessageKey>> = {
  approve_message: "work:requests.kind.approve_message",
  test: "work:requests.kind.test",
  decide: "work:requests.kind.decide",
  run: "work:requests.kind.run",
  obtain: "work:requests.kind.obtain",
};
