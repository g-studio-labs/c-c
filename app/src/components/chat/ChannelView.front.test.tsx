import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

/**
 * The channel on screen is said to the core, which is who does not announce
 * what is being read and marks it as read. Breakages it catches: not saying
 * it, or going on saying it after leaving (its messages would stop being
 * announced); and, right after changing organization, opening under the new
 * one a channel that the tree on screen still takes from the other.
 */
vi.mock("@/lib/core/comms", () => import("@/test-comms"));
vi.mock("@/lib/api", () => ({
  api: { get: vi.fn(async () => ({ data: [] })), post: vi.fn(), patch: vi.fn(), delete: vi.fn(), postForm: vi.fn() },
  apiUrl: (p: string) => `http://localhost${p}`,
}));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => vi.fn() }));
vi.mock("@/components/markdown/MarkdownEditor", () => ({ default: () => <div /> }));

const { doneOf, forget } = await import("@/test-comms");
const { default: ChannelView } = await import("@/components/chat/ChannelView");
const { useOrgsStore } = await import("@/store/orgs.store");
const { useTasksStore } = await import("@/store/tasks.store");

const space = (id: string, orgId: string) => ({ id, orgId, name: id, color: "#888", folders: [], lists: [] });
const looked = () => doneOf("look").map(({ at }) => (at.on === "conversation" ? [at.conversation, at.orgId] : at.on));

beforeEach(() => {
  forget();
  useOrgsStore.setState({ currentOrgId: "o1" } as never);
});
afterEach(cleanup);

it("is said on opening it, and that it is not in front on leaving", () => {
  useTasksStore.setState({ tree: [space("sp-1", "o1")] } as never);
  const { unmount } = render(<MemoryRouter><ChannelView spaceId="sp-1" spaceName="one" /></MemoryRouter>);
  expect(looked()).toEqual([[{ kind: "channel", spaceId: "sp-1" }, "o1"]]);
  unmount();
  expect(looked()[1]).toBe("elsewhere");
});

it("waits for the tree of the organization it belongs to", () => {
  useTasksStore.setState({ tree: [space("sp-1", "o-before")] } as never);
  render(<MemoryRouter><ChannelView spaceId="sp-1" spaceName="one" /></MemoryRouter>);
  expect(looked()).toEqual([]);
  act(() => useOrgsStore.setState({ currentOrgId: "o-before" } as never));
  expect(looked()).toEqual([[{ kind: "channel", spaceId: "sp-1" }, "o-before"]]);
});
