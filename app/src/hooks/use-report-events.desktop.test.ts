import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderHook } from "@testing-library/react";

/**
 * The desktop has its own stream, in Rust but outside the core, so what the
 * core keeps (the tasks, the activity) has to be told what arrived.
 *
 * Breakages it catches: a task event that stops at the page; telling the core
 * what is not its business; coming back from a cut without saying so; asking
 * through another command than the one the desktop registers.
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

const told = () => invoke.mock.calls.filter(([command]) => command === "tasks_ask").map(([, args]) => (args as { ask: unknown }).ask);

beforeEach(() => {
  vi.resetModules();
  invoke.mockReset();
  invoke.mockImplementation(async (command: string) =>
    command === "core_request" ? { status: 200, body: '{"success":true,"data":[]}' } : null,
  );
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
  it("hands the core what is of the tasks module, and only that", async () => {
    const unmount = await listening();
    const arrive = (event: string) => listeners.get("sse://message")!({ payload: { event, data: '{"taskId":"t1"}' } });
    ["task:update", "ci:run", "deploy:status", "ping", "deploy:log"].forEach(arrive);
    await vi.waitFor(() => expect(told()).toHaveLength(3));
    expect(told()).toEqual(["task:update", "ci:run", "deploy:status"].map((event) => ({ ask: "heard", event, data: '{"taskId":"t1"}' })));
    unmount();
  });

  it("says it is back after a cut", async () => {
    const unmount = await listening();
    const status = (state: string) => listeners.get("sse://status")!({ payload: { state } });
    status("open");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(told()).not.toContainEqual({ ask: "caughtUp" });
    status("down");
    status("open");
    await vi.waitFor(() => expect(told()).toContainEqual({ ask: "caughtUp" }));
    unmount();
  });
});
