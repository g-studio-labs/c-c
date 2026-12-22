import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Leaving on the web. A browser may be of several people: when one leaves
 * nothing of theirs stays. Breakages it catches: emptying before the push is
 * unsubscribed (it needs the token); not loading the page again; taking the
 * theme and the language too; leaving the notes or the session; a page that
 * reloads itself before it is emptied.
 */
const order: string[] = [];
const { disablePush } = vi.hoisted(() => ({ disablePush: vi.fn() }));
vi.mock("@/lib/push", () => ({ disablePush }));

const { answers, say } = await import("@/test-core");
const { startCoreSession } = await import("./core-session");
const { leaveWeb } = await import("./leave-web");

const ana = { id: "u1", username: "ana" };

beforeEach(() => {
  order.length = 0;
  disablePush.mockReset().mockImplementation(async () => {
    order.push(`push with token ${localStorage.getItem("access_token") ?? "—"}`);
    return "off";
  });
  localStorage.clear();
  for (const key of ["access_token", "cac-auth", "cac-notes", "cac-orgs", "cac-core:mywork", "cac-push-active", "cac-theme", "cac-locale", "something-else"]) {
    localStorage.setItem(key, "x");
  }
});

describe("leaving on the web", () => {
  it("unsubscribes with the token on, closes the session, forgets and reloads", async () => {
    answers.session = { session: ana, accessToken: "a" };
    answers.logout = async () => {
      say({ kind: "session", state: { session: null, accessToken: null } });
      order.push(`core, with notes ${localStorage.getItem("cac-notes")}`);
    };
    await startCoreSession();

    await leaveWeb(() => order.push("reload"));

    expect(order).toEqual(["push with token x", "core, with notes x", "reload"]);
    expect(Object.keys(localStorage).sort()).toEqual(["cac-locale", "cac-owner", "cac-theme", "something-else"]);
    expect(localStorage.getItem("cac-owner")).toBe("-");
  });

  it("a server that does not answer keeps nobody in", async () => {
    vi.useFakeTimers();
    disablePush.mockImplementationOnce(() => new Promise(() => {}));
    answers.logout = () => new Promise(() => {});
    const reload = vi.fn();
    const left = leaveWeb(reload);
    await vi.advanceTimersByTimeAsync(10_000);
    await left;
    expect(reload).toHaveBeenCalled();
    expect(localStorage.getItem("cac-auth")).toBeNull();
    vi.useRealTimers();
  });
});
