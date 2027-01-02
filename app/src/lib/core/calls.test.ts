import { beforeEach, describe, expect, it, vi } from "vitest";
import { create } from "zustand";

import { kept } from "./calls";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

/** What the stores read of the core, and how an ask of theirs comes back. */
describe("keeping what did not change", () => {
  it("only the part that changed is another object", () => {
    const before = { people: [{ id: "a" }, { id: "b" }], muted: { a: true } };
    const next = kept(before, { people: [{ id: "a" }, { id: "b" }], muted: { a: false } });
    expect(next).not.toBe(before);
    expect(next.people).toBe(before.people);
    expect(next.muted).toEqual({ a: false });
  });

  it("whoever left is noticed, in a list and in a map", () => {
    expect(kept([1, 2], [1])).toEqual([1]);
    expect(kept({ a: 1, b: 2 }, { a: 1 })).toEqual({ a: 1 });
    expect(kept({ a: undefined }, { b: undefined })).toEqual({ b: undefined });
  });
});

describe("the page in the web", () => {
  beforeEach(() => {
    vi.resetModules();
    vi.doMock("@/lib/platform", () => ({ isTauri: false }));
  });

  async function page() {
    const test = await import("@/test-core");
    test.asked.length = 0;
    for (const key of Object.keys(test.answers)) delete test.answers[key];
    const { core } = await import("@/lib/core/bridge");
    await core.init("https://cac.example");
    const calls = await import("./calls");
    await calls.connectCallsToCore();
    return { ...test, calls };
  }

  const names = (asked: [string, ...unknown[]][]) =>
    asked.flatMap(([method, ask]) => (method === "askCall" ? [(ask as { ask: string }).ask] : []));

  it("lends its engine and the noise it prefers", async () => {
    const { asked } = await page();
    expect(asked.map(([method]) => method)).toContain("setCallEngine");
    expect(asked).toContainEqual(["askCall", { ask: "setNoiseSuppression", on: true }]);
  });

  it("the stores say what the core says, also to whoever arrives late", async () => {
    const { calls, say, noCall } = await page();
    const early = create(() => ({ title: "" }));
    calls.mirror("voice", early, (voice) => ({ title: voice.title ?? "" }));
    say({ kind: "voice", state: { ...noCall, title: "Standup" } });
    expect(early.getState().title).toBe("Standup");
    const late = create(() => ({ title: "" }));
    calls.mirror("voice", late, (voice) => ({ title: voice.title ?? "" }));
    expect(late.getState().title).toBe("Standup");
  });

  it("a refusal is said with its phrase and keeps its code", async () => {
    const { answers, calls } = await page();
    answers.askCall = () => Promise.reject(Object.assign(new Error("raw"), { code: "room-empty", status: 409 }));
    const error = await calls.askCall({ ask: "startRecording" }).then(() => null, (e) => e as Error & { code: string });
    expect(error?.code).toBe("room-empty");
    expect(error?.message).not.toBe("raw");
  });

  const entry = { url: "u", token: "t", identity: "guest:g", pass: "p", title: "x", inviteToken: "i", mic: true, camera: false };

  // Whoever has an account and opens an invitation is, in that page, a guest:
  // the room is of a core without their session.
  it("a guest has a core of their own, and what they ask goes to it", async () => {
    const { calls, cores } = await page();
    const before = cores.member.asked.length;
    await calls.askCall({ ask: "joinAsGuest", entry });
    await calls.askCall({ ask: "toggleMic" });
    expect(names(cores.guest.asked)).toEqual(["setNoiseSuppression", "joinAsGuest", "toggleMic"]);
    expect(cores.guest.asked.map(([method]) => method)).toContain("setCallEngine");
    expect(names(cores.member.asked.slice(before))).toEqual([]);
  });

  it("with a guest in the page, the room that is painted is theirs", async () => {
    const { calls, cores, noCall } = await page();
    const store = create(() => ({ title: "" }));
    calls.mirror("voice", store, (voice) => ({ title: voice.title ?? "" }));
    await calls.askCall({ ask: "joinAsGuest", entry });
    cores.guest.say({ kind: "voice", state: { ...noCall, title: "With the client" } });
    cores.member.say({ kind: "voice", state: { ...noCall, title: "Of the member" } });
    expect(store.getState().title).toBe("With the client");
  });

  // What the engine hears goes to whoever asked last.
  it("the core of the member that loads late does not take the engine from the guest", async () => {
    const test = await import("@/test-core");
    const { browserEngine } = await import("@/lib/voice-engine/browser");
    const listen = vi.spyOn(browserEngine, "listen");
    const { core } = await import("@/lib/core/bridge");
    const calls = await import("./calls");
    const connecting = calls.connectCallsToCore();
    await calls.askCall({ ask: "joinAsGuest", entry });
    await core.init("https://cac.example");
    await connecting;
    expect(listen).toHaveBeenCalledTimes(1);
    expect(test.cores.member.asked.map(([method]) => method)).not.toContain("setCallEngine");
  });

  it("a guest core that did not load gives the engine back, and trying again can", async () => {
    const { answers, calls, cores } = await page();
    answers.load = new Error("offline");
    await expect(calls.askCall({ ask: "joinAsGuest", entry })).rejects.toThrow("offline");
    await vi.waitFor(() => expect(cores.member.asked.filter(([method]) => method === "setCallEngine")).toHaveLength(2));
    delete answers.load;
    await calls.askCall({ ask: "joinAsGuest", entry });
    expect(names(cores.guest.asked)).toContain("joinAsGuest");
  });

  // The state is asked for after every answer, and the core may tell a newer
  // one before that reading comes back.
  it("an old reading does not go over what was told after it", async () => {
    const { answers, calls, say, noCall } = await page();
    const store = create(() => ({ title: "" }));
    calls.mirror("voice", store, (voice) => ({ title: voice.title ?? "" }));
    answers.voice = () => {
      queueMicrotask(() => say({ kind: "voice", state: { ...noCall, title: "New" } }));
      return { ...noCall, title: "Old" };
    };
    const seen: string[] = [];
    store.subscribe(({ title }) => seen.push(title));
    await calls.askCall({ ask: "toggleMic" });
    expect(seen).toEqual(["New"]);
  });

  it("starting and letting go of looking arrive in the order they were asked", async () => {
    const { answers, asked, calls } = await page();
    let answer = () => {};
    answers.askCall = (ask: { ask: string }) =>
      ask.ask === "watchOccupancy" ? new Promise<void>((done) => (answer = done)) : undefined;
    asked.length = 0;
    calls.tellCall({ ask: "watchOccupancy", orgId: "o1" });
    calls.tellCall({ ask: "unwatchOccupancy" });
    // What does not need a turn does not wait for one.
    await calls.askCall({ ask: "toggleMic" });
    expect(names(asked).sort()).toEqual(["toggleMic", "watchOccupancy"]);
    answer();
    await vi.waitFor(() => expect(names(asked)).toContain("unwatchOccupancy"));
  });

  it("the stream is the core's: nothing of it is handed over", async () => {
    const { asked, calls } = await page();
    asked.length = 0;
    calls.callsHeard("voice.ring", "{}");
    calls.callsCaughtUp();
    await Promise.resolve();
    expect(names(asked)).toEqual([]);
  });
});

describe("the desktop", () => {
  it("hands over what its stream hears of the calls, and nothing else", async () => {
    vi.resetModules();
    vi.doMock("@/lib/platform", () => ({ isTauri: true }));
    const { callsHeard, callsCaughtUp } = await import("./calls");
    callsHeard("task:updated", "{}");
    callsHeard("voice.ring", '{"ringId":"r"}');
    for (const event of ["voice.moved", "call:message", "call:status", "call:knock", "meeting:reminder"]) callsHeard(event, "{}");
    callsCaughtUp();
    const handed = () => invoke.mock.calls.flatMap(([command, sent]) => (command === "calls_ask" ? [sent.ask] : []));
    await vi.waitFor(() => expect(handed()).toHaveLength(7));
    expect(handed().filter(({ ask }) => ask === "heard")).toEqual([
      { ask: "heard", event: "voice.ring", data: '{"ringId":"r"}' },
      ...["voice.moved", "call:message", "call:status", "call:knock", "meeting:reminder"].map((event) => ({ ask: "heard", event, data: "{}" })),
    ]);
    expect(handed()).toContainEqual({ ask: "caughtUp" });
  });

  // Every command runs on its own: the cancel that overtook its ring left the
  // card ringing until it expired.
  it("a cancel is not handed over until its ring was heard", async () => {
    vi.resetModules();
    vi.doMock("@/lib/platform", () => ({ isTauri: true }));
    invoke.mockReset();
    let heard = () => {};
    invoke.mockImplementationOnce(() => new Promise<void>((done) => (heard = done)));
    const { callsHeard } = await import("./calls");
    const events = () => invoke.mock.calls.flatMap(([command, sent]) => (command === "calls_ask" ? [sent.ask.event] : []));
    callsHeard("voice.ring", '{"ringId":"r"}');
    callsHeard("voice.ring.cancel", '{"from":"u"}');
    await new Promise((later) => setTimeout(later));
    expect(events()).toEqual(["voice.ring"]);
    heard();
    await vi.waitFor(() => expect(events()).toEqual(["voice.ring", "voice.ring.cancel"]));
  });
});
