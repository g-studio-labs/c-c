import type { ChatLinkItem, ChatMediaItem } from "cac-web";
import { create } from "zustand";

import { act, inChannel, lookAt, type ThreadState } from "@/lib/core/comms";
import type { Whole } from "@/lib/core/answers";
import type { Reaction } from "@/lib/reactions";
import { useAuthStore } from "@/store/auth.store";
import { useOrgsStore } from "@/store/orgs.store";

export type { ChatLinkItem, ChatMediaItem };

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
  kind?: string;
  body: string;
  createdAt: string;
}

/**
 * The channels, as `cac-core` has them (`lib/core/comms`): this is what the
 * screens read, and each action only tells the core what is wanted.
 *
 * `messages` is the thread of `spaceId` and nobody else's: the core has one
 * thread at a time, and the private ones are in `dm.store`.
 */
interface ChatState {
  messages: ChatMessage[];
  /** The channel on screen, if any. */
  spaceId: string | null;
  /** How many times one was opened: who opened the last one may close it. */
  opens: number;
  loading: boolean;
  loadingOlder: boolean;
  hasMore: boolean;
  unreadBySpace: Record<string, number>;
  latestBySpace: Record<string, ChatLatest>;
  /** Los canales de los que también se avisa lo corriente, no sólo lo que te nombra. */
  following: string[];

  open: (spaceId: string) => Promise<void>;
  close: () => void;
  fetchOlder: () => Promise<void>;
  post: (spaceId: string, body: string, replyToId?: string) => Promise<void>;
  edit: (spaceId: string, messageId: string, body: string) => Promise<void>;
  withdraw: (spaceId: string, messageId: string) => Promise<void>;
  react: (spaceId: string, messageId: string, emoji: string, on: boolean) => Promise<void>;
  setFollowing: (spaceId: string, on: boolean) => Promise<void>;
}

const nothing = {
  messages: [], spaceId: null, loading: false, loadingOlder: false, hasMore: true,
  unreadBySpace: {}, latestBySpace: {}, following: [],
};

export const useChatStore = create<ChatState>((set, get) => ({
  ...nothing,
  opens: 0,

  open: async (spaceId) => {
    set({ opens: get().opens + 1 });
    if (get().spaceId !== spaceId) set({ spaceId, messages: [], hasMore: true, loading: true });
    try {
      await lookAt({ on: "conversation", conversation: inChannel(spaceId), orgId: useOrgsStore.getState().currentOrgId });
    } catch (e) {
      if (get().spaceId === spaceId) set({ loading: false });
      throw e;
    }
  },

  close: () => {
    set({ spaceId: null, messages: [] });
    void lookAt({ on: "elsewhere" }).catch(() => {});
  },

  fetchOlder: () => act({ do: "olderMessages" }),
  post: (spaceId, body, replyToId) =>
    act({ do: "sendMessage", conversation: inChannel(spaceId), body, replyToId: replyToId ?? null }),
  edit: (spaceId, messageId, body) => act({ do: "editMessage", conversation: inChannel(spaceId), messageId, body }),
  withdraw: (spaceId, messageId) => act({ do: "withdrawMessage", conversation: inChannel(spaceId), messageId }),
  react: (spaceId, messageId, emoji, on) =>
    act({ do: "react", conversation: inChannel(spaceId), messageId, emoji, on }),
  setFollowing: (spaceId, on) => act({ do: "setFollowing", spaceId, on }),
}));

/** What both kinds of thread share. */
export function paged(thread: Whole<ThreadState>) {
  return { loading: thread.loading, loadingOlder: thread.loadingOlder, hasMore: thread.hasMore };
}

export function mirrorChannel(thread: Whole<ThreadState>): void {
  const { conversation } = thread;
  if (conversation?.kind !== "channel" || useChatStore.getState().spaceId !== conversation.spaceId) return;
  const messages = thread.messages.map((m): ChatMessage => ({
    id: m.id,
    spaceId: conversation.spaceId,
    authorUserId: m.authorUserId,
    authorName: m.authorName,
    agent: m.agentName ? { name: m.agentName } : undefined,
    via: m.via ?? undefined,
    kind: m.system ? "system" : "user",
    body: m.body,
    createdAt: m.createdAt,
    updatedAt: m.updatedAt,
    reactions: m.reactions,
    replyTo: m.replyTo ?? undefined,
  }));
  useChatStore.setState({ messages, ...paged(thread) });
}

export function mirrorChannelLists(lists: {
  unread: { spaceId: string; count: number }[] | null;
  latest: ChatLatest[] | null;
  following: string[] | null;
}): void {
  const { unread, latest, following } = lists;
  // `null` is «not known yet»: what there was stays.
  useChatStore.setState({
    ...(unread && { unreadBySpace: Object.fromEntries(unread.map((row) => [row.spaceId, row.count])) }),
    ...(latest && { latestBySpace: Object.fromEntries(latest.map((row) => [row.spaceId, row])) }),
    ...(following && { following }),
  });
}

// Another person's conversation must not be on screen after a logout.
useAuthStore.subscribe((state, prev) => {
  if (prev.accessToken && !state.accessToken) useChatStore.setState(nothing);
});
