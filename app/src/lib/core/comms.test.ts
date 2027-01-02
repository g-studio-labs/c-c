import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The way to the core for Communication. Catches: an error that reads as the
 * raw phrase of the server; a dead network that does not light the banner; a
 * screen that leaves winning over the one that takes its place; two people
 * asking for the same place and only one hearing that it failed; the events of
 * the desktop arriving out of order.
 */
const sent = vi.fn(async (_action: unknown): Promise<unknown> => undefined);
const bridge: { comms: typeof sent; stream?: object } = { comms: sent };
vi.mock("./bridge", () => ({
  core: bridge,
  isSessionExpired: (e: { code?: string }) => e?.code === "session-expired",
}));

const { act, commsHeard, inChannel, inDirect, lookAt } = await import("./comms");
const { useConnectionStore } = await import("@/store/connection.store");

const thrown = (code: string, status: number) => Object.assign(new Error("raw"), { code, status });

beforeEach(() => {
  sent.mockReset().mockResolvedValue(undefined);
  delete bridge.stream;
  useConnectionStore.setState({ failures: 0 });
});

describe("what fails", () => {
  it("is said with the phrase of its code, and keeps the code", async () => {
    sent.mockRejectedValueOnce(thrown("not-found", 404));
    const error = await act({ do: "olderMessages" }).catch((e) => e);
    expect(error.message).toBe("That doesn't exist, or isn't yours to see.");
    expect(error.code).toBe("not-found");
  });

  it("without a network, or with a server that is down, lights the banner", async () => {
    const markFail = vi.spyOn(useConnectionStore.getState(), "markFail");
    sent.mockRejectedValueOnce(thrown("network-error", 0));
    await expect(act({ do: "olderMessages" })).rejects.toThrow("network-error");
    sent.mockRejectedValueOnce(thrown("x", 503));
    await expect(act({ do: "olderMessages" })).rejects.toThrow("raw");
    expect(markFail).toHaveBeenCalledTimes(2);
  });

  it("an expired session is that, and not a refusal", async () => {
    sent.mockRejectedValueOnce(thrown("session-expired", 401));
    await expect(act({ do: "olderMessages" })).rejects.toThrow("session-expired");
  });
});

describe("what is in front", () => {
  it("of a screen that leaves and the one that comes, only the last is said", async () => {
    void lookAt({ on: "elsewhere" });
    await lookAt({ on: "conversation", conversation: inDirect("d1"), orgId: "o1" });
    expect(sent.mock.calls).toEqual([
      [{ do: "look", at: { on: "conversation", conversation: { kind: "direct", conversationId: "d1" }, orgId: "o1" } }],
    ]);
  });

  it("whoever says again what is on its way hears why it failed; another place is said apart", async () => {
    let refuse!: (e: unknown) => void;
    sent.mockReturnValueOnce(new Promise((_, reject) => (refuse = reject)));
    const at = { on: "conversation", conversation: inChannel("a"), orgId: "o1" } as const;
    const first = lookAt(at).catch((e) => e.code);
    await vi.waitFor(() => expect(sent).toHaveBeenCalledTimes(1));
    const again = lookAt({ ...at }).catch((e) => e.code);
    await lookAt({ on: "wall" });
    refuse(thrown("not-found", 404));
    expect(await Promise.all([first, again])).toEqual(["not-found", "not-found"]);
    expect(sent).toHaveBeenCalledTimes(2);
  });
});

describe("the events of the desktop", () => {
  it("go one behind another, and one that fails does not stop the next", async () => {
    let done!: () => void;
    sent.mockReturnValueOnce(new Promise<void>((resolve) => (done = resolve)));
    sent.mockRejectedValueOnce(thrown("x", 400));
    for (const event of ["a", "b", "c"]) commsHeard(event, "{}");
    await vi.waitFor(() => expect(sent).toHaveBeenCalledTimes(1));
    done();
    await vi.waitFor(() => expect(sent).toHaveBeenCalledTimes(3));
    expect(sent.mock.calls.map(([action]) => (action as { event: string }).event)).toEqual(["a", "b", "c"]);
  });

  it("where the stream is the core's, it heard them first", async () => {
    bridge.stream = {};
    commsHeard("a", "{}");
    await Promise.resolve();
    expect(sent).not.toHaveBeenCalled();
  });
});
