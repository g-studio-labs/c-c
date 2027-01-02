import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { ConfirmProvider } from "@/components/ConfirmDialog";
import { PromptProvider } from "@/components/PromptDialog";
import { useAuthStore } from "@/store/auth.store";
import { useMeetingsStore } from "@/store/meetings.store";
import { useOrgsStore } from "@/store/orgs.store";
import { useReportsStore } from "@/store/reports.store";
import { useTasksStore } from "@/store/tasks.store";

/**
 * Another organization is chosen with its screen open, and what is asked about
 * the new one fails or never comes. Nothing of the one of before may stay in
 * sight: what is pressed there goes out with the id of the new one.
 */
const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask, lookAtOrg: vi.fn() }));
vi.mock("@/lib/api", async (real) => ({
  ...(await real<object>()),
  api: { get: vi.fn(async () => ({ success: true, data: [] })), post: vi.fn(), patch: vi.fn(), delete: vi.fn() },
}));
const { toast } = vi.hoisted(() => ({ toast: { info: vi.fn(), error: vi.fn(), success: vi.fn(), warning: vi.fn() } }));
vi.mock("sonner", () => ({ toast }));

const { copyText } = vi.hoisted(() => ({ copyText: vi.fn(async () => {}) }));
vi.mock("@/lib/clipboard", () => ({ copyText }));

const { default: OrganizationSettings } = await import("./OrganizationSettings");

const TABS = ["members", "invites", "spaces", "integrations", "github", "meetings", "skills", "general"];
const person = { userId: "u-bea", username: "bea", email: "bea@x.io", role: "member" };
const invitation = {
  id: "i1", orgId: "o1", orgName: "First", invitedUser: "dan", invitedBy: "ana", role: "member", status: "pending",
  createdAt: "2026-12-01T00:00:00Z", expiresAt: "2099-01-01T00:00:00Z",
};
const repo = { id: "r1", repoId: 1, installationId: 1, fullName: "first/api", orgId: "o1", spaceId: "", bareRefs: false };
const github = { configured: true, installations: [], repos: [repo], unbound: [] };

/** What is answered of the first organization; of the second, only refusals. */
const first: Record<string, unknown> = {
  roster: { members: [person], invitations: [invitation] },
  gitHub: github, members: [person], sentInvitations: [invitation], spaceCards: [],
};
let held: Record<string, (answer: unknown) => void>;
let refuse: Record<string, (error: Error) => void>;
let hold: string | null;

beforeEach(() => {
  held = {};
  refuse = {};
  toast.error.mockClear();
  hold = null;
  ask.mockReset().mockImplementation((question: { ask: string; orgId?: string; spaces?: { id: string; name: string }[] }) => {
    if (question.ask === hold) {
      return new Promise((resolve, reject) => {
        held[question.orgId!] = resolve;
        refuse[question.orgId!] = reject;
      });
    }
    if (question.ask === "spaceCards") {
      return Promise.resolve(question.spaces!.map((s) => ({ ...s, color: "", tasks: 0, open: 0, access: { kind: "wholeOrg" }, people: [], more: 0 })));
    }
    if (question.orgId === "o2" && question.ask in first) return Promise.reject(new Error("down"));
    return Promise.resolve(first[question.ask] ?? null);
  });
  useAuthStore.setState({ session: { id: "me", username: "me" }, accessToken: "t" } as never);
  useOrgsStore.setState({
    orgs: [["o1", "First"], ["o2", "Second"], ["o3", "Third"]].map(([id, name]) => ({ id, name, slug: id, role: "admin", memberCount: 1, domain: "" })),
    currentOrgId: "o1",
    rights: Object.fromEntries(["o1", "o2", "o3"].map((id) => [id, { manage: true, writeSkills: true, delete: false, tabs: TABS }])),
  } as never);
  useTasksStore.setState({
    tree: [{ id: "s1", orgId: "o1", name: "First space", folders: [], lists: [] }], fetchTree: vi.fn(async () => {}),
  } as never);
  useReportsStore.setState({ projects: [], fetchProjects: vi.fn(async () => {}) } as never);
  useMeetingsStore.setState({ meetings: [], agenda: [], loading: false, fetch: vi.fn(async () => {}), fetchAgenda: vi.fn(async () => {}) } as never);
});
afterEach(cleanup);

const open = async (tab: RegExp) => {
  render(
    <MemoryRouter>
      <ConfirmProvider>
        <PromptProvider>
          <OrganizationSettings />
        </PromptProvider>
      </ConfirmProvider>
    </MemoryRouter>,
  );
  await screen.findByText("@bea");
  fireEvent.click(screen.getByRole("button", { name: tab }));
};
const settle = () => act(async () => void (await new Promise((done) => setTimeout(done))));
const choose = async (id: string) => {
  act(() => useOrgsStore.setState({ currentOrgId: id }));
  await settle();
};

describe("another organization is chosen with this screen open", () => {
  // Breakages: its people staying, with the button that takes them out; the
  // count of the tab being the one of before.
  it("takes the members of the one of before out of sight", async () => {
    await open(/^Members/);
    expect(screen.getByRole("button", { name: "Members1" })).toBeTruthy();
    await choose("o2");
    expect(screen.queryByText("@bea")).toBeNull();
    expect(screen.getByRole("button", { name: "Members" })).toBeTruthy();
    // A list that could not be read does not say that one is not in it.
    expect(screen.queryByRole("button", { name: /add me/i })).toBeNull();
    // It was said that it failed: nothing is being waited for any more.
    expect(toast.error).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("status")).toBeNull();
  });

  // Breakage: a refusal about the one of before told over the new one.
  it("keeps waiting for the new one whatever becomes of the one of before", async () => {
    await open(/^Members/);
    hold = "roster";
    await choose("o2");
    expect(screen.getByRole("status")).toBeTruthy();
    await choose("o3");
    await act(async () => refuse.o2!(new Error("down")));
    expect(toast.error).not.toHaveBeenCalled();
    expect(screen.getByRole("status")).toBeTruthy();
    await act(async () => held.o3!({ members: [{ ...person, userId: "u-eva", username: "eva" }], invitations: [] }));
    expect(screen.getByText("@eva")).toBeTruthy();
    expect(screen.queryByRole("status")).toBeNull();
  });

  // Breakage: the list of the one of before, read after renewing one of its
  // invitations, taking the place of the ones of the new one.
  it("takes the invitations out, also when they are read again late", async () => {
    await open(/^Invitations/);
    expect(screen.getByText("@dan")).toBeTruthy();
    hold = "sentInvitations";
    fireEvent.click(screen.getByRole("button", { name: /Resend/ }));
    await settle();
    hold = "roster";
    await choose("o2");
    expect(screen.queryByText("@dan")).toBeNull();
    await act(async () => held.o2!({ members: [], invitations: [{ ...invitation, id: "i2", invitedUser: "fay" }] }));
    await act(async () => held.o1!([invitation]));
    expect(screen.getByText("@fay")).toBeTruthy();
    expect(screen.queryByText("@dan")).toBeNull();
  });

  // Breakage: what was just sent passing for nothing because the members could
  // not be read, which is another thing.
  it("shows what was sent also when the members did not load", async () => {
    await open(/^Invitations/);
    await choose("o2");
    const previous = ask.getMockImplementation()!;
    ask.mockImplementation((question: { ask: string; orgId?: string }) => {
      if (question.ask === "createAccount") return Promise.resolve({ status: "invited", userId: "u", emailSent: true });
      if (question.ask === "sentInvitations") return Promise.resolve([{ ...invitation, orgId: "o2", invitedUser: "fay" }]);
      return previous(question);
    });
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Fay" } });
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "fay@x.io" } });
    fireEvent.click(screen.getByRole("button", { name: /^Add$/ }));
    expect(await screen.findByText("@fay")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Invitations1" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Members" })).toBeTruthy();
  });

  // Breakage: the only link of a new account lost with the screen it was for.
  it("still offers the link of an account when its organization is no longer the one in sight", async () => {
    await open(/^Invitations/);
    hold = "createAccount";
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Caro" } });
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "caro@x.io" } });
    fireEvent.click(screen.getByRole("button", { name: /^Add$/ }));
    await choose("o2");
    await act(async () => held.o1!({ status: "created", userId: "u", emailSent: false, link: "https://cac.test/made-up" }));
    const [, offered] = toast.info.mock.lastCall!;
    expect(offered.description).toContain("Caro");
    offered.action.onClick();
    expect(copyText).toHaveBeenCalledWith("https://cac.test/made-up");
  });

  // Breakage: inviting to the new one with the role the one of before gives.
  it("invites with the role of the new one", async () => {
    useOrgsStore.setState((s) => ({ orgs: s.orgs.map((org) => ({ ...org, defaultInviteRole: org.id === "o1" ? "admin" : "viewer" })) }));
    await open(/^Invitations/);
    const roles = () => screen.getAllByRole("combobox").map((box) => box.textContent?.replace("▼", ""));
    expect(roles()).toEqual(["admin", "admin"]);
    await choose("o2");
    expect(roles()).toEqual(["viewer", "viewer"]);
  });

  // Breakage: a skill half written for the one of before created in the new one.
  it("closes the skill that was being written", async () => {
    await open(/^Skills/);
    fireEvent.click(await screen.findByRole("button", { name: /New skill/ }));
    expect(screen.getByRole("dialog")).toBeTruthy();
    await choose("o2");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("takes the repositories out, whether the new ones fail or the old ones come late", async () => {
    await open(/^GitHub/);
    await screen.findByText("first/api");
    await choose("o2");
    expect(screen.queryByText("first/api")).toBeNull();

    hold = "gitHub";
    await choose("o1");
    await choose("o2");
    await act(async () => held.o2!({ ...github, repos: [{ ...repo, fullName: "second/api" }] }));
    await act(async () => held.o1!(github));
    expect(screen.getByText("second/api")).toBeTruthy();
    expect(screen.queryByText("first/api")).toBeNull();
  });

  // Breakage: every rule is saved with the name that is written, and the one
  // written was the one of before: the new one was renamed after it.
  it("saves a rule with the name of the new one", async () => {
    await open(/^General/);
    expect(screen.getByDisplayValue("First")).toBeTruthy();
    await choose("o2");
    expect(screen.queryByDisplayValue("First")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /DevTools/i }));
    await waitFor(() =>
      expect(ask).toHaveBeenCalledWith({ ask: "saveOrg", orgId: "o2", patch: { name: "Second", guestsCanUseDevTools: true } }),
    );
  });

  it("takes the spaces out, and their count", async () => {
    await open(/^Spaces/);
    await screen.findByText("First space");
    await choose("o2");
    expect(screen.queryByText("First space")).toBeNull();
    expect(screen.getByRole("button", { name: "Spaces0" })).toBeTruthy();
  });

  it("takes the meetings out, and who they ring", async () => {
    const meeting = (id: string, orgId: string, title: string) => ({
      id, orgId, title, wallTime: "09:30", timezone: "America/Mexico_City", freq: "daily", interval: 1,
      nextFireAt: "2026-10-05T15:30:00Z", paused: false, excludedUserIds: [],
    });
    useMeetingsStore.setState({ meetings: [meeting("m1", "o1", "First daily"), meeting("m2", "o2", "Second daily")] } as never);
    await open(/^Meetings/);
    expect(await screen.findByText("1 of 1")).toBeTruthy();
    expect(screen.queryByText("Second daily")).toBeNull();
    await choose("o2");
    expect(screen.getByText("Second daily")).toBeTruthy();
    expect(screen.queryByText("First daily")).toBeNull();
    expect(screen.getByText("0 of 0")).toBeTruthy();
  });

  // Breakages: somebody of the one of before offered to carry what arrives to
  // the new one; a key, which is shown only once, going away with the change.
  it("names nobody of the one of before in an integration, and keeps the key just made", async () => {
    const project = (id: string, orgId: string) => ({
      id, orgId, name: `in ${orgId}`, slug: id, isActive: true, rateLimitPerHour: 5, rateLimitPerReporterPerHour: 1, defaultAssigneeUserId: "u-bea",
    });
    useReportsStore.setState({
      projects: [project("p1", "o1"), project("p2", "o2")], createProject: vi.fn(async () => "made-up-key"),
    } as never);
    await open(/^Integrations/);
    expect(await screen.findByText("@bea")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /^New/ }));
    fireEvent.change(screen.getByPlaceholderText(/./), { target: { value: "N" } });
    fireEvent.click(screen.getByRole("button", { name: /^Create/ }));
    await screen.findByText("made-up-key");
    await choose("o2");
    expect(screen.getByText("in o2")).toBeTruthy();
    expect(screen.queryByText("@bea")).toBeNull();
    expect(screen.getByText("made-up-key")).toBeTruthy();

    // Breakage: the people of before, answered late, leaving the new one without.
    hold = "members";
    await choose("o1");
    await choose("o3");
    useReportsStore.setState({ projects: [project("p3", "o3")] } as never);
    await act(async () => held.o3!([{ ...person, username: "eva" }]));
    await act(async () => held.o1!([person]));
    expect(screen.getByText("@eva")).toBeTruthy();
  });
});
