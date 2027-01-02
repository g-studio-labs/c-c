import { create } from "zustand";

import { core, type OrgsView } from "@/lib/core/bridge";
import { askOrg, isChoosing, lookAtOrg } from "@/lib/core/org";
import { isTauri } from "@/lib/platform";
import type {
  Organization,
  CreateOrganizationPayload,
  OrgMember,
  OrgRole,
  AddMemberPayload,
  Invitation,
  CreateInvitationPayload,
  CreateAccountPayload,
  CreateAccountResponse,
} from "@/types/organization";

/** What may be changed of an organization: what is not named stays as it is. */
export interface OrgPatch {
  name?: string;
  domain?: string;
  defaultInviteRole?: OrgRole;
  clientsSeeOnlyTheirSpace?: boolean;
  guestsCanUseDevTools?: boolean;
  doneNeedsSubtasksDone?: boolean;
  timezone?: string;
}

/**
 * The organizations of whoever is in, and which one is being looked at: a copy
 * of what the core says, in the web and on the desktop. Every change goes
 * through it and comes back by `mirror`.
 */
interface OrgsStore {
  orgs: Organization[];
  currentOrgId: string | null;
  loading: boolean;
  /** What whoever is in may do in each, by its id. */
  rights: OrgsView["rights"];

  fetchOrgs: () => Promise<void>;
  setCurrentOrg: (id: string) => void;
  createOrg: (payload: CreateOrganizationPayload) => Promise<Organization>;
  updateOrg: (id: string, patch: OrgPatch) => Promise<void>;
  deleteOrg: (id: string) => Promise<void>;
  currentOrg: () => Organization | null;
  reset: () => void;

  listMembers: (orgId: string) => Promise<OrgMember[]>;
  /** The members, and what was sent if whoever asks may see it. */
  roster: (orgId: string) => Promise<{ members: OrgMember[]; invitations: Invitation[] }>;
  /** Somebody who is not of your people has to accept: they are invited instead. */
  addOrInvite: (orgId: string, payload: AddMemberPayload) => Promise<"added" | "invited">;
  updateMemberRole: (orgId: string, userId: string, role: OrgRole) => Promise<void>;
  removeMember: (orgId: string, userId: string) => Promise<void>;

  listOrgInvitations: (orgId: string) => Promise<Invitation[]>;
  createInvitation: (orgId: string, payload: CreateInvitationPayload) => Promise<void>;
  revokeInvitation: (orgId: string, invitationId: string) => Promise<void>;
  /** They are accepted in the app, not by mail: what this gives back is time. */
  resendInvitation: (orgId: string, invitationId: string) => Promise<void>;
  /** By mail: a new account, or an invitation if it had one. */
  createAccount: (orgId: string, payload: CreateAccountPayload) => Promise<CreateAccountResponse>;
  /** Another welcome link for who did not finish signing up. */
  resendAccountLink: (orgId: string, userId: string) => Promise<CreateAccountResponse>;
}

function mirror({ orgs, currentOrgId, loading, rights }: OrgsView) {
  // Choosing one paints at once; what the core tells until it hears it still
  // names the one of before.
  useOrgsStore.setState(isChoosing() ? { orgs, loading, rights } : { orgs, currentOrgId, loading, rights });
}

const LEGACY_KEY = "cac-orgs";

/** The one the desktop was looking at, from when it was kept here. */
async function handOverRemembered(): Promise<void> {
  const raw = localStorage.getItem(LEGACY_KEY);
  if (!raw) return;
  localStorage.removeItem(LEGACY_KEY);
  let orgId: unknown;
  try {
    orgId = JSON.parse(raw)?.state?.currentOrgId;
  } catch {
    return;
  }
  if (typeof orgId === "string" && orgId) await askOrg({ ask: "rememberedOrg", orgId });
}

/** Called by the start, with the core already up. */
export async function connectOrgsToCore(): Promise<void> {
  await core.on("orgs", mirror);
  // In a browser that record is the core's own.
  if (isTauri) await handOverRemembered().catch(() => {});
  mirror((await core.org.state()).orgs);
}

export const useOrgsStore = create<OrgsStore>()((set, get) => ({
  orgs: [],
  currentOrgId: null,
  loading: false,
  rights: {},

  fetchOrgs: () => askOrg({ ask: "loadOrgs" }),

  setCurrentOrg: (id) => {
    lookAtOrg(id);
    set({ currentOrgId: id });
  },

  createOrg: ({ name }) => askOrg<Organization>({ ask: "createOrg", name }),
  updateOrg: (orgId, patch) => askOrg({ ask: "saveOrg", orgId, patch }),
  deleteOrg: (orgId) => askOrg({ ask: "deleteOrg", orgId }),

  currentOrg: () => {
    const { orgs, currentOrgId } = get();
    return orgs.find((o) => o.id === currentOrgId) ?? null;
  },

  reset: () => set({ orgs: [], currentOrgId: null, loading: false, rights: {} }),

  listMembers: (orgId) => askOrg({ ask: "members", orgId }),
  roster: (orgId) => askOrg({ ask: "roster", orgId }),
  addOrInvite: (orgId, payload) => askOrg({ ask: "addOrInvite", orgId, ...payload }),
  updateMemberRole: (orgId, userId, role) => askOrg({ ask: "setMemberRole", orgId, userId, role }),
  removeMember: (orgId, userId) => askOrg({ ask: "removeMember", orgId, userId }),

  listOrgInvitations: (orgId) => askOrg({ ask: "sentInvitations", orgId }),
  createInvitation: (orgId, payload) => askOrg({ ask: "invite", orgId, ...payload }),
  revokeInvitation: (orgId, invitationId) => askOrg({ ask: "revokeInvitation", orgId, invitationId }),
  resendInvitation: (orgId, invitationId) => askOrg({ ask: "resendInvitation", orgId, invitationId }),
  createAccount: (orgId, payload) => askOrg({ ask: "createAccount", orgId, ...payload }),
  resendAccountLink: (orgId, userId) => askOrg({ ask: "resendAccountLink", orgId, userId }),
}));
