import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Being added to an organization with the app open. Renewing the token before
 * asking for the organizations is of the core (`reload_membership`); the tree
 * is read here with that token, so it waits. Breakage it catches: the tree
 * asked without waiting, which brings the one of before.
 */

const pasos: string[] = [];

vi.mock("@/lib/core/org", () => ({
  // It yields before writing itself down, as a real request would.
  askOrg: vi.fn(async ({ ask }: { ask: string }) => {
    await Promise.resolve();
    pasos.push(ask);
  }),
}));
vi.mock("@/store/tasks.store", () => ({
  useTasksStore: {
    getState: () => ({
      fetchTree: async () => {
        pasos.push("arbol");
      },
    }),
  },
}));

const { adoptarMembresia } = await import("@/lib/membresia");

beforeEach(() => {
  pasos.length = 0;
});

describe("adoptar un cambio de pertenencia", () => {
  it("espera al token nuevo antes de pedir el árbol", async () => {
    await adoptarMembresia();
    expect(pasos).toEqual(["reloadMembership", "arbol"]);
  });
});
