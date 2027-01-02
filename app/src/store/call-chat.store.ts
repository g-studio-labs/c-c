import { create } from "zustand";
import type { CallMessage as CoreMessage } from "cac-web";

import { askCall, mirror, tellCall } from "@/lib/core/calls";
import type { Whole } from "@/lib/core/answers";

/**
 * El chat de la llamada en la que estás, como lo lleva el core
 * (`core/src/call_chat.rs`): el de un miembro por la llamada guardada, el de
 * un invitado con su enlace y su pase. La pantalla no nota la diferencia.
 */
export type CallMessage = Whole<CoreMessage>;

interface CallChatState {
  messages: CallMessage[];
  loading: boolean;
  /** El panel se ve: se pide, y lo que llega deja de contar como nuevo. */
  setOpen: (open: boolean) => void;
  post: (body: string) => Promise<void>;
  withdraw: (messageId: string) => Promise<void>;
  /** Al momento, y vuelta atrás si el servidor dice que no. Sólo miembros. */
  react: (messageId: string, emoji: string, on: boolean) => Promise<void>;
}

export const useCallChat = create<CallChatState>(() => ({
  messages: [],
  loading: false,
  setOpen: (open) => tellCall({ ask: "openChat", open }),
  post: (body) => askCall({ ask: "sendChat", body }),
  withdraw: (messageId) => askCall({ ask: "withdrawChat", messageId }),
  react: (messageId, emoji, on) => askCall({ ask: "reactChat", messageId, emoji, on }),
}));

mirror("voice", useCallChat, ({ chat }) => ({ messages: chat.messages, loading: chat.open && !chat.loaded }));

/** Lo que se dijo en una llamada, también en una que ya acabó: el resumen del canal. */
export const fetchCallMessages = (sessionId: string) => askCall<CallMessage[]>({ ask: "messages", sessionId });
