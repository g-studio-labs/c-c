import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";

import { asked, say } from "@/test-core";

/**
 * The event stream in a browser is the core's, and there is only one.
 *
 * Breakages it catches: opening another besides it; an event that does not
 * reach the dispatcher of the app; cutting it at every renewal of the token.
 * After a cut the core catches up on its own (`Stream::catch_up`).
 */
const opened = vi.fn();
vi.stubGlobal("EventSource", opened);

const { startCoreSession } = await import("@/lib/core-session");
const { useReportEvents } = await import("./use-report-events");
const { useAuthStore } = await import("@/store/auth.store");
const { useMyWorkStore } = await import("@/store/mywork.store");
const { useReportsStore } = await import("@/store/reports.store");
const load = vi.fn(async () => {});

const streams = () => asked.map(([what]) => what).filter((what) => /Stream$/.test(what));

beforeEach(async () => {
  await startCoreSession();
  asked.length = 0;
  load.mockClear();
  useMyWorkStore.setState({ load, loadedKey: "k" });
  useReportsStore.setState({ fetchReports: vi.fn(async () => {}) } as never);
  useAuthStore.setState({ accessToken: "a-1" });
});

describe("the stream in a browser", () => {
  it("is the core's: one, that a renewed token does not cut, closed on leaving", () => {
    const { unmount } = renderHook(() => useReportEvents());
    act(() => useAuthStore.setState({ accessToken: "a-2" }));
    expect(streams()).toEqual(["startStream"]);
    act(() => useAuthStore.setState({ accessToken: null }));
    expect(streams()).toEqual(["startStream", "stopStream"]);
    expect(opened).not.toHaveBeenCalled();
    unmount();
  });

  it("hands every event out", () => {
    const { unmount } = renderHook(() => useReportEvents());
    const arrives = () => say({ kind: "server", state: { event: "report:attachment", data: '{"reportId":"r1"}' } });
    act(arrives);
    expect(load).toHaveBeenCalledTimes(1);
    unmount();
    arrives();
    expect(load).toHaveBeenCalledTimes(1);
  });
});
