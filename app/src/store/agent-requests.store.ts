import { create } from "zustand";

import {
  answerRequest,
  listRequests,
  reopenRequest,
  type AgentRequest,
  type RequestAnswer,
  type RequestScope,
} from "@/lib/requests";

/**
 * «Por atender»: los pedidos abiertos y los resueltos de quien mira (o del
 * equipo), y cuántos le esperan a él para el contador de la navegación.
 *
 * El contador va aparte de la lista a propósito: con el filtro «Equipo» la
 * lista enseña los de todos, y el número de la barra tiene que seguir diciendo
 * cuántos son **tuyos**.
 *
 * Las listas son las de **todas** tus organizaciones; quien pinta las parte
 * con `inOrg` según la que se mira (command-and-control-527).
 */
interface AgentRequestsState {
  scope: RequestScope;
  open: AgentRequest[];
  closed: AgentRequest[];
  /** Los abiertos pedidos a quien mira, de todas sus organizaciones. */
  mineOpen: AgentRequest[];
  loaded: boolean;
  loading: boolean;
  error: string | null;
  /** Lo que un agente pidió abrir (`request:open`), hasta que la pantalla lo enseñe. */
  pendingOpen: { code: string; nonce: string } | null;
  setScope: (scope: RequestScope) => void;
  load: () => Promise<void>;
  refreshCount: () => Promise<void>;
  /** Algo cambió en el servidor (un evento `request:*`). */
  onChange: () => void;
  answer: (code: string, answer: RequestAnswer) => Promise<AgentRequest>;
  reopen: (code: string) => Promise<void>;
  askToOpen: (code: string, nonce: string) => void;
  clearPendingOpen: () => void;
}

export const useAgentRequestsStore = create<AgentRequestsState>()((set, get) => ({
  scope: "mine",
  open: [],
  closed: [],
  mineOpen: [],
  loaded: false,
  loading: false,
  error: null,
  pendingOpen: null,

  setScope: (scope) => {
    set({ scope });
    void get().load();
  },

  load: async () => {
    const scope = get().scope;
    set({ loading: true, error: null });
    try {
      const [open, closed] = await Promise.all([listRequests(scope, "open"), listRequests(scope, "closed")]);
      // Si mientras tanto cambiaron de filtro, esta respuesta ya no es la suya.
      if (get().scope !== scope) return;
      set({ open, closed, loaded: true, loading: false });
      if (scope === "mine") set({ mineOpen: open });
    } catch (e) {
      set({ loading: false, error: e instanceof Error ? e.message : String(e) });
    }
  },

  refreshCount: async () => {
    try {
      const mine = await listRequests("mine", "open");
      set({ mineOpen: mine });
    } catch {
      // El contador es un extra: sin red se queda el último.
    }
  },

  onChange: () => {
    void get().refreshCount();
    if (get().loaded) void get().load();
  },

  answer: async (code, answer) => {
    const done = await answerRequest(code, answer);
    // Pasa a «Resueltos» en el acto; la recarga del evento confirma.
    set((s) => ({
      open: s.open.filter((r) => r.code !== code),
      closed: [done, ...s.closed.filter((r) => r.code !== code)],
      mineOpen: s.mineOpen.filter((r) => r.code !== code),
    }));
    return done;
  },

  reopen: async (code) => {
    const back = await reopenRequest(code);
    // Back to the open ones at once; the event's reload confirms it.
    set((s) => ({
      open: [back, ...s.open.filter((r) => r.code !== code)],
      closed: s.closed.filter((r) => r.code !== code),
      mineOpen: [back, ...s.mineOpen.filter((r) => r.code !== code)],
    }));
  },

  askToOpen: (code, nonce) => set({ pendingOpen: { code, nonce } }),
  clearPendingOpen: () => set({ pendingOpen: null }),
}));
