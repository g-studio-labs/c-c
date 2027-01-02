import type { LibraryAnswer, LibraryAsk, LibraryChange, LibraryError } from "cac-web";

import { serverError } from "@/lib/api";
import { phraseFor } from "@/lib/server-errors";
import { useAuthStore } from "@/store/auth.store";
import { useConnectionStore } from "@/store/connection.store";

import { core } from "./bridge";

/**
 * Documents and notes live in the core (`core/src/library`), on the desktop and
 * in a browser: it asks, keeps, and undoes what the server refuses. The stores
 * are its mirror. What stays here is what only a screen knows.
 */
type Part = LibraryChange["part"];
type StateOf<P extends Part> = Extract<LibraryChange, { part: P }>["state"];

const screens = new Map<Part, (state: never) => void>();
const newest = new Map<Part, LibraryChange>();

/** Who paints a piece: one store each. */
export function paintPart<P extends Part>(part: P, paint: (state: StateOf<P>) => void): void {
  screens.set(part, paint);
  const known = newest.get(part);
  if (known) paint(known.state as StateOf<P>);
}

/** Each piece comes whole, and by two ways: an older one is not painted over. */
function heard(change: LibraryChange): void {
  const before = newest.get(change.part);
  if (before && before.state.revision >= change.state.revision) return;
  const state = before ? keepEqual(before.state, change.state) : change.state;
  newest.set(change.part, { ...change, state } as LibraryChange);
  screens.get(change.part)?.(state as never);
}

/**
 * What did not change stays the same object, so that saving a title does not
 * paint again every row nor run again every effect of the page being read.
 */
function keepEqual<T>(before: T, now: T): T {
  if (Object.is(before, now) || typeof before !== "object" || typeof now !== "object" || !before || !now) return now;
  if (Array.isArray(before) !== Array.isArray(now)) return now;
  const [old, next] = [before as Record<string, unknown>, now as Record<string, unknown>];
  const keys = Object.keys(next);
  let same = keys.length === Object.keys(old).length;
  for (const key of keys) {
    next[key] = keepEqual(old[key], next[key]);
    same &&= key in old && Object.is(old[key], next[key]);
  }
  return same ? before : now;
}

let lastTurn = 0;

/**
 * The number of something that changes what is being looked at. The screen
 * shows it without waiting, and a state from before it does not take it back.
 * From the clock, because on the desktop the core outlives the page.
 */
export function nextTurn(): number {
  lastTurn = Math.max(lastTurn + 1, Date.now());
  return lastTurn;
}

/** A core with nothing asked of it yet, or with someone who just came in, is at 0. */
export const isStale = (state: { turn: number }, turn: number) => state.turn !== 0 && state.turn < turn;

/** The phrase of an error, as `api.ts` says it. */
export function phraseOf({ code, status, message }: LibraryError): string {
  return status === 0 || code === "session-expired" ? code : phraseFor(code, message);
}

/**
 * Asks, and gives back what came of it. It throws what `api` would, and once
 * the state it left is already painted.
 */
export async function askLibrary<T = void>(ask: LibraryAsk): Promise<T> {
  let answer: LibraryAnswer;
  try {
    answer = await core.library.ask(ask);
  } catch {
    throw new Error("network-error");
  }
  const connection = useConnectionStore.getState();
  if (answer.reached === 0) connection.markFail("Can't reach the server");
  else if (answer.reached !== null && answer.reached >= 500) connection.markFail(`Server error (${answer.reached})`);
  else if (answer.reached !== null) connection.markOk();
  answer.state.forEach(heard);
  const { error } = answer;
  if (!error) return answer.value as T;
  if (error.status === 0 || error.code === "session-expired") throw new Error(error.code);
  throw serverError(error.code, error.message);
}

const OLD_NOTES = "cac-notes";

function oldNotes(raw: string): unknown {
  try {
    const { state, version } = JSON.parse(raw);
    // The note open before that version lacks fields that the screen reads.
    return version >= 2 ? state : { ...state, detail: null };
  } catch {
    return {};
  }
}

/**
 * Until the notes were the core's, the desktop kept them here, of whoever is
 * in. They go away only once the core says it has them.
 */
async function giveOldNotes(): Promise<void> {
  const old = localStorage.getItem(OLD_NOTES);
  if (!old || !useAuthStore.getState().session) return;
  const { error, state } = await core.library.ask({ ask: "adoptNotes", record: oldNotes(old) });
  state.forEach(heard);
  if (!error) localStorage.removeItem(OLD_NOTES);
}

export async function connectLibraryToCore(): Promise<void> {
  await core.on("library", heard);
  if (core.library.adoptsNotes) {
    let given = giveOldNotes().catch(() => {});
    // With nobody in, as soon as someone comes in. The store knows of them a
    // moment before the core does, so a refusal is not the end of it.
    useAuthStore.subscribe(() => void (given = given.then(giveOldNotes).catch(() => {})));
    await given;
  }
  (await core.library.state()).forEach(heard);
}
