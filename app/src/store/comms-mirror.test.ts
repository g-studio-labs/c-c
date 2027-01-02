import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The stores show what the core says. Catches: a private thread painted under
 * a channel; the thread of the conversation before under the name of the new
 * one; an emptied list while nothing is known yet; losing the open direct on
 * coming back to it; what someone else was reading after a logout.
 */
const listeners = new Map<string, (state: unknown) => void>();
const act = vi.fn(async (_action: unknown): Promise<unknown> => undefined);
const lookAt = vi.fn(async (_at: unknown): Promise<void> => undefined);
vi.mock("@/lib/core/comms", () => ({
  act: (action: unknown) => act(action),
  lookAt: (at: unknown) => lookAt(at),
  onComms: (piece: string, heard: (state: unknown) => void) => listeners.set(piece, heard),
  inChannel: (spaceId: string) => ({ kind: "channel", spaceId }),
  inDirect: (conversationId: string) => ({ kind: "direct", conversationId }),
}));

await import("./comms-mirror");
const { useChatStore } = await import("./chat.store");
const { useDMStore } = await import("./dm.store");
const { useInboxStore } = await import("./inbox.store");
const { useAuthStore } = await import("./auth.store");

const say = (piece: string, state: unknown) => listeners.get(piece)!(state);
const line = (id: string, extra = {}) => ({
  id, authorUserId: "u2", authorName: "Luis", system: false, via: null, agentName: null, body: id,
  createdAt: "t", updatedAt: "t", reactions: [], replyTo: null, ...extra,
});
const thread = (conversation: object, messages: object[], extra = {}) => ({
  conversation, messages, loading: false, loadingOlder: false, hasMore: false, ...extra,
});
const channel = { kind: "channel", spaceId: "a" };
const direct = { kind: "direct", conversationId: "d1" };

beforeEach(() => {
  act.mockReset().mockResolvedValue(undefined);
  lookAt.mockReset().mockResolvedValue(undefined);
  useChatStore.setState({ spaceId: null, messages: [], unreadBySpace: {}, latestBySpace: {}, following: [] });
  useDMStore.setState({ conversationId: null, conversationOrgId: null, messages: [], conversations: [] });
});

describe("the thread", () => {
  it("goes to the store of its kind, and only if it is the one on screen", async () => {
    await useChatStore.getState().open("a");
    await useDMStore.getState().open("d1", "o1");
    say("thread", thread(direct, [line("m1")]));
    expect(useDMStore.getState().messages.map((m) => m.id)).toEqual(["m1"]);
    expect(useChatStore.getState().messages).toEqual([]);
    say("thread", thread({ kind: "direct", conversationId: "d9" }, [line("late")]));
    expect(useDMStore.getState().messages.map((m) => m.id)).toEqual(["m1"]);
    say("thread", thread({ kind: "channel", spaceId: "b" }, [line("other")]));
    expect(useChatStore.getState().messages).toEqual([]);
    say("thread", thread(channel, [line("m2", { system: true, agentName: "Bot" })]));
    expect(useChatStore.getState().messages[0]).toMatchObject({ id: "m2", spaceId: "a", kind: "system", agent: { name: "Bot" } });
  });

  it("another conversation empties the one before in the act", async () => {
    await useDMStore.getState().open("d1", "o1");
    say("thread", thread(direct, [line("m1")]));
    void useDMStore.getState().open("d2", "o1");
    expect(useDMStore.getState()).toMatchObject({ conversationId: "d2", messages: [], loading: true });
  });

  it("coming back to the open direct keeps it while it is read again", async () => {
    await useDMStore.getState().open("d1", "o1");
    say("thread", thread(direct, [line("m1")]));
    useDMStore.getState().show(false);
    useDMStore.getState().show(true);
    say("thread", thread(direct, [], { loading: true }));
    expect(useDMStore.getState().messages).toHaveLength(1);
    expect(lookAt.mock.calls.map(([at]) => (at as { on: string }).on)).toEqual(["conversation", "elsewhere", "conversation"]);
  });

  it("one that was left waiting stops loading if it cannot be shown", async () => {
    useDMStore.setState({ conversationId: "d1", conversationOrgId: "o1", loading: true });
    lookAt.mockRejectedValueOnce(new Error("no"));
    useDMStore.getState().show(true);
    await vi.waitFor(() => expect(useDMStore.getState().loading).toBe(false));
  });

  it("one that cannot be opened stops loading and says why", async () => {
    lookAt.mockRejectedValueOnce(new Error("no"));
    await expect(useChatStore.getState().open("a")).rejects.toThrow("no");
    expect(useChatStore.getState().loading).toBe(false);
  });
});

describe("the lists", () => {
  it("what is not known yet does not empty what there was", () => {
    say("lists", { unread: [{ spaceId: "a", count: 2 }], latest: null, following: ["a"], conversations: [{ conversationId: "d1" }] });
    say("lists", { unread: null, latest: null, following: null, conversations: null });
    expect(useChatStore.getState()).toMatchObject({ unreadBySpace: { a: 2 }, following: ["a"] });
    expect(useDMStore.getState().conversations).toHaveLength(1);
    say("lists", { unread: [], latest: [], following: [], conversations: [] });
    expect(useChatStore.getState().unreadBySpace).toEqual({});
  });
});

it("nothing of whoever leaves stays", async () => {
  useAuthStore.setState({ accessToken: "t" } as never);
  await useDMStore.getState().open("d1", "o1");
  await useChatStore.getState().open("a");
  say("lists", { unread: [{ spaceId: "a", count: 2 }], latest: null, following: null, conversations: [{ conversationId: "d1" }] });
  useAuthStore.setState({ accessToken: null } as never);
  expect(useDMStore.getState()).toMatchObject({ conversations: [], conversationId: null });
  expect(useChatStore.getState()).toMatchObject({ spaceId: null, unreadBySpace: {} });
});

it("preferences that are refused go back to what they were", async () => {
  useInboxStore.setState({ prefs: { mentions: true, dms: true } as never });
  act.mockRejectedValueOnce(new Error("no"));
  await expect(useInboxStore.getState().savePrefs({ mentions: true, dms: false } as never)).rejects.toThrow("no");
  expect(useInboxStore.getState().prefs?.dms).toBe(true);
});
