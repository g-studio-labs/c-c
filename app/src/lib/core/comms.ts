import type {
  CommsAction,
  CommsEvent,
  CommsPlace,
  Conversation,
  InboxState,
  ThreadState,
  WallState,
  CommsView,
  AnnouncementView,
} from "cac-web";

import { apiError } from "@/lib/api-error";
import { useConnectionStore } from "@/store/connection.store";

import { core, isSessionExpired } from "./bridge";

/**
 * Communication, the bell and «Por atender» live in `cac-core`: what can be
 * asked for is `CommsAction` (`core/src/comms_page.rs`), and each piece of
 * state comes back whole when it changes. The stores are its mirror.
 */
export type { AnnouncementView, CommsView, Conversation, InboxState, ThreadState, WallState };

/**
 * The core writes every field of what it holds. The generated types call
 * optional whatever it can do without when it reads it from the server.
 */
export type Whole<T> = T extends (infer U)[] ? Whole<U>[] : T extends object ? { [K in keyof T]-?: Whole<Exclude<T[K], undefined>> } : T;

type Pieces = { [E in CommsEvent as E["piece"]]: Whole<E["state"]> };

const listeners = new Map<keyof Pieces, (state: never) => void>();

/** One listener for each piece: its store. */
export function onComms<K extends keyof Pieces>(piece: K, heard: (state: Pieces[K]) => void): void {
  listeners.set(piece, heard as (state: never) => void);
}

/** Called once by the start of the app, with the core up. */
export async function connectCommsToCore(): Promise<void> {
  await core.on("comms", (event) => listeners.get(event.piece)?.(event.state as never));
  await act({ do: "paint" });
}

/** Asks the core. What fails reads as it does anywhere else in the app. */
export async function act<T = void>(action: CommsAction): Promise<T> {
  try {
    return (await core.comms(action)) as T;
  } catch (e) {
    if (isSessionExpired(e)) throw new Error("session-expired");
    const { code = "", status = 0, message = String(e) } = (e ?? {}) as { code?: string; status?: number; message?: string };
    if (code === "network-error") {
      useConnectionStore.getState().markFail("Can't reach the server");
      throw new Error("network-error");
    }
    if (status >= 500) useConnectionStore.getState().markFail(`Server error (${status})`);
    throw apiError(code, message);
  }
}

let asked: { at: CommsPlace; sent: boolean; told: Promise<void> } | null = null;

/**
 * Says what is in front. A screen that leaves and the one that takes its
 * place speak in the same breath, and only the last one counts. Whoever says
 * again what is still on its way waits for that one, and hears why it failed.
 */
export function lookAt(at: CommsPlace): Promise<void> {
  if (asked && (!asked.sent || JSON.stringify(asked.at) === JSON.stringify(at))) {
    asked.at = at;
    return asked.told;
  }
  const next = { at, sent: false, told: Promise.resolve() };
  next.told = Promise.resolve()
    .then(() => {
      next.sent = true;
      return act({ do: "look", at: next.at });
    })
    .finally(() => {
      if (asked === next) asked = null;
    });
  asked = next;
  return next.told;
}

export const inChannel = (spaceId: string): Conversation => ({ kind: "channel", spaceId });
export const inDirect = (conversationId: string): Conversation => ({ kind: "direct", conversationId });

/** An event heard by a stream that is not the core's: the desktop's. */
let hearing: Promise<unknown> = Promise.resolve();
export function commsHeard(event: string, data: string): void {
  if (core.stream) return;
  hearing = hearing.then(() => act({ do: "heard", event, data })).catch(() => {});
}
