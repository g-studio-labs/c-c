import { describe, expect, it, vi } from "vitest";

/** Recargar el árbol no suelta la lista abierta, esté a la profundidad que esté. */

const { get } = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock("@/lib/api", () => ({
  api: { get, post: vi.fn(), patch: vi.fn(), put: vi.fn(), delete: vi.fn(), postForm: vi.fn() },
}));
vi.mock("@/store/orgs.store", () => ({
  useOrgsStore: { getState: () => ({ currentOrgId: "org-1" }) },
}));

const { useTasksStore } = await import("@/store/tasks.store");

describe("reloading the tree", () => {
  it("keeps a list two folders down selected", async () => {
    const lists = [{ id: "li-nested", name: "Apps", taskCount: 0 }];
    const folder = { id: "f-1", name: "One", lists: [], folders: [{ id: "f-2", name: "Two", folders: [], lists }] };
    get.mockResolvedValue({ success: true, data: [{ id: "sp-1", name: "A", lists: [], folders: [folder] }] });
    useTasksStore.setState({ activeListId: "li-nested" });
    await useTasksStore.getState().fetchTree();
    expect(useTasksStore.getState().activeListId).toBe("li-nested");
    expect(useTasksStore.getState().error).toBeNull();
  });

  it("drops a list that is gone", async () => {
    get.mockResolvedValue({ success: true, data: [] });
    useTasksStore.setState({ activeListId: "li-nested" });
    await useTasksStore.getState().fetchTree();
    expect(useTasksStore.getState().activeListId).toBeNull();
  });
});
