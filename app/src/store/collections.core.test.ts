import { beforeEach, describe, expect, it, vi } from "vitest";

const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/tasks", () => ({ ask }));

const { useCollectionsStore } = await import("@/store/collections.store");

/**
 * Guardar una colección: el core junta la ráfaga (`core/src/collections.rs`) y
 * sólo contesta a la última. Aquí, que «guardando…» dure hasta ésa, que su
 * árbol sea el que queda y que un fallo se diga.
 */
const node = (id: string) => ({ id, parentId: null, type: "folder", name: id }) as never;
const now = () => useCollectionsStore.getState();

beforeEach(() => {
  ask.mockReset();
  useCollectionsStore.setState({ treeNodes: { c1: [node("mine")] }, savingCollections: {}, saveErrors: {}, lastSavedAt: {} });
});

describe("guardar una colección", () => {
  it("sigue guardando mientras quede otro guardado por delante", async () => {
    ask.mockResolvedValueOnce(null).mockResolvedValueOnce([node("saved")]);
    now().scheduleSave("c1");
    await vi.waitFor(() => expect(ask).toHaveBeenCalledWith({ ask: "saveCollection", id: "c1", nodes: [node("mine")], now: false }));
    await Promise.resolve();
    expect(now().savingCollections.c1).toBe(true);
    await now().flushSave("c1");
    expect(ask).toHaveBeenLastCalledWith(expect.objectContaining({ now: true }));
    expect(now().savingCollections.c1).toBe(false);
    expect(now().treeNodes.c1).toEqual([node("saved")]);
  });

  it("si falla lo dice y no pierde lo escrito", async () => {
    ask.mockRejectedValueOnce(new Error("no"));
    await now().flushSave("c1");
    expect(now().saveErrors.c1).toBe("no");
    expect(now().savingCollections.c1).toBe(false);
    expect(now().treeNodes.c1).toEqual([node("mine")]);
  });
});
