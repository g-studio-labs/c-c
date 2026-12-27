import { afterEach, describe, expect, it, vi } from "vitest";

// Una cuenta de cliente recibe 403 `client-account` en las organizaciones: eso
// es lo que la manda a su portal, y cualquier otro error no.
const { get } = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock("@/lib/api", () => ({
  api: { get },
  "codigoDe": (e: { code?: string }) => e?.code ?? "",
  refreshAccessToken: vi.fn(),
}));

const { useOrgsStore } = await import("./orgs.store");

afterEach(() => useOrgsStore.getState().reset());

describe("client account detection", () => {
  it("turns on with the client refusal and off with a real list or a sign out", async () => {
    get.mockRejectedValue({ code: "client-account" });
    await useOrgsStore.getState().fetchOrgs();
    expect(useOrgsStore.getState().clientOnly).toBe(true);
    useOrgsStore.getState().reset();
    expect(useOrgsStore.getState().clientOnly).toBe(false);
    await useOrgsStore.getState().fetchOrgs();
    get.mockResolvedValue({ success: true, data: [] });
    await useOrgsStore.getState().fetchOrgs();
    expect(useOrgsStore.getState().clientOnly).toBe(false);
  });

  it("leaves any other failure alone", async () => {
    get.mockRejectedValue({ code: "boom" });
    await expect(useOrgsStore.getState().fetchOrgs()).rejects.toEqual({ code: "boom" });
    expect(useOrgsStore.getState().clientOnly).toBe(false);
  });
});
