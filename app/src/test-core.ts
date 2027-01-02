import type { CoreEvent, MyWorkState, OrgsState } from "cac-web";

/**
 * Stands where the compiled core goes (`vitest.config.ts`). It remembers what
 * it was asked and answers what the test left in `answers`; it decides nothing.
 */
export const asked: [string, ...unknown[]][] = [];
export const answers: Record<string, unknown> = {};
let tell: (event: CoreEvent) => void = () => {};

/** What the core would tell the page. */
export const say = (event: CoreEvent) => tell(event);

export const noWork: MyWorkState = {
  lens: "assigned", scope: null, orgId: null, includeClosed: false, tasks: [],
  loading: false, error: null, loadedKey: null, brief: null,
} as never;
export const noOrgs: OrgsState = { orgs: [], currentOrgId: null, loading: false, error: null };

const defaults: Record<string, unknown> = { session: { session: null, accessToken: null }, myWork: noWork, orgs: noOrgs, request: { status: 200, body: "" },
  tree: { spaces: [], general: null, orgId: null, loading: false, docMarks: {}, decided: {} },
  openList: { listId: null, board: null, loading: false },
  task: { taskId: null, detail: null, statuses: [], tags: [], team: [], agents: [], loading: false, crash: "No" },
  activity: { rows: [], hasMore: false, loading: false },
  askTasks: null,
};

export class CacCore {
  constructor(baseUrl: string, onEvent: (event: CoreEvent) => void) {
    asked.push(["new", baseUrl]);
    tell = onEvent;
    return new Proxy(this, {
      get: (_, method: string) => {
        if (method === "then") return undefined;
        return (...args: unknown[]) => {
          asked.push([method, ...args]);
          const answer = method in answers ? answers[method] : defaults[method];
          return typeof answer === "function" ? answer(...args) : answer;
        };
      },
    });
  }
}

export default async function load() {
  if (answers.load instanceof Error) throw answers.load;
}
