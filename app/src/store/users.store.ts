import { create } from "zustand";

import { core } from "@/lib/core/bridge";
import { askOrg } from "@/lib/core/org";
import type { UserSummary } from "@/types/collections";
import type { AdminUser, CreateUserPayload, UpdateUserPayload } from "@/types/user";

/** The people of the platform, as the core has them (`core/src/users.rs`). */
interface UsersStore {
  users: AdminUser[];
  loading: boolean;
  /** Why the last reading failed, ready to read. */
  error: string | null;

  fetchUsers: () => Promise<void>;
  createUser: (payload: CreateUserPayload) => Promise<AdminUser>;
  updateUser: (id: string, payload: UpdateUserPayload) => Promise<void>;
  deleteUser: (id: string) => Promise<void>;
  /**
   * With `orgId` it searches colleagues, whoever asks included; without it,
   * everybody else of the platform. The two are not the same box: one chooses
   * who carries a task, the other who to bring in.
   */
  search: (query: string, orgId?: string) => Promise<UserSummary[]>;
}

export const useUsersStore = create<UsersStore>()((set) => ({
  users: [],
  loading: false,
  error: null,

  fetchUsers: async () => {
    set({ error: null });
    try {
      await askOrg({ ask: "loadUsers" });
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
    }
  },
  createUser: (payload) =>
    askOrg<AdminUser>({ ask: "createUser", form: { isSuperadmin: false, ...payload } }),
  updateUser: (id, { password = "", ...rest }) => askOrg({ ask: "editUser", id, form: { ...rest, password } }),
  deleteUser: (id) => askOrg({ ask: "deleteUser", id }),
  search: (query, orgId) => askOrg<UserSummary[]>({ ask: "searchPeople", query, orgId: orgId ?? null }),
}));

/** Called by the start, with the core already up. */
export function connectUsersToCore(): Promise<void> {
  return core.on("users", ({ users, loading }) => useUsersStore.setState({ users: users as AdminUser[], loading }));
}
