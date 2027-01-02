import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderHook } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { join } from "node:path";

/**
 * The desktop has its own stream, in Rust but outside the core, so everything
 * it hears is handed to the core, which decides what it changes.
 *
 * Breakages it catches: the page picking which events the core gets (`org:role`
 * never arrived); handing them out of order, or stopping at one that fails;
 * coming back from a cut without saying so; a command the desktop does not have.
 */
const invoke = vi.fn();
const listeners = new Map<string, (event: { payload: unknown }) => void>();
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, handler: (event: { payload: unknown }) => void) => {
    listeners.set(name, handler);
    return Promise.resolve(() => {});
  },
}));

// This whole file is the desktop: closing the stream still asks it something.
(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
  invoke: (command: string, args?: unknown) => invoke(command, args),
};

const told = () => invoke.mock.calls.filter(([command]) => /^core_(heard|caught_up)$/.test(command));

const quiet = async (command: string): Promise<unknown> =>
  command === "core_request" ? { status: 200, body: '{"success":true,"data":[]}' } : null;

beforeEach(() => {
  vi.resetModules();
  invoke.mockReset();
  invoke.mockImplementation(quiet);
  listeners.clear();
});

async function listening() {
  const { useReportEvents } = await import("./use-report-events");
  const { useAuthStore } = await import("@/store/auth.store");
  useAuthStore.setState({ accessToken: "a-1" });
  const { unmount } = renderHook(() => useReportEvents());
  await vi.waitFor(() => expect(listeners.has("sse://status")).toBe(true));
  return unmount;
}

describe("the stream of the desktop", () => {
  it("hands the core everything, one behind another, and one that fails does not stop the next", async () => {
    const unmount = await listening();
    let done!: () => void;
    const answers = [() => new Promise<void>((resolve) => (done = resolve)), () => Promise.reject(new Error("no"))];
    invoke.mockImplementation(async (command: string) => (command === "core_heard" ? answers.shift()?.() : quiet(command)));
    const events = ["org:role", "task:update", "chat:message", "repo-docs:changed", "ping", "anything:new"];
    for (const event of events) listeners.get("sse://message")!({ payload: { event, data: '{"id":"1"}' } });
    await vi.waitFor(() => expect(told()).toHaveLength(1));
    done();
    await vi.waitFor(() => expect(told()).toHaveLength(events.length));
    expect(told()).toEqual(events.map((event) => ["core_heard", { event, data: '{"id":"1"}' }]));
    unmount();
  });

  it("says it is back after a cut, and not when it opens", async () => {
    const unmount = await listening();
    const status = (state: string) => listeners.get("sse://status")!({ payload: { state } });
    status("open");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(told()).toEqual([]);
    status("down");
    status("open");
    await vi.waitFor(() => expect(told()).toEqual([["core_caught_up", {}]]));
    unmount();
  });

  it("asks for commands the desktop has", () => {
    const registered = readFileSync(join(process.cwd(), "src-tauri/src/lib.rs"), "utf-8");
    for (const command of ["core_heard", "core_caught_up"]) expect(registered).toContain(`core_bridge::${command},`);
  });
});
