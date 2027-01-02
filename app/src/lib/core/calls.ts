import { invoke } from "@tauri-apps/api/core";
import type { CacCore, CallAsk, CallFailure, CallListsState, CoreEvent, VoiceState } from "cac-web";

import { core } from "@/lib/core/bridge";
import { theCore } from "@/lib/core/web";
import { isTauri } from "@/lib/platform";
import { phraseFor } from "@/lib/server-errors";
import { browserEngine } from "@/lib/voice-engine/browser";
import { useAudioPrefs } from "@/store/audio-prefs.store";
import { useConnectionStore } from "@/store/connection.store";

/**
 * What the core tells carries every field: the optional ones of its types are
 * those it forgives when it reads. What is not there comes as `null`.
 */
export type Whole<T> = T extends (infer One)[]
  ? Whole<One>[]
  : T extends object
    ? { [K in keyof T]-?: Whole<T[K]> }
    : T;

/** What there is now, for whoever starts listening late. */
interface CallsView {
  voice: Whole<VoiceState>;
  lists: Whole<CallListsState>;
}

/**
 * The calls of `cac-core`, in both places. One door to ask and two pieces of
 * state to read; what each action does is in `core/src/call_asks.rs`.
 */
interface CallsBridge {
  /** Lends what the page does for a call, where the core has no engine of its own. */
  start(): Promise<void>;
  ask(question: CallAsk): Promise<unknown>;
  view(): Promise<CallsView>;
}

const tauriCalls: CallsBridge = {
  async start() {
    // The webview loaded over a process that was already running, maybe in
    // the middle of a call.
    await this.ask({ ask: "screenOpened" });
  },
  ask: (question) => invoke("calls_ask", { ask: question }),
  view: () => invoke<CallsView>("calls_state"),
};

/**
 * The core of someone who came in with a link. Another one, with nobody's
 * session: whoever has an account and opens an invitation is a guest there.
 * Once there is one it is the one of the page.
 */
let guest: Promise<CacCore> | null = null;

async function guestCore(): Promise<CacCore> {
  const { default: load, CacCore } = await import("cac-web");
  await load();
  const base = import.meta.env.VITE_API_URL ?? "https://cac.guz-studio.dev";
  const mine = CacCore.guest(base || window.location.origin, (event: CoreEvent) => {
    if (event.kind === "voice") tell("voice", event.state as Heard["voice"]);
  });
  lendEngine(mine);
  return mine;
}

function lendEngine(to: CacCore) {
  browserEngine.listen((event) => to.callEvent(event));
  to.setCallEngine(browserEngine);
}

const webCalls: CallsBridge = {
  async start() {
    const member = await theCore();
    // A guest came in while it was loading: the engine of the page is theirs.
    if (!guest) lendEngine(member);
  },
  async ask(question) {
    if (question.ask === "joinAsGuest") {
      guest ??= guestCore();
      // One that did not load is not the one of the page: trying again can.
      guest.catch(() => {
        guest = null;
        void this.start();
      });
      const mine = await guest;
      await mine.askCall({ ask: "setNoiseSuppression", on: useAudioPrefs.getState().noiseSuppression });
    }
    return (await (guest ?? theCore())).askCall(question);
  },
  async view() {
    const from = await (guest ?? theCore());
    return { voice: from.voice(), lists: from.callLists() } as CallsView;
  },
};

const bridge = isTauri ? tauriCalls : webCalls;

// ── What the stores read ─────────────────────────────────────────────────────

type Heard = CallsView;
const mirrors: { [K in keyof Heard]: ((state: Heard[K]) => void)[] } = { voice: [], lists: [] };
const last: Partial<Heard> = {};
let told = 0;

function tell<K extends keyof Heard>(piece: K, state: Heard[K]) {
  told += 1;
  last[piece] = state;
  for (const mirror of mirrors[piece]) mirror(state);
}

/**
 * Keeps a store as a reading of the core. What did not change stays the same
 * object: the state comes whole with every word someone says, and a new list
 * each time would paint the whole room again.
 */
export function mirror<K extends keyof Heard, S extends object>(
  piece: K,
  store: { getState(): S; setState(part: Partial<S>): void },
  read: (state: Heard[K]) => Partial<S>,
) {
  const put = (state: Heard[K]) => {
    const now = store.getState();
    const next = read(state);
    for (const key of Object.keys(next) as (keyof S)[]) next[key] = kept(now[key], next[key] as S[keyof S]);
    store.setState(next);
  };
  mirrors[piece].push(put);
  const known = last[piece];
  if (known) put(known);
}

/** `next`, with every part that is equal to the one before being the one before. */
export function kept<T>(before: unknown, next: T): T {
  if (Object.is(before, next)) return next;
  if (!before || !next || typeof before !== "object" || typeof next !== "object") return next;
  if (Array.isArray(before) !== Array.isArray(next)) return next;
  const old = before as Record<string, unknown>;
  const fresh = next as Record<string, unknown>;
  const keys = Object.keys(fresh);
  let same = keys.length === Object.keys(old).length;
  for (const key of keys) {
    fresh[key] = kept(old[key], fresh[key]);
    if (!(key in old) || !Object.is(fresh[key], old[key])) same = false;
  }
  return same ? (before as T) : next;
}

async function readAgain() {
  const at = told;
  const view = await bridge.view();
  // Something was told meanwhile: that is newer.
  if (at !== told) return;
  tell("voice", view.voice);
  tell("lists", view.lists);
}

// ── Asking ───────────────────────────────────────────────────────────────────

/** Nothing of these says how the connection is: they ask the server nothing, or do not tell. */
const SAYS_NOTHING: ReadonlySet<CallAsk["ask"]> = new Set([
  "joinChannel", "joinMeeting", "joinAsGuest", "leave", "openStage", "closeStage", "toggleMic", "toggleDeaf",
  "toggleCamera", "toggleShare", "pickScreen", "cancelPick", "setNoiseSuppression", "clearError", "clearMoved",
  "ring", "cancelRing", "acceptRing", "declineRing", "watchOccupancy", "unwatchOccupancy", "openChat",
  "clearRecordingNote", "loadCanRecord", "dismissMeetingStart", "screenOpened", "heard", "caughtUp",
]);

/**
 * These cannot arrive the other way round: starting to look and letting go are
 * counted, and a ring that is heard after its cancel rings on its own. None of
 * them waits for the server, so nobody waits long for their turn.
 */
const IN_TURN: ReadonlySet<CallAsk["ask"]> = new Set(["watchOccupancy", "unwatchOccupancy", "openStage", "closeStage", "heard"]);
let turn: Promise<unknown> = Promise.resolve();

function sent(question: CallAsk): Promise<unknown> {
  if (!IN_TURN.has(question.ask)) return bridge.ask(question);
  const answer = turn.then(() => bridge.ask(question));
  turn = answer.catch(() => {});
  return answer;
}

/**
 * Asks something of the calls. When it answers, the stores already say what it
 * did. It throws what the screens know how to show: the phrase, with its
 * `code`. Here the health of the link is noted too, as `lib/api` does for what
 * goes through it.
 */
export async function askCall<T = void>(question: CallAsk): Promise<T> {
  try {
    const answer = await sent(question);
    await readAgain();
    if (!SAYS_NOTHING.has(question.ask)) useConnectionStore.getState().markOk();
    return answer as T;
  } catch (error) {
    if (!isFailure(error)) throw error;
    await readAgain().catch(() => {});
    const { markOk, markFail } = useConnectionStore.getState();
    if (error.code === "network-error") markFail("Can't reach the server");
    else if (error.status >= 500) markFail(`Server error (${error.status})`);
    else if (error.status > 0) markOk();
    const { code, message } = error;
    const phrase = code === "network-error" || code === "session-expired" ? code : phraseFor(code, message);
    throw Object.assign(new Error(phrase), { code });
  }
}

function isFailure(error: unknown): error is CallFailure {
  return typeof (error as CallFailure | null)?.code === "string" && typeof (error as CallFailure).status === "number";
}

/** For what the state itself tells how it went: nobody waits for the answer. */
export function tellCall(question: CallAsk): void {
  void askCall(question).catch(() => {});
}

// ── Starting ─────────────────────────────────────────────────────────────────

export async function connectCallsToCore(): Promise<void> {
  await core.on("voice", (state) => {
    // With a guest in the page, the room is theirs.
    if (!guest) tell("voice", state as Heard["voice"]);
  });
  await core.on("callLists", (state) => tell("lists", state as Heard["lists"]));
  await bridge.start();
  const { noiseSuppression } = useAudioPrefs.getState();
  await askCall({ ask: "setNoiseSuppression", on: noiseSuppression });
}

useAudioPrefs.subscribe((now, before) => {
  if (now.noiseSuppression !== before.noiseSuppression) tellCall({ ask: "setNoiseSuppression", on: now.noiseSuppression });
});

const OF_CALLS = /^(voice\.|call:|meeting:reminder$)/;

/**
 * An event of the server. Where the stream is the core's it heard it first;
 * the desktop has its own, and hands it over.
 */
export function callsHeard(event: string, data: string): void {
  if (!core.stream && OF_CALLS.test(event)) tellCall({ ask: "heard", event, data });
}

/** The stream of the desktop came back after a cut. */
export function callsCaughtUp(): void {
  if (!core.stream) tellCall({ ask: "caughtUp" });
}
