import { create } from "zustand";
import { api } from "@/lib/api";
import { useAuthStore } from "@/store/auth.store";
import { applyReaction, type Reaction } from "@/lib/reactions";
import { nombreDe } from "@/lib/nombres";

/**
 * The space's channel.
 *
 * Only the open channel's messages live here. A cache per space would have to
 * answer "is this page still current?" on every reconnect, and the answer is
 * cheap to just re-fetch: a channel is read from the bottom and the bottom is
 * one request.
 *
 * `unreadBySpace` is the exception — the navigator needs every space's count at
 * once, so it comes from a single grouped endpoint rather than a request per row.
 */

/**
 * Lo que una respuesta enseña de lo que contesta. Lo lee el servidor al pedir
 * el hilo, no se copia al escribir: si lo citado se edita, la cita dice lo
 * nuevo, y si se retira vuelve `gone` y sin texto. Ver `backend/.../domain/reply.go`.
 */
export interface MessageQuote {
  id: string;
  authorName: string;
  /** El agente que escribió la línea citada: se firma como ella. */
  agent?: { name: string };
  body: string;
  gone: boolean;
}

export interface ChatMessage {
  id: string;
  spaceId: string;
  authorUserId: string;
  authorName: string;
  /** The agent identity that wrote it: another participant, even to its owner. */
  agent?: { name: string };
  /** `mcp`: lo escribió un agente con el token de esa persona. */
  via?: string;
  /**
   * Quién habla: una persona, o cac.
   *
   * `authorUserId` sigue trayendo a alguien en las dos —en una línea del
   * sistema, quien la provocó— así que **esto es lo único que las distingue**.
   * Tratarlas por el autor es lo que pondría Editar y Retirar sobre un aviso
   * automático, firmado además con el nombre de quien lo causó.
   *
   * Opcional porque un backend anterior a la columna no la manda, y entonces
   * todo es de una persona — que es exactamente como era.
   */
  kind?: "user" | "system";
  body: string;
  createdAt: string;
  updatedAt: string;
  /** Contadas para mí. Un backend anterior a las reacciones no las manda. */
  reactions?: Reaction[];
  /** A qué contesta, si contesta a algo. */
  replyTo?: MessageQuote;
}

/**
 * La última línea de un canal, para pintarla debajo de su nombre en la lista,
 * como en WhatsApp. El cuerpo viene recortado: es un adelanto.
 */
export interface ChatLatest {
  spaceId: string;
  authorUserId: string;
  authorName: string;
  agentName?: string;
  kind?: "user" | "system";
  body: string;
  createdAt: string;
}

/** Un fichero que se enseñó en el canal. Sale de los cuerpos, no de una tabla. */
export interface ChatMediaItem {
  id: string;
  url: string;
  fileName: string;
  contentType?: string;
  bytes?: number;
  messageId: string;
  postedAt: string;
  authorName?: string;
}

/** Un enlace que se pegó en el canal, con las palabras que le pusieron. */
export interface ChatLinkItem {
  url: string;
  label?: string;
  messageId: string;
  postedAt: string;
  authorName?: string;
}

/**
 * Una página de una pestaña, y por dónde seguir.
 *
 * `before` viene aparte y no se deduce del último elemento: una página aquí es
 * una ventana **de canal**, no de resultados, así que puede volver corta sin
 * que se haya acabado el historial. Ver `domain.ChatMediaPage` en el servidor.
 */
export interface ChatTabPage<T> {
  items: T[];
  before?: string;
}

interface ChatState {
  /** The channel currently on screen, oldest-first — the order it renders in. */
  messages: ChatMessage[];
  /** Which space `messages` belongs to; null when the panel has never opened. */
  spaceId: string | null;
  loading: boolean;
  /** True while a `before` page is in flight, so the scroller doesn't ask twice. */
  loadingOlder: boolean;
  /** False once a backwards page comes back short — there is no more history. */
  hasMore: boolean;
  unreadBySpace: Record<string, number>;
  /** La última línea de cada canal. Ver `ChatLatest`. */
  latestBySpace: Record<string, ChatLatest>;
  /**
   * Los canales que sigo. Seguir es decir «avísame también de lo corriente»:
   * sin eso, sólo una mención genera notificación, y con eso encendido para
   * todo el espacio la bandeja acabaría siendo una copia del chat.
   */
  following: string[];
  /**
   * Which channel is on screen, if any. Named for the panel it used to be; it
   * now means "the Channels screen is showing this space", and its one job is
   * to stop the notifier announcing messages you are watching arrive.
   */
  panelOpen: boolean;

  openPanel: (spaceId: string) => Promise<void>;
  closePanel: () => void;
  /** Abrir un canal: vacía lo que hubiera y trae la primera página. */
  fetch: (spaceId: string) => Promise<void>;
  /**
   * Volver a pedir el canal que ya está abierto, **sin vaciarlo**.
   *
   * `fetch` está escrito para cambiar de canal, donde vaciar es lo correcto. Pero
   * lo llamaba también todo lo demás —enviar, editar, borrar, un mensaje que
   * llega, volver a la ventana— y ahí vaciar es destructivo: tira todas las
   * páginas viejas que alguien había cargado subiendo, reinicia `hasMore` y deja
   * la lista en blanco mientras vuelve la respuesta.
   */
  refrescar: () => Promise<void>;
  fetchOlder: () => Promise<void>;
  post: (spaceId: string, body: string, replyToId?: string) => Promise<void>;
  edit: (spaceId: string, messageId: string, body: string) => Promise<void>;
  withdraw: (spaceId: string, messageId: string) => Promise<void>;
  /**
   * Poner o quitar mi emoji. Se pinta en el acto y se deshace si el servidor
   * dice que no: esperar la vuelta para ver tu propio 👍 se nota.
   */
  react: (spaceId: string, messageId: string, emoji: string, on: boolean) => Promise<void>;
  /** Alguien reaccionó en un canal: si es el abierto, se relee. */
  onReaction: (spaceId: string) => Promise<void>;
  markRead: (spaceId: string) => Promise<void>;
  fetchUnread: () => Promise<void>;
  fetchFollowing: () => Promise<void>;
  setFollowing: (spaceId: string, on: boolean) => Promise<void>;
  /**
   * A message arrived on the stream. Echo filtering happens in the events hook,
   * which owns that rule for every event type; by the time it calls this, the
   * message is somebody else's or the panel is open on it.
   */
  onIncoming: (spaceId: string) => Promise<void>;
  /**
   * Una línea nueva en un canal, con lo que trae el evento: se pone como su
   * última línea sin pedir nada al servidor.
   */
  noteLatest: (latest: ChatLatest) => void;
}

const PAGE = 50;

export const useChatStore = create<ChatState>((set, get) => ({
  messages: [],
  spaceId: null,
  loading: false,
  loadingOlder: false,
  hasMore: true,
  unreadBySpace: {},
  latestBySpace: {},
  following: [],
  panelOpen: false,

  openPanel: async (spaceId) => {
    set({ panelOpen: true });
    await get().fetch(spaceId);
    // Opening the channel is reading it. Done after the fetch so a failed load
    // doesn't clear a badge for messages the person never saw.
    await get().markRead(spaceId);
  },

  closePanel: () => set({ panelOpen: false }),

  fetch: async (spaceId) => {
    // Switching spaces must not leave the previous channel's lines on screen
    // under the new channel's name.
    set({ loading: true, spaceId, messages: [], hasMore: true });
    try {
      const res = await api.get<{ data: ChatMessage[] }>(
        `/api/v1/task-spaces/${spaceId}/chat?limit=${PAGE}`,
      );
      const msgs = res.data ?? [];
      // A late response for a space the person already navigated away from
      // would otherwise render under the wrong header.
      if (get().spaceId !== spaceId) return;
      set({ messages: msgs, hasMore: msgs.length === PAGE, loading: false });
    } catch (e) {
      if (get().spaceId === spaceId) set({ loading: false });
      throw e;
    }
  },

  /**
   * Refresca el canal abierto fundiendo la primera página con lo que ya hay.
   *
   * Se funde por id y se reordena por fecha, en vez de reemplazar: quien tenía
   * cinco páginas cargadas las conserva, y los mensajes editados o borrados en el
   * intervalo se corrigen igual porque la página nueva pisa a la vieja.
   */
  refrescar: async () => {
    const spaceId = get().spaceId;
    if (!spaceId) return;
    const res = await api.get<{ data: ChatMessage[] }>(
      `/api/v1/task-spaces/${spaceId}/chat?limit=${PAGE}`,
    );
    const frescos = res.data ?? [];
    // Una respuesta tardía de un canal del que ya se salió no puede pintar aquí.
    if (get().spaceId !== spaceId) return;
    set((prev) => {
      const porId = new Map(prev.messages.map((m) => [m.id, m]));
      for (const m of frescos) porId.set(m.id, m);
      // Lo que el servidor ya no manda **y cae dentro de la ventana que acaba de
      // devolver** se ha borrado; fuera de esa ventana son páginas viejas que
      // siguen siendo válidas y no se tocan.
      const masViejoFresco = frescos[0]?.createdAt;
      const vivos = [...porId.values()].filter(
        (m) =>
          !masViejoFresco ||
          m.createdAt < masViejoFresco ||
          frescos.some((f) => f.id === m.id),
      );
      vivos.sort((a, b) => a.createdAt.localeCompare(b.createdAt));
      return { messages: vivos };
    });
  },

  fetchOlder: async () => {
    const { spaceId, messages, hasMore, loadingOlder } = get();
    if (!spaceId || !hasMore || loadingOlder || messages.length === 0) return;
    set({ loadingOlder: true });
    try {
      // The cursor is the oldest line on screen: "what came before this".
      const before = encodeURIComponent(messages[0].createdAt);
      const res = await api.get<{ data: ChatMessage[] }>(
        `/api/v1/task-spaces/${spaceId}/chat?limit=${PAGE}&before=${before}`,
      );
      const older = res.data ?? [];
      if (get().spaceId !== spaceId) return;
      set((s) => ({
        messages: [...older, ...s.messages],
        hasMore: older.length === PAGE,
        loadingOlder: false,
      }));
    } catch (e) {
      set({ loadingOlder: false });
      throw e;
    }
  },

  post: async (spaceId, body, replyToId) => {
    await api.post(`/api/v1/task-spaces/${spaceId}/chat`, replyToId ? { body, replyToId } : { body }, true);
    // Lo mío también es la última línea del canal. El eco del evento no llega
    // a quien escribe (ver `mine` en use-report-events), así que se pone aquí.
    const me = useAuthStore.getState().session;
    get().noteLatest({
      spaceId, body, kind: "user", createdAt: new Date().toISOString(),
      authorUserId: me?.id ?? "", authorName: me ? nombreDe(me) : "",
    });
    // Refetch rather than append the response: the server assigns the timestamp,
    // and a locally-appended line would sort wrong against anything that landed
    // in between.
    await get().refrescar();
  },

  edit: async (spaceId, messageId, body) => {
    await api.patch(`/api/v1/task-spaces/${spaceId}/chat/${messageId}`, { body });
    await get().refrescar();
  },

  withdraw: async (spaceId, messageId) => {
    await api.delete(`/api/v1/task-spaces/${spaceId}/chat/${messageId}`);
    await get().refrescar();
  },

  react: async (spaceId, messageId, emoji, on) => {
    const antes = get().messages.find((m) => m.id === messageId)?.reactions;
    const yo = useAuthStore.getState().session;
    const me = yo ? nombreDe(yo) : "";
    const poner = (reactions: Reaction[] | undefined) =>
      set((s) => ({
        messages: s.messages.map((m) => (m.id === messageId ? { ...m, reactions } : m)),
      }));
    poner(applyReaction(antes, emoji, on, me));
    try {
      await api.post(`/api/v1/task-spaces/${spaceId}/chat/${messageId}/reactions`, { emoji, on }, true);
    } catch (e) {
      poner(antes);
      throw e;
    }
  },

  onReaction: async (spaceId) => {
    if (get().spaceId === spaceId) await get().refrescar();
  },

  markRead: async (spaceId) => {
    await api.post(`/api/v1/task-spaces/${spaceId}/chat/read`, {}, true);
    // Clear the badge locally instead of refetching every space's count for one
    // known change.
    set((s) => {
      if (!s.unreadBySpace[spaceId]) return s;
      const next = { ...s.unreadBySpace };
      delete next[spaceId];
      return { unreadBySpace: next };
    });
  },

  fetchUnread: async () => {
    // Las dos a la vez: la lista de canales pinta el número y la última línea
    // de cada uno, y las dos salen de la misma carga.
    const [res, latest] = await Promise.all([
      api.get<{ data: { spaceId: string; count: number }[] }>("/api/v1/chat/unread"),
      // Un backend anterior no tiene la ruta: la lista sale sin última línea.
      api.get<{ data: ChatLatest[] }>("/api/v1/chat/latest").catch(() => ({ data: [] as ChatLatest[] })),
    ]);
    const map: Record<string, number> = {};
    for (const row of res.data ?? []) map[row.spaceId] = row.count;
    const last: Record<string, ChatLatest> = {};
    for (const row of latest.data ?? []) last[row.spaceId] = row;
    set({ unreadBySpace: map, latestBySpace: last });
  },

  noteLatest: (latest) =>
    set((s) => ({ latestBySpace: { ...s.latestBySpace, [latest.spaceId]: latest } })),

  fetchFollowing: async () => {
    const res = await api.get<{ data: string[] }>("/api/v1/chat/following");
    set({ following: res.data ?? [] });
  },

  // Optimista y luego confirmado: el botón responde en el acto y, si el
  // servidor dice que no, la lista que vuelve manda. Un botón que tarda medio
  // segundo en cambiar de estado se pulsa dos veces.
  setFollowing: async (spaceId, on) => {
    set((s) => ({
      following: on
        ? [...new Set([...s.following, spaceId])]
        : s.following.filter((id) => id !== spaceId),
    }));
    const path = `/api/v1/task-spaces/${spaceId}/chat/follow`;
    try {
      if (on) await api.post(path, {}, true);
      else await api.delete(path, true);
    } finally {
      await useChatStore.getState().fetchFollowing();
    }
  },

  onIncoming: async (spaceId) => {
    const s = get();
    if (s.panelOpen && s.spaceId === spaceId) {
      // You are looking at it, so it is read the moment it lands.
      await s.refrescar();
      await s.markRead(spaceId);
      return;
    }
    set((prev) => ({
      unreadBySpace: {
        ...prev.unreadBySpace,
        [spaceId]: (prev.unreadBySpace[spaceId] ?? 0) + 1,
      },
    }));
  },
}));

// Another person's conversation must not be on screen after a logout.
useAuthStore.subscribe((state, prev) => {
  if (prev.accessToken && !state.accessToken) {
    useChatStore.setState({
      messages: [],
      spaceId: null,
      unreadBySpace: {},
  following: [],
      panelOpen: false,
      hasMore: true,
    });
  }
});
