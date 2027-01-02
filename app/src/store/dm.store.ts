import { create } from "zustand";

import { api } from "@/lib/api";
import { act, inDirect, lookAt, type ThreadState } from "@/lib/core/comms";
import type { Whole } from "@/lib/core/answers";
import type { Reaction } from "@/lib/reactions";
import { useAuthStore } from "@/store/auth.store";
import { paged, type MessageQuote } from "@/store/chat.store";

/**
 * Private conversations: two people, one organization. As the channels, this
 * is what `cac-core` has (`lib/core/comms`), kept apart so that no render can
 * show a private thread under a channel's name.
 */

export interface DMMessage {
  id: string;
  conversationId: string;
  authorUserId: string;
  authorName: string;
  /** `mcp`: lo escribió un agente con el token de esa persona. */
  via?: string;
  body: string;
  createdAt: string;
  updatedAt: string;
  /** Contadas para mí. Un backend anterior a las reacciones no las manda. */
  reactions?: Reaction[];
  /** A qué contesta, si contesta a algo. */
  replyTo?: MessageQuote;
}

export interface DMSummary {
  conversationId: string;
  orgId: string;
  /** The other person. */
  userId: string;
  username: string;
  name?: string;
  unread: number;
  lastMessageAt?: string | null;
  /** Del otro, no tuyo: es la mitad de decidir si escribirle ahora. */
  lastSeenAt?: string | null;
  /** La última línea, recortada, y de quién es: la fila de la lista. */
  lastBody?: string;
  lastAuthorId?: string;
  /** Hasta dónde leyó el otro: lo tuyo de antes de esta hora, leído. */
  otherReadAt?: string | null;
}

interface DMState {
  conversations: DMSummary[];
  /** The open thread, oldest-first — the order it renders in. */
  messages: DMMessage[];
  conversationId: string | null;
  /**
   * De qué organización es la conversación abierta. Un directo es de dos
   * personas **en una org**, y la pantalla sólo lo pinta si es la que se mira.
   */
  conversationOrgId: string | null;
  loading: boolean;
  hasMore: boolean;
  loadingOlder: boolean;

  close: () => void;
  fetchConversations: () => Promise<void>;
  openWith: (orgId: string, userId: string) => Promise<string>;
  /** `orgId` si se sabe; si no, se busca en `conversations`. */
  open: (conversationId: string, orgId?: string) => Promise<void>;
  /** The screen shows the open one, or stops showing it: it stays open. */
  show: (on: boolean) => void;
  fetchOlder: () => Promise<void>;
  post: (conversationId: string, body: string, replyToId?: string) => Promise<void>;
  /**
   * Sube un fichero a la conversación (una captura pegada, un PDF) y devuelve
   * lo que el editor mete en el texto. Sólo lo ven las dos personas.
   */
  uploadAttachment: (conversationId: string, file: File) => Promise<{ url: string; fileName: string }>;
  edit: (conversationId: string, messageId: string, body: string) => Promise<void>;
  withdraw: (conversationId: string, messageId: string) => Promise<void>;
  react: (conversationId: string, messageId: string, emoji: string, on: boolean) => Promise<void>;
}

const nothing = {
  conversations: [], messages: [], conversationId: null, conversationOrgId: null,
  loading: false, hasMore: true, loadingOlder: false,
};

/** How many times the screen has said that it shows none. */
let hidden = 0;

export const useDMStore = create<DMState>((set, get) => ({
  ...nothing,

  fetchConversations: () => act({ do: "reloadDirects" }),

  openWith: async (orgId, userId) => {
    const before = hidden;
    const id = await act<string>({ do: "openDirect", orgId, userId });
    if (hidden === before) await get().open(id, orgId);
    // They left meanwhile: its screen puts it in front when it is back.
    else set({ conversationId: id, conversationOrgId: orgId, messages: [], hasMore: true, loading: true });
    return id;
  },

  // Its screen says it is no longer in front; from any other, nothing moved.
  close: () => set({ conversationId: null, conversationOrgId: null, messages: [] }),

  open: async (conversationId, orgId) => {
    const conversationOrgId =
      orgId ?? get().conversations.find((c) => c.conversationId === conversationId)?.orgId ?? null;
    if (get().conversationId !== conversationId) set({ messages: [], hasMore: true, loading: true });
    set({ conversationId, conversationOrgId });
    try {
      await lookAt({ on: "conversation", conversation: inDirect(conversationId), orgId: conversationOrgId });
    } catch (e) {
      if (get().conversationId === conversationId) set({ loading: false });
      throw e;
    }
  },

  show: (on) => {
    if (!on) hidden += 1;
    const { conversationId, conversationOrgId: orgId } = get();
    const at = on && conversationId
      ? { on: "conversation" as const, conversation: inDirect(conversationId), orgId }
      : { on: "elsewhere" as const };
    void lookAt(at).catch(() => {
      if (on && get().conversationId === conversationId) set({ loading: false });
    });
  },

  fetchOlder: () => act({ do: "olderMessages" }),

  uploadAttachment: async (conversationId, file) => {
    const form = new FormData();
    form.append("file", file);
    const res = await api.postForm<{ data: { url: string; fileName: string } }>(
      `/api/v1/dm/${conversationId}/attachments`,
      form,
    );
    return { url: res.data.url, fileName: res.data.fileName };
  },

  post: (conversationId, body, replyToId) =>
    act({ do: "sendMessage", conversation: inDirect(conversationId), body, replyToId: replyToId ?? null }),
  edit: (conversationId, messageId, body) =>
    act({ do: "editMessage", conversation: inDirect(conversationId), messageId, body }),
  withdraw: (conversationId, messageId) =>
    act({ do: "withdrawMessage", conversation: inDirect(conversationId), messageId }),
  react: (conversationId, messageId, emoji, on) =>
    act({ do: "react", conversation: inDirect(conversationId), messageId, emoji, on }),
}));

export function mirrorDirects(conversations: DMSummary[]): void {
  const { conversationId, conversationOrgId } = useDMStore.getState();
  // One opened by its address before the list was there.
  const owner = conversationOrgId ?? conversations.find((c) => c.conversationId === conversationId)?.orgId ?? null;
  useDMStore.setState({ conversations, conversationOrgId: owner });
}

export function mirrorDirect(thread: Whole<ThreadState>): void {
  const { conversation } = thread;
  const shown = useDMStore.getState();
  if (conversation?.kind !== "direct" || shown.conversationId !== conversation.conversationId) return;
  // Coming back to one after a channel, the core reads it again: what was on
  // screen stays until it arrives.
  if (thread.loading && thread.messages.length === 0 && shown.messages.length > 0) return;
  const messages = thread.messages.map((m): DMMessage => ({
    id: m.id,
    conversationId: conversation.conversationId,
    authorUserId: m.authorUserId,
    authorName: m.authorName,
    via: m.via ?? undefined,
    body: m.body,
    createdAt: m.createdAt,
    updatedAt: m.updatedAt,
    reactions: m.reactions,
    replyTo: m.replyTo ?? undefined,
  }));
  useDMStore.setState({ messages, ...paged(thread) });
}

// Somebody else's private conversation must not survive a logout.
useAuthStore.subscribe((state, prev) => {
  if (prev.accessToken && !state.accessToken) useDMStore.setState(nothing);
});
