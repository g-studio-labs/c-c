import { create } from "zustand";

import type { RequestsView } from "cac-web";

import { act, onComms } from "@/lib/core/comms";
import type { Whole } from "@/lib/core/answers";
import type { AgentRequest, AnswerDraft, RequestScope } from "@/lib/requests";

/**
 * «Por atender», como lo tiene `cac-core` (`core/src/requests.rs`): los pedidos
 * de la organización que se mira, cuántos te esperan a ti (aunque la lista
 * enseñe los del equipo) y cuántos en las demás.
 */
interface AgentRequestsState extends Omit<Whole<RequestsView>, "open" | "closed"> {
  open: AgentRequest[];
  closed: AgentRequest[];
  /** Lo que un agente pidió abrir (`request:open`), hasta que la pantalla lo enseñe. */
  pendingOpen: { code: string; nonce: string } | null;
  setScope: (scope: RequestScope) => void;
  /** `highlight`: el que señala la dirección, que se busca aunque no esté en la lista. */
  load: (highlight: string | null) => Promise<void>;
  refreshCount: () => Promise<void>;
  answer: (code: string, draft: AnswerDraft) => Promise<AgentRequest>;
  askToOpen: (code: string, nonce: string) => void;
  clearPendingOpen: () => void;
}

export const useAgentRequestsStore = create<AgentRequestsState>()((set) => ({
  scope: "mine",
  open: [],
  closed: [],
  loaded: false,
  loading: false,
  failed: false,
  mineCount: 0,
  elsewhere: [],
  pendingOpen: null,

  setScope: (scope) => {
    set({ scope });
    void act({ do: "setRequestScope", scope }).catch(() => {});
  },
  load: (highlight) => act({ do: "loadRequests", highlight }),
  refreshCount: () => act({ do: "countRequests" }),
  answer: (code, draft) => act<AgentRequest>({ do: "answerRequest", code, draft }),

  askToOpen: (code, nonce) => set({ pendingOpen: { code, nonce } }),
  clearPendingOpen: () => set({ pendingOpen: null }),
}));

onComms("requests", (view) => useAgentRequestsStore.setState(view));
