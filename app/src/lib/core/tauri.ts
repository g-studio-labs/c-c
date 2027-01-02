import type { LibraryAnswer, LibraryChange } from "cac-web";

import type { CoreBridge, CoreStates, Reply, SessionView, WorkState } from "./bridge";
import type { TasksView } from "./tasks";
import type { OrgPieces } from "./org";

/** The commands of `app/src-tauri/src/core_bridge.rs`. */
async function call<T = void>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return args ? invoke<T>(command, args) : invoke<T>(command);
}

let base = "";

const EVENTS: Partial<Record<keyof CoreStates, string>> = {
  session: "core://session",
  myWork: "core://mywork",
  library: "core://library",
  tree: "core://tree",
  openList: "core://open-list",
  task: "core://task",
  activity: "core://activity",
  comms: "core://comms",
  voice: "core://voice",
  callLists: "core://calls",
  orgs: "core://orgs",
  users: "core://users",
  invitations: "core://invitations",
  orgSkills: "core://org-skills",
};

/** One behind another: the commands do not promise the order they arrive in. */
let telling: Promise<unknown> = Promise.resolve();
const tellNext = (command: string, args?: Record<string, unknown>) => {
  telling = telling.then(() => call(command, args)).catch(() => {});
};

export const tauriBridge: CoreBridge = {
  init(baseUrl) {
    base = baseUrl;
    return call("core_init", { baseUrl });
  },

  async on(piece, heard) {
    const name = EVENTS[piece];
    if (!name) return;
    const { listen } = await import("@tauri-apps/api/event");
    await listen<never>(name, (event) => heard(event.payload));
  },

  session: () => call<SessionView>("core_session"),
  signIn: (session, accessToken, refreshToken) => call("core_sign_in", { session, accessToken, refreshToken }),
  updateSession: (session) => call("core_update_session", { session }),
  async me(accessToken) {
    const headers = [["Authorization", `Bearer ${accessToken}`]];
    const req = { method: "GET", url: `${base}/api/v1/auth/me`, headers, body: null, timeoutMs: 12_000 };
    const reply = await call<Reply>("api_request", { req });
    return reply.status < 400 ? (JSON.parse(reply.body)?.data ?? null) : null;
  },
  refresh: () => call<string | null>("core_refresh"),
  logout: () => call("core_logout"),
  adoptSession: (session, accessToken, refreshToken) =>
    call("core_adopt_session", { session, accessToken, refreshToken }),

  request: (method, path, body, auth) => call<Reply>("core_request", { method, path, body: body ?? null, auth }),

  myWork: {
    state: () => call<WorkState>("mywork_state"),
    load: (orgId) => call("mywork_load", { orgId }),
    ensureLoaded: (orgId) => call("mywork_ensure_loaded", { orgId }),
    setLens: (lens) => call("mywork_set_lens", { lens }),
    setIncludeClosed: (on) => call("mywork_set_include_closed", { on }),
    setScope: (scope) => call("mywork_set_scope", { scope }),
    setWatching: (taskId, on) => call("mywork_set_watching", { taskId, on }),
  },

  // `app/src-tauri/src/tasks_bridge.rs`.
  tasks: {
    ask: (question) => call<unknown>("tasks_ask", { ask: question }),
    state: () => call<TasksView>("tasks_state"),
  },

  library: {
    ask: (ask) => call<LibraryAnswer>("library_ask", { ask }),
    state: () => call<LibraryChange[]>("library_state"),
    adoptsNotes: true,
  },

  comms: (action) => call<unknown>("comms", { action }),

  relay: {
    heard: (event, data) => tellNext("core_heard", { event, data }),
    caughtUp: () => tellNext("core_caught_up"),
  },

  // `app/src-tauri/src/org_bridge.rs`.
  org: {
    ask: (question) => call<unknown>("org_ask", { ask: question }),
    state: () => call<OrgPieces>("org_state"),
    lookAt: (orgId) => call("org_ask", { ask: { ask: "lookAtOrg", orgId } }),
  },
};
