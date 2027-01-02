import type { CallListsState, CoreEvent, MyWorkState, OrgsView, VoiceState } from "cac-web";

/**
 * Stands where the compiled core goes (`vitest.config.ts`). It remembers what
 * it was asked and answers what the test left in `answers`; it decides nothing.
 */
export const asked: [string, ...unknown[]][] = [];
export const answers: Record<string, unknown> = {};
let tell: (event: CoreEvent) => void = () => {};

/** What the core would tell the page. */
export const say = (event: CoreEvent) => tell(event);

/** The same, apart: the core of whoever has an account, and the one of a guest. */
const apart = () => ({ asked: [] as [string, ...unknown[]][], say: (_: CoreEvent) => {} });
export const cores: Record<"member" | "guest", ReturnType<typeof apart>> = { member: apart(), guest: apart() };

export const noWork: MyWorkState = {
  lens: "assigned", scope: null, orgId: null, includeClosed: false, tasks: [],
  loading: false, error: null, loadedKey: null, brief: null,
} as never;
export const noOrgs: OrgsView = { orgs: [], currentOrgId: null, loading: false, error: null, rights: {} };
const noSkills = {
  orgId: null, skills: [], loading: false, error: null, selectedSlug: null, selectedVersion: null,
  detail: null, detailLoading: false, detailError: null,
};
/** Outside any call, as the core says it. */
export const noCall: VoiceState = {
  phase: "Out", space_id: null, meet_id: null, meet_space_id: null, session_id: null, title: null, visitor: false,
  guest_chat: false, org_id: null, space_name: null, stage_open: false, people: [], speaking: [], self_speaking: false,
  muted: {}, latency_ms: null, me: null, mic: true, self_muted: false, listen_only: null, deaf: false, recording: null,
  recording_enabled: false, recording_busy: false, recording_error: null, recording_note: null, recording_seen: null,
  recordings_rev: 0, error: null, outgoing: null, incoming: null, moved: null, meeting_start: null, occupancy: {},
  noise_suppression: true, camera: "Off", camera_paused: false, sharing: "Off", picking: null, cameras: [], screens: [],
  focus: null, faces_out: false, lobbies: [], knocks: [],
  chat: { messages: [], open: false, unread: 0, loaded: false },
};
export const noCallLists: CallListsState = {
  canRecord: {}, recordings: {}, loadingRecordings: [], invites: {}, meetingsOrg: null, meetings: [], loadingMeetings: false, agenda: [],
};

const defaults: Record<string, unknown> = { session: { session: null, accessToken: null }, myWork: noWork, orgs: noOrgs,
  users: { users: [], loading: false, error: null }, invitations: { pending: [], loading: false }, orgSkills: noSkills, askOrg: null,
  voice: noCall, callLists: noCallLists, request: { status: 200, body: "" },
  tree: { spaces: [], general: null, orgId: null, loading: false, docMarks: {}, decided: {} },
  openList: { listId: null, board: null, loading: false },
  task: { taskId: null, detail: null, statuses: [], tags: [], team: [], agents: [], loading: false, crash: "No" },
  activity: { rows: [], hasMore: false, loading: false },
  askTasks: null,
};

export class CacCore {
  static guest(baseUrl: string, onEvent: (event: CoreEvent) => void) {
    asked.push(["guest", baseUrl]);
    return new CacCore(baseUrl, onEvent, "guest");
  }
  constructor(baseUrl: string, onEvent: (event: CoreEvent) => void, whose: keyof typeof cores = "member") {
    asked.push(["new", baseUrl]);
    tell = onEvent;
    const mine = (cores[whose] = { ...apart(), say: onEvent });
    return new Proxy(this, {
      get: (_, method: string) => {
        if (method === "then") return undefined;
        return (...args: unknown[]) => {
          asked.push([method, ...args]);
          mine.asked.push([method, ...args]);
          const answer = method in answers ? answers[method] : defaults[method];
          return typeof answer === "function" ? answer(...args) : answer;
        };
      },
    });
  }
}

export const giveBackTurn = () => void asked.push(["giveBackTurn"]);

export default async function load() {
  if (answers.load instanceof Error) throw answers.load;
}
