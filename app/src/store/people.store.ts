import { create } from "zustand";
import { ask } from "@/lib/core/tasks";
import { useAuthStore } from "@/store/auth.store";
import { useOrgsStore } from "@/store/orgs.store";

export interface Person {
  id: string;
  username: string;
  /** Cómo se le llama. Puede faltar; ver `nombreDe`. */
  name?: string;
  /** Cuándo dio señales por última vez; ausente si nunca. Ver `activo()`. */
  lastSeenAt?: string | null;
}

/**
 * The colleagues of the organization on screen.
 *
 * Loaded once per organization rather than searched per keystroke: a team is
 * small enough to hold, and the `@` picker has to answer instantly while
 * somebody is mid-word. The server still narrows by organization and still
 * re-checks every mention when the message is saved — this list is a
 * convenience, never the boundary.
 */
/**
 * The empty result, shared.
 *
 * A fresh `[]` here is a different array every call, and a zustand selector
 * that returns one re-renders forever: new reference → render → new reference.
 * That is React error #185, and it took down the whole screen — with no error
 * boundary at the time, the app just went blank.
 *
 * Callers that read through `getState()` never noticed; the one that used it as
 * a selector did. Returning a constant makes the shape safe either way.
 */
const NOBODY: Person[] = [];

interface PeopleState {
  byOrg: Record<string, Person[]>;
  fetchPeople: (orgId?: string) => Promise<void>;
  /** Everyone in the current organization, for a picker to read synchronously. */
  current: () => Person[];
}

export const usePeopleStore = create<PeopleState>((set, get) => ({
  byOrg: {},

  fetchPeople: async (orgId) => {
    const org = orgId ?? useOrgsStore.getState().currentOrgId;
    if (!org) return;
    const people = await ask<Person[]>({ ask: "people", orgId: org });
    set((s) => ({ byOrg: { ...s.byOrg, [org]: people } }));
  },

  current: () => {
    const org = useOrgsStore.getState().currentOrgId;
    return (org ? get().byOrg[org] : undefined) ?? NOBODY;
  },
}));

// Another team's names must not be in memory after a logout.
useAuthStore.subscribe((state, prev) => {
  if (prev.accessToken && !state.accessToken) usePeopleStore.setState({ byOrg: {} });
});
