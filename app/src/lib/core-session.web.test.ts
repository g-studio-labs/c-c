import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The core in a browser, seen from the stores: they are its mirror, and the
 * record of the session (`cac-auth`) is only written by it.
 *
 * Breakages it catches: a store that writes tokens there, or that wipes the
 * ones the core has when it keeps something of its own; a mirror that is not
 * hooked; an organization the core does not know being given up as current.
 */
const ana = { id: "u1", username: "ana" };
const org = (id: string) => ({ id, name: id, slug: id, role: "admin", createdAt: "" });
const inside = JSON.stringify({
  state: { session: ana, accessToken: "a-2", refreshToken: "r-2", entry: "e", guest: false },
  version: 0,
});

async function page(answers: Record<string, unknown> = {}) {
  vi.resetModules();
  const fake = await import("@/test-core");
  Object.assign(fake.answers, { session: { session: ana, accessToken: "a-2" } }, answers);
  const { startCore, useCoreStart } = await import("./core-session");
  const stores = {
    auth: (await import("@/store/auth.store")).useAuthStore,
    orgs: (await import("@/store/orgs.store")).useOrgsStore,
    work: (await import("@/store/mywork.store")).useMyWorkStore,
    connection: (await import("@/store/connection.store")).useConnectionStore,
  };
  return { ...fake, ...stores, startCore, useCoreStart };
}

beforeEach(() => localStorage.clear());

describe("the record of the session", () => {
  it("is not touched by starting, renewing or coming in", async () => {
    localStorage.setItem("cac-auth", inside);
    const { startCore, auth, say } = await page();
    await startCore();
    say({ kind: "session", state: { session: ana, accessToken: "a-3" } });
    auth.getState().setSession({ ...ana, superadmin: true } as never);
    auth.getState().setAuth(ana as never, "a-4", "r-4");
    expect(localStorage.getItem("cac-auth")).toBe(inside);
    expect(auth.getState().accessToken).toBe("a-4");
  });

  it("who one is now is told to the core, which is who stores it", async () => {
    localStorage.setItem("cac-auth", inside);
    const { startCore, auth, asked } = await page();
    await startCore();
    const now = { ...ana, superadmin: true };
    auth.getState().setSession(now as never);
    await vi.waitFor(() => expect(asked).toContainEqual(["updateSession", now]));
  });

  it("entering as a guest writes that and leaves the rest", async () => {
    localStorage.setItem("cac-auth", inside);
    const { auth } = await page();
    auth.getState().continueAsGuest();
    expect(JSON.parse(localStorage.getItem("cac-auth")!).state).toEqual({ ...JSON.parse(inside).state, guest: true });
  });

  it("does not put anyone in before the core says so", async () => {
    localStorage.setItem("cac-auth", inside);
    const { auth } = await page();
    expect(auth.getState().isAuthenticated()).toBe(false);
  });
});

describe("the mirrors", () => {
  it("show nothing of someone else who came in: that page is on its way out", async () => {
    localStorage.setItem("cac-auth", inside);
    const { startCore, auth, say } = await page();
    await startCore();
    say({ kind: "session", state: { session: { id: "u2", username: "beto" }, accessToken: "b-1" } as never });
    expect([auth.getState().session?.id, auth.getState().accessToken]).toEqual(["u1", "a-2"]);
  });

  it("start with what the core has and follow it", async () => {
    const { startCore, say, noWork, auth, orgs, work, connection } = await page({
      orgs: { orgs: [org("o1"), org("o2")], currentOrgId: "o2", loading: false, error: null },
    });
    await startCore();
    expect([auth.getState().session?.id, orgs.getState().currentOrgId]).toEqual(["u1", "o2"]);

    say({ kind: "orgs", state: { orgs: [org("o1")] as never, currentOrgId: "o1", loading: false, error: null } as never });
    say({ kind: "myWork", state: { ...noWork, lens: "created" } });
    say({ kind: "connection", state: { status: "down", failures: 2, lastError: "gone" } as never });
    expect(orgs.getState().currentOrgId).toBe("o1");
    expect(work.getState().lens).toBe("created");
    expect(connection.getState()).toMatchObject({ stream: "down", failures: 2, lastError: "gone" });
  });

  it("the lens a version without core kept goes over to it, once", async () => {
    localStorage.setItem("cac-mywork", '{"state":{"lens":"watching","includeClosed":true,"vista":"board"},"version":0}');
    const { startCore, asked } = await page();
    await startCore();
    expect(asked).toContainEqual(["setMyWorkLens", "watching"]);
    expect(asked).toContainEqual(["setMyWorkIncludeClosed", true]);
    expect(localStorage.getItem("cac-mywork")).toBe('{"state":{"vista":"board"},"version":0}');
  });
});

describe("the organizations", () => {
  it("are asked to the core, which keeps the chosen one: here it is not stored", async () => {
    localStorage.setItem("cac-orgs", "of the core");
    const { startCore, answers, asked, orgs } = await page();
    await startCore();
    answers.orgs = { orgs: [org("o1"), org("o2")], currentOrgId: "o1", loading: false, error: null };
    await orgs.getState().fetchOrgs();
    orgs.getState().setCurrentOrg("o2");
    expect(orgs.getState().currentOrgId).toBe("o2");
    expect(asked).toContainEqual(["setCurrentOrg", "o2"]);
    expect(localStorage.getItem("cac-orgs")).toBe("of the core");
  });

  it("a new one is known to the core before it is looked at", async () => {
    const { startCore, answers, asked, orgs } = await page({
      request: { status: 200, body: JSON.stringify({ success: true, data: org("new") }) },
      refresh: "a-3",
    });
    await startCore();
    answers.orgs = { orgs: [org("o1"), org("new")], currentOrgId: "o1", loading: false, error: null };
    asked.length = 0;
    await orgs.getState().createOrg({ name: "new" } as never);
    const steps = asked.map(([what]) => what).filter((what) => what !== "orgs");
    expect(steps).toEqual(["request", "refresh", "loadOrgs", "setCurrentOrg"]);
    expect(orgs.getState().currentOrgId).toBe("new");
    expect(orgs.getState().orgs.map((o) => o.id)).toEqual(["o1", "new"]);
  });

  it("not being able to bring them is told to whoever asked", async () => {
    const { startCore, answers, orgs } = await page();
    await startCore();
    answers.orgs = { orgs: [], currentOrgId: null, loading: false, error: "no route" };
    await expect(orgs.getState().fetchOrgs()).rejects.toThrow("no route");
  });
});

it("a core that does not load is said, and can be asked for again", async () => {
  const { startCore, useCoreStart, answers } = await page({ load: new Error("404") });
  await expect(startCore()).rejects.toThrow("404");
  expect(useCoreStart.getState().status).toBe("failed");
  delete answers.load;
  await startCore();
  expect(useCoreStart.getState().status).toBe("ready");
});
