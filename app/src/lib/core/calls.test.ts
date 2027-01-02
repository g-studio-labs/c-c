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

  // Whoever has an account and opens an invitation is, in that page, a guest:
  // the room is of a core without their session.
  it("a guest has a core of their own, and the room is theirs", async () => {
    const { asked, calls, say, noCall } = await page();
    const store = create(() => ({ title: "" }));
    calls.mirror("voice", store, (voice) => ({ title: voice.title ?? "" }));
    const entry = { url: "u", token: "t", identity: "guest:g", pass: "p", title: "x", inviteToken: "i", mic: true, camera: false };
    await calls.askCall({ ask: "joinAsGuest", entry });
    const made = asked.findIndex(([method]) => method === "guest");
    expect(made).toBeGreaterThan(0);
    expect(names(asked.slice(0, made))).not.toContain("joinAsGuest");
    expect(names(asked.slice(made))).toEqual(["setNoiseSuppression", "joinAsGuest"]);
    say({ kind: "voice", state: { ...noCall, title: "With the client" } });
    expect(store.getState().title).toBe("With the client");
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
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("calls_ask", { ask: { ask: "caughtUp" } }));
    expect(invoke.mock.calls.filter(([command]) => command === "calls_ask")).toEqual([
      ["calls_ask", { ask: { ask: "heard", event: "voice.ring", data: '{"ringId":"r"}' } }],
      ...["voice.moved", "call:message", "call:status", "call:knock", "meeting:reminder"].map((event) => [
        "calls_ask", { ask: { ask: "heard", event, data: "{}" } },
      ]),
      ["calls_ask", { ask: { ask: "caughtUp" } }],
    ]);
  });
});
