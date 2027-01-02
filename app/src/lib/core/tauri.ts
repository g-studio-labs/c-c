import type { LibraryAnswer, LibraryChange } from "cac-web";

import type { CoreBridge, CoreStates, Reply, SessionView, WorkState } from "./bridge";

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
    forget: (taskId) => call("mywork_forget", { taskId }),
    setDueLocal: (taskId, dueAt) => call("mywork_set_due_local", { taskId, dueAt }),
    taskEvent: (taskId, isNew) => call("mywork_task_event", { taskId, new: isNew }),
  },

  library: {
    ask: (ask) => call<LibraryAnswer>("library_ask", { ask }),
    state: () => call<LibraryChange[]>("library_state"),
    repoDocsChanged: async (spaceId, repoId) =>
      void (await call<LibraryAnswer>("library_ask", { ask: { ask: "repoDocsChanged", spaceId, repoId } })),
    adoptsNotes: true,
  },
};
