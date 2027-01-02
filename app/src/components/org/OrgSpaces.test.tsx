import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import type { SpaceCard } from "cac-web";

/**
 * The card of a space: how much is left, who can see it and who carries it.
 * The counting is of the core (`space_cards`); this is how it is told.
 * Breakages it catches: a client without name leaving the access empty; the
 * hole of nobody carrying it being silent.
 */
const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask }));
const TREE = [{ id: "esp-a", orgId: "org-1" }];
vi.mock("@/store/tasks.store", () => ({
  useTasksStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel({ tree: TREE, fetchTree: vi.fn().mockResolvedValue(undefined), createSpace: vi.fn() }),
}));
vi.mock("@/store/reports.store", () => ({
  useReportsStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel({ projects: [{ id: "proy-1", name: "Portento" }], fetchProjects: vi.fn().mockResolvedValue(undefined) }),
}));
vi.mock("@/store/orgs.store", () => ({
  useOrgsStore: (sel: (s: Record<string, unknown>) => unknown) => sel({ currentOrgId: "org-1" }),
}));
vi.mock("@/components/PromptDialog", () => ({ usePrompt: () => vi.fn() }));
vi.mock("react-router-dom", () => ({ useNavigate: () => vi.fn() }));
vi.mock("sonner", () => ({ toast: { error: vi.fn() } }));

const { default: OrgSpaces } = await import("@/components/org/OrgSpaces");

afterEach(cleanup);

const card = (over: Partial<SpaceCard>): SpaceCard =>
  ({ id: "esp-a", name: "link-transfer", color: "#0ff", tasks: 48, open: 9, access: { kind: "wholeOrg" }, people: [], more: 0, ...over }) as SpaceCard;

beforeEach(() => void ask.mockReset());
const show = async (...cards: SpaceCard[]) => {
  ask.mockResolvedValue(cards);
  render(<OrgSpaces />);
  await screen.findAllByRole("listitem");
};

describe("the cards of the spaces", () => {
  it("say how much there is, how much is left and that nobody is on it", async () => {
    await show(card({}));
    expect(ask).toHaveBeenCalledWith({ ask: "spaceCards", spaces: TREE, projects: [{ id: "proy-1", name: "Portento" }] });
    expect(screen.getByText("48 · 9 open")).toBeTruthy();
    expect(screen.getByText("the whole organization")).toBeTruthy();
    expect(screen.getByText("nobody is on it")).toBeTruthy();
  });

  it("name the client, also the one whose name is not known", async () => {
    await show(
      card({ access: { kind: "client", name: "Portento" } }),
      card({ id: "b", access: { kind: "client", name: "" } }),
      card({ id: "c", access: { kind: "partly" } }),
    );
    expect(screen.getByText("Portento")).toBeTruthy();
    expect(screen.getByText("a client")).toBeTruthy();
    expect(screen.getByText("a client sees part of it")).toBeTruthy();
  });

  it("draw who carries it, and how many more", async () => {
    await show(card({ people: [{ username: "jose.marin", initials: "JM" }], more: 2 }));
    expect(screen.getByTitle("@jose.marin").textContent).toBe("JM");
    expect(screen.getByText("+2")).toBeTruthy();
    expect(screen.queryByText("nobody is on it")).toBeNull();
  });
});
