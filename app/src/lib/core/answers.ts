import type { AskError } from "cac-web";

import { phraseFor } from "@/lib/server-errors";
import { useConnectionStore } from "@/store/connection.store";

/** What the modules of the core share when they answer (`AskError`, in `core/src/task_asks.rs`). */

/**
 * As the core answers it. Its types mark as optional what a server may leave
 * out; the core fills it before answering, so here it is always there, `null`
 * when there is nothing.
 */
export type Whole<T> = T extends (infer One)[] ? Whole<One>[] : T extends object ? { [K in keyof T]-?: Whole<Exclude<T[K], undefined>> } : T;

export function isAskError(error: unknown): error is AskError {
  return typeof (error as AskError | null)?.code === "string" && typeof (error as AskError).status === "number";
}

/** How a failure reads: these two are told by who shows them, by their code. */
export function phraseOf({ code, message }: Pick<AskError, "code" | "message">): string {
  return code === "network-error" || code === "session-expired" ? code : phraseFor(code, message);
}

/**
 * Notes what a failure says of the health of the link, as `lib/api` does for
 * what goes through it. A status of 0 that is not the network's is a no of the
 * core itself: it says nothing of the link.
 */
export function noteFailure({ code, status }: Pick<AskError, "code" | "status">): void {
  const { markOk, markFail } = useConnectionStore.getState();
  if (code === "network-error") markFail("Can't reach the server");
  else if (status >= 500) markFail(`Server error (${status})`);
  else if (status > 0) markOk();
}

/** What the screens know how to show: the phrase of the catalogue, with its `code`. */
export function failed(error: AskError, phrase = phraseOf(error)): Error & { code: string } {
  noteFailure(error);
  return Object.assign(new Error(phrase), { code: error.code });
}

/** `next`, with every part that is equal to the one before being the one before. */
export function keepEqual<T>(before: unknown, next: T): T {
  if (Object.is(before, next)) return next;
  if (!before || !next || typeof before !== "object" || typeof next !== "object") return next;
  if (Array.isArray(before) !== Array.isArray(next)) return next;
  const old = before as Record<string, unknown>;
  const fresh = next as Record<string, unknown>;
  const keys = Object.keys(fresh);
  let same = keys.length === Object.keys(old).length;
  for (const key of keys) {
    fresh[key] = keepEqual(old[key], fresh[key]);
    if (!(key in old) || !Object.is(fresh[key], old[key])) same = false;
  }
  return same ? (before as T) : next;
}
