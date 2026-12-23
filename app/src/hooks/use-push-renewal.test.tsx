import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";

const { renewPush, platform } = vi.hoisted(() => ({
  renewPush: vi.fn(async () => {}),
  platform: { isWebBuild: true, isTauri: false },
}));
vi.mock("@/lib/push", () => ({ renewPush }));
vi.mock("@/lib/platform", () => platform);

const { usePushRenewal } = await import("./use-push-renewal");
const { useAuthStore } = await import("@/store/auth.store");

const token = (sid: string, exp = 1) => `h.${btoa(JSON.stringify({ sid, exp }))}.s`;
const signedIn = (id: string | null, accessToken = token("first")) =>
  useAuthStore.setState({ session: id ? { id, username: "ana" } : null, accessToken } as never);

beforeEach(() => {
  renewPush.mockClear();
  platform.isWebBuild = true;
});

describe("renewing the push subscription", () => {
  it("happens for whoever is signed in on the web", () => {
    signedIn("u-ana");
    renderHook(() => usePushRenewal());
    expect(renewPush).toHaveBeenCalledWith("u-ana");
  });

  it("waits for someone to be signed in", () => {
    signedIn(null);
    renderHook(() => usePushRenewal());
    expect(renewPush).not.toHaveBeenCalled();
  });

  it("does not happen on the desktop", () => {
    platform.isWebBuild = false;
    signedIn("u-ana");
    renderHook(() => usePushRenewal());
    expect(renewPush).not.toHaveBeenCalled();
  });

  it("happens again when the same person gets a new session without reloading", () => {
    signedIn("u-ana");
    renderHook(() => usePushRenewal());
    renewPush.mockClear();
    act(() => void signedIn("u-ana", token("second")));
    expect(renewPush).toHaveBeenCalledWith("u-ana");
  });

  it("does not happen on each hourly token of the same session", () => {
    signedIn("u-ana");
    renderHook(() => usePushRenewal());
    renewPush.mockClear();
    act(() => void signedIn("u-ana", token("first", 2)));
    expect(renewPush).not.toHaveBeenCalled();
  });
});
