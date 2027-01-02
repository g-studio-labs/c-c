import { beforeEach, expect, it, vi } from "vitest";

const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", () => ({ askOrg: ask }));

const { useUsersStore } = await import("@/store/users.store");

beforeEach(() => void ask.mockReset().mockResolvedValue([]));

// Breakage: losing the organization, which searches the whole platform without
// whoever asks: they could not give a task to themselves.
it("searches among the people of an organization only when it is told which", async () => {
  await useUsersStore.getState().search("jo", "org-1");
  expect(ask).toHaveBeenLastCalledWith({ ask: "searchPeople", query: "jo", orgId: "org-1" });
  await useUsersStore.getState().search("jo");
  expect(ask).toHaveBeenLastCalledWith({ ask: "searchPeople", query: "jo", orgId: null });
});
