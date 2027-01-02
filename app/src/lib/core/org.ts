import i18next from "i18next";

import type * as Raw from "cac-web";
import type { InvitationsState, OrgAsk, OrgSkillsState, UsersState } from "cac-web";

import { failed, isAskError, type Whole } from "@/lib/core/answers";
import { core, type OrgsView } from "@/lib/core/bridge";
import { useConnectionStore } from "@/store/connection.store";

export type GitHubRepo = Whole<Raw.GitHubRepo>;
export type GitHubStatus = Whole<Raw.GitHubStatus>;
export type GitHubUnbound = Whole<Raw.GitHubUnbound>;
export type IncidentDetail = Whole<Raw.IncidentDetail>;
export type IncidentSummary = Whole<Raw.IncidentSummary>;
export type OrgSkillDetail = Whole<Raw.OrgSkillDetail>;
export type OrgSkillSummary = Whole<Raw.OrgSkillSummary>;
export type OrgSkillInput = Whole<Raw.OrgSkillInput>;
export type OrgSkillFile = Whole<Raw.OrgSkillFile>;
export type OrgSkillDecisionCandidate = Whole<Raw.OrgSkillDecisionCandidate>;
export type Passkey = Whole<Raw.Passkey>;
export type SkillsView = Omit<OrgSkillsState, "skills" | "detail"> & { skills: OrgSkillSummary[]; detail: OrgSkillDetail | null };

/** What there is now of each piece, for whoever starts listening late. */
export interface OrgPieces {
  orgs: OrgsView;
  users: UsersState;
  invitations: InvitationsState;
  orgSkills: OrgSkillsState;
}

/** Nothing of these says how the connection is: they ask the server nothing. */
const SAYS_NOTHING: ReadonlySet<OrgAsk["ask"]> = new Set(["rememberedOrg", "reloadMembership", "skillSlug", "spaceCards"]);

let choosing = 0;
let chosen: Promise<unknown> = Promise.resolve();

/** Whether the core has yet to hear which organization is being looked at. */
export const isChoosing = () => choosing > 0;

/**
 * Tells the core which organization is being looked at. They are told in
 * order, and before anything asked after: on the desktop two questions may
 * otherwise reach it crossed.
 */
export function lookAtOrg(orgId: string) {
  choosing += 1;
  const tell = () => core.org.lookAt(orgId).catch(() => {});
  chosen = (choosing === 1 ? tell() : chosen.then(tell)).finally(() => {
    choosing -= 1;
  });
}

/**
 * Asks the core for something of the organizations or of the account, and
 * throws what the screens already know how to show: the phrase of the
 * catalogue, with its `code`.
 *
 * Also where the health of the link is noted, as `lib/api` does for the rest:
 * these calls do not pass through there.
 */
export async function askOrg<T = void>(question: OrgAsk): Promise<T> {
  try {
    await chosen;
    const answer = await core.org.ask(question);
    if (!SAYS_NOTHING.has(question.ask)) useConnectionStore.getState().markOk();
    return answer as T;
  } catch (error) {
    if (!isAskError(error)) throw error;
    // What the core refuses by itself names its phrase.
    throw error.code.startsWith("org:") ? failed(error, i18next.t(error.code as never)) : failed(error);
  }
}
