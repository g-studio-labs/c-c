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
    const { startCore, asked, orgs } = await page();
    await startCore();
    await orgs.getState().fetchOrgs();
    expect(asked).toContainEqual(["askOrg", { ask: "loadOrgs" }]);
    orgs.getState().setCurrentOrg("o2");
    expect(orgs.getState().currentOrgId).toBe("o2");
    expect(asked).toContainEqual(["setCurrentOrg", "o2"]);
    expect(localStorage.getItem("cac-orgs")).toBe("of the core");
  });

  // Breakage: the rights staying as they were after the role changed, which
  // leaves the buttons of somebody who no longer runs it.
  it("come with what may be done in each", async () => {
    const may = (manage: boolean) => ({ o1: { manage, writeSkills: manage, delete: false, tabs: ["members"] } });
    const view = { orgs: [org("o1")] as never, currentOrgId: "o1", loading: false, error: null };
    const { startCore, orgs, say } = await page({ orgs: { ...view, rights: may(true) } });
    await startCore();
    expect(orgs.getState().rights.o1?.manage).toBe(true);
    say({ kind: "orgs", state: { ...view, rights: may(false) } });
    expect(orgs.getState().rights.o1?.manage).toBe(false);
  });

  it("the people, the invitations and the skills follow the core", async () => {
    const { startCore, say } = await page();
    await startCore();
    const { useUsersStore } = await import("@/store/users.store");
    const { useInvitationsStore } = await import("@/store/invitations.store");
    const { useOrgSkillsStore } = await import("@/store/org-skills.store");
    say({ kind: "users", state: { users: [{ id: "u9" }], loading: false, error: null } } as never);
    say({ kind: "invitations", state: { pending: [{ id: "i9" }], loading: false } } as never);
    say({ kind: "orgSkills", state: { orgId: "o9" } } as never);
    expect(useUsersStore.getState().users[0]?.id).toBe("u9");
    expect(useInvitationsStore.getState().pending[0]?.id).toBe("i9");
    expect(useOrgSkillsStore.getState().orgId).toBe("o9");
  });
});

/** What the core refuses, as it crosses. */
const refuses = (code: string, status: number, message = code) => () => {
  throw { code, status, message };
};

describe("what the core refuses", () => {
  // Breakages: the code of the server shown as it is; the phrase of an unknown
  // one lost; a rule of the core told by its key.
  it.each([
    ["a code of the catalogue", refuses("already-member", 409), "already-member", "Already a member of this organization."],
    ["one nobody knows", refuses("brand-new", 400, "Something new"), "brand-new", "Something new"],
    ["a rule of the form", refuses("org:skills.errRequiredFields", 0), "org:skills.errRequiredFields", /^[^:]*required[^:]*$/i],
    ["no answer", refuses("network-error", 0), "network-error", "network-error"],
  ])("%s", async (_, askOrg, code, phrase) => {
    const { startCore, orgs } = await page({ askOrg });
    await startCore();
    const error = await orgs.getState().deleteOrg("o1").catch((e) => e);
    expect(error.code).toBe(code);
    expect(error.message).toMatch(phrase);
  });

  // Breakage: these calls not saying how the link is, with the indicator of
  // the connection staying as it was before.
  it("says how the link is", async () => {
    const { startCore, orgs, connection, answers } = await page({ askOrg: refuses("network-error", 0) });
    await startCore();
    const markFail = vi.spyOn(connection.getState(), "markFail");
    const markOk = vi.spyOn(connection.getState(), "markOk");
    const loading = () => orgs.getState().fetchOrgs().catch(() => {});
    await loading();
    expect([markFail.mock.calls.length, markOk.mock.calls.length]).toEqual([1, 0]);
    answers.askOrg = refuses("already-member", 409);
    await loading();
    expect([markFail.mock.calls.length, markOk.mock.calls.length]).toEqual([1, 1]);
    answers.askOrg = refuses("internal", 500);
    await loading();
    expect([markFail.mock.calls.length, markOk.mock.calls.length]).toEqual([2, 1]);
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
