import { create } from "zustand";

import { core } from "@/lib/core/bridge";
import { askOrg } from "@/lib/core/org";
import type { Invitation } from "@/types/organization";

/** The invitations waiting for whoever is in, as the core has them. */
interface InvitationsStore {
  pending: Invitation[];
  loading: boolean;

  fetchMine: () => Promise<void>;
  /**
   * Answers whether the session could be renewed: without a new token the
   * invitation is accepted and the organization still looks empty, and who
   * calls has to be able to say so.
   */
  accept: (id: string) => Promise<{ renewed: boolean }>;
  decline: (id: string) => Promise<void>;
  reset: () => void;
}

export const useInvitationsStore = create<InvitationsStore>()((set) => ({
  pending: [],
  loading: false,

  // Silent: the badge just won't show. The screen says what an action did.
  fetchMine: () => askOrg({ ask: "loadInvitations" }).catch(() => {}),
  accept: async (id) => ({ renewed: await askOrg<boolean>({ ask: "acceptInvitation", id }) }),
  decline: (id) => askOrg({ ask: "declineInvitation", id }),
  reset: () => set({ pending: [], loading: false }),
}));

/** Called by the start, with the core already up. */
export function connectInvitationsToCore(): Promise<void> {
  return core.on("invitations", ({ pending, loading }) =>
    useInvitationsStore.setState({ pending: pending as Invitation[], loading }),
  );
}
