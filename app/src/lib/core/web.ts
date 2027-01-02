import type { CacCore, CoreEvent } from "cac-web";

import { watchForBreakage } from "./broken";
import type { CoreBridge, CoreStates, OrgsView, Reply, SessionView, WorkState } from "./bridge";

/** `wasm/`: compiled by `wasm/build.sh`, one for the whole page. */
let core: CacCore | null = null;
let arrived!: (up: CacCore) => void;
const up = new Promise<CacCore>((resolve) => (arrived = resolve));

/** The core itself, once it is up: for the pieces that live in their own file. */
export const theCore = () => up;

const heard = new Map<string, (state: never) => void>();

const REQUEST_TIMEOUT_MS = 12_000;
const BASE_URL = import.meta.env.VITE_API_URL ?? "https://cac.guz-studio.dev";

/**
 * A call with nobody's session on it. It does not go through the core: the
 * public pages (a shared page, the link of a mail) are made of these, and they
 * have to work without waiting for it, and where it does not load.
 */
async function plain(method: string, path: string, body: string | undefined, retry = true): Promise<Reply> {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), REQUEST_TIMEOUT_MS);
  try {
    const headers = { "Content-Type": "application/json" };
    const res = await fetch(`${BASE_URL}${path}`, { method, headers, body, signal: ctrl.signal });
    return { status: res.status, body: await res.text() };
  } catch (error) {
    if (retry) return plain(method, path, body, false);
    throw error;
  } finally {
    clearTimeout(timer);
  }
}

export const webBridge: CoreBridge = {
  async init(url) {
    if (core) return;
    const { default: load, CacCore, giveBackTurn } = await import("cac-web");
    await load();
    watchForBreakage(giveBackTurn);
    core = new CacCore(url || window.location.origin, (event: CoreEvent) =>
      heard.get(event.kind)?.(event.state as never),
    );
    arrived(core);
  },

  async on<K extends keyof CoreStates>(piece: K, listener: (state: CoreStates[K]) => void) {
    heard.set(piece, listener);
  },

  session: async () => (await up).session() as SessionView,
  signIn: async (session, accessToken, refreshToken) => (await up).signIn(session, accessToken, refreshToken),
  updateSession: async (session) => (await up).updateSession(session),
  me: async () => (await up).me(),
  refresh: async (refused) => (refused && (await (await up).refresh(refused))) || null,
  logout: async () => (await up).logout(),

  request: async (method, path, body, auth) =>
    auth ? (await up).request(method, path, body, true) : plain(method, path, body),

  myWork: {
    state: async () => (await up).myWork() as unknown as WorkState,
    load: async (orgId) => (await up).loadMyWork(orgId ?? undefined),
    ensureLoaded: async (orgId) => (await up).ensureMyWork(orgId ?? undefined),
    setLens: async (lens) => (await up).setMyWorkLens(lens),
    setIncludeClosed: async (on) => (await up).setMyWorkIncludeClosed(on),
    setScope: async (scope) => (await up).setMyWorkScope(scope),
    setWatching: async (taskId, on) => (await up).setWatching(taskId, on),
  },

  tasks: {
    ask: async (question) => (await up).askTasks(question),
    state: async () => {
      const core = await up;
      return { tree: core.tree(), openList: core.openList(), task: core.task(), activity: core.activity() };
    },
  },

  library: {
    ask: async (ask) => {
      const asked = (await up).libraryAsk.bind(await up);
      // Two tabs hear at once that the network is back: what is waiting is
      // sent by one of them, or the other would clash with it.
      if (ask.ask !== "drainNotes" || !navigator.locks) return asked(ask);
      return navigator.locks.request("cac-notes-drain", () => asked(ask));
    },
    state: async () => (await up).library(),
    adoptsNotes: false,
  },

  comms: async (action) => (await up).comms(action),

  org: {
    ask: async (question) => (await up).askOrg(question),
    state: async () => {
      const core = await up;
      return { orgs: core.orgs() as OrgsView, users: core.users(), invitations: core.invitations(), orgSkills: core.orgSkills() };
    },
    lookAt: async (orgId) => void core?.setCurrentOrg(orgId),
  },

  stream: {
    start: () => core?.startStream(),
    stop: () => core?.stopStream(),
  },
};
