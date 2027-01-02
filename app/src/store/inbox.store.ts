import { create } from "zustand";

import { act, onComms } from "@/lib/core/comms";

/**
 * What happened while you were away, as the server keeps it and `cac-core`
 * brings it (`core/src/inbox.rs`).
 *
 * Distinct from `notifications.store`, which is a delivery log: that one
 * answers "did the OS notification fire, and if not why", and only ever knows
 * about the session it lived in.
 */

export interface InboxItem {
  id: string;
  orgId: string;
  kind: string;
  title: string;
  body: string;
  link: string;
  readAt?: string | null;
  createdAt: string;
  /**
   * Quién lo causó: vacío la app, `"mcp"` un agente.
   *
   * Ausente en todo lo anterior a esta columna, y está bien: aquello no lo
   * escribió ningún agente. Lo declara el cliente que hizo la petición, así que
   * dice de dónde vino, no quién tenía permiso.
   */
  via?: string | null;
  /**
   * De qué conversación es, para plegarla con las suyas. Lo manda el servidor;
   * ver `lib/notification-groups.ts`.
   *
   * Ausente en las filas anteriores a esta columna **y en las que el servidor no
   * supo agrupar** —un recordatorio de reunión de antes, por ejemplo—. Sin ella
   * la fila se pinta suelta, que es como estaba todo antes de plegar nada.
   */
  groupKey?: string | null;
  /** Cómo se llama esa conversación: «#portento», «Ana», el título de la tarea. */
  groupLabel?: string | null;
}

/**
 * Cuántos avisos hay de una conversación, contados sobre **toda** la bandeja.
 *
 * El feed trae una página de 50 y no pagina, así que contar los miembros que
 * llegaron diría «#portento (50)» habiendo trescientos guardados.
 */
export interface GroupTally {
  key: string;
  label: string;
  total: number;
  unread: number;
}

export interface InboxPrefs {
  mentions: boolean;
  dms: boolean;
  comments: boolean;
  reports: boolean;
  /**
   * Invertido, y es el único: apaga los avisos de tu propio trabajo.
   *
   * Al derecho habría llegado en `false` para todo el que ya tuviera
   * preferencias guardadas —una columna nueva nace en el cero de su tipo—, es
   * decir apagado justo para quien más lo usa. Así el cero significa «no lo he
   * apagado», que es lo que se quiere decir.
   */
  workQuiet?: boolean;
  /** Lo corriente de los canales que sigues. Sólo llega de ahí. */
  messages: boolean;
  /**
   * Invertido como `workQuiet`, y por lo mismo: apaga los recordatorios de
   * reuniones periódicas.
   *
   * Existe porque una reunión suena **y vuelve a sonar cada semana**. Un aviso
   * suelto que no interesa se ignora una vez; uno recurrente que no se puede
   * callar acaba con la campana entera silenciada.
   */
  meetingsQuiet?: boolean;
  /**
   * Invertido como los dos de arriba: apaga la actividad de CI (R9), cada run
   * de GitHub Actions al terminar y cada deploy al acabar. Es la clase más
   * habladora de la campana, y ésta es su válvula.
   */
  ciQuiet?: boolean;
  /** Invertido: apaga los avisos del vigilante de telemetría. */
  telemetryQuiet?: boolean;
  /** Invertido: apaga los avisos de los backups de bases (#166). */
  backupsQuiet?: boolean;
  /** Invertido: apaga los avisos al teléfono sin tocar la campana (W2). */
  pushQuiet?: boolean;
  /** Al derecho: la actividad de CI también al teléfono. Viene apagado. */
  pushCi?: boolean;
}

interface InboxState {
  items: InboxItem[];
  unread: number;
  /** Recuento por conversación sobre toda la bandeja, no sobre la página. */
  groups: GroupTally[];
  loading: boolean;
  orgId: string | null;

  markRead: (ids: string[]) => Promise<void>;
  /** Toda una conversación, por su clave: quien sabe cuántas son es el servidor. */
  markReadGroup: (key: string) => Promise<void>;
  markAllRead: () => Promise<void>;
  prefs: InboxPrefs | null;
  loadPrefs: () => Promise<void>;
  savePrefs: (p: InboxPrefs) => Promise<void>;
}

export const useInboxStore = create<InboxState>((set, get) => ({
  items: [],
  unread: 0,
  groups: [],
  loading: false,
  orgId: null,

  markRead: (ids) => act({ do: "markRead", ids }),
  markReadGroup: (key) => act({ do: "markGroupRead", key }),
  markAllRead: () => act({ do: "markAllRead" }),

  prefs: null,

  loadPrefs: async () => set({ prefs: await act<InboxPrefs | null>({ do: "loadPrefs" }) }),

  savePrefs: async (prefs) => {
    const before = get().prefs;
    set({ prefs });
    try {
      // The server's answer wins: it forces mentions back on.
      set({ prefs: await act<InboxPrefs>({ do: "savePrefs", prefs: { ...allOn, ...prefs } }) });
    } catch (e) {
      set({ prefs: before });
      throw e;
    }
  },
}));

const allOn = {
  workQuiet: false, meetingsQuiet: false, ciQuiet: false, telemetryQuiet: false, backupsQuiet: false,
  pushQuiet: false, pushCi: false,
};

onComms("inbox", ({ feed, orgId }) =>
  useInboxStore.setState({ items: feed.items, unread: feed.unread, groups: feed.groups, orgId, loading: false }),
);
