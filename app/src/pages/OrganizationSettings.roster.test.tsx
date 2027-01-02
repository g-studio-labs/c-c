import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { ConfirmProvider } from "@/components/ConfirmDialog";
import { useAuthStore } from "@/store/auth.store";
import { useOrgsStore } from "@/store/orgs.store";

/** The screen of an organization: whose people it shows, and what it offers to
 *  whom. What each role may do is of the core (`org_asks.rs`). */
const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask, lookAtOrg: vi.fn() }));
vi.mock("@/lib/api", async (real) => ({
  ...(await real<object>()),
  api: { get: vi.fn(async () => ({ success: true, data: [] })), post: vi.fn(), patch: vi.fn(), delete: vi.fn() },
}));

const { default: OrganizationSettings } = await import("./OrganizationSettings");

const member = (name: string) => ({ userId: name, username: name, email: `${name}@x.io`, role: "member" });
const may = (manage: boolean) => ({
  manage, writeSkills: manage, delete: false, tabs: manage ? ["members", "invites"] : ["members"],
});
const answers: Record<string, (roster: unknown) => void> = {};

beforeEach(() => {
  ask.mockImplementation((question: { ask: string; orgId: string }) =>
    question.ask === "roster" ? new Promise((resolve) => (answers[question.orgId] = resolve)) : Promise.resolve([]),
  );
  useAuthStore.setState({ session: { id: "me", username: "me" }, accessToken: "t" } as never);
  useOrgsStore.setState({
    orgs: ["o1", "o2"].map((id) => ({ id, name: id, slug: id, role: "member", memberCount: 1 })),
    currentOrgId: "o1",
    rights: { o1: may(true), o2: may(false) },
  } as never);
});
afterEach(cleanup);

const show = () =>
  render(
    <MemoryRouter>
      <ConfirmProvider>
        <OrganizationSettings />
      </ConfirmProvider>
    </MemoryRouter>,
  );

describe("the screen of an organization", () => {
  // Breakage: a slow answer about the one of before painted under the name of
  // the one being looked at, with buttons that take its people out.
  it("never shows the people of the one of before", async () => {
    show();
    act(() => useOrgsStore.setState({ currentOrgId: "o2" }));
    await act(async () => answers.o2!({ members: [member("of-two")], invitations: [] }));
    await act(async () => answers.o1!({ members: [member("of-one")], invitations: [] }));
    expect(screen.getByText("@of-two")).toBeTruthy();
    expect(screen.queryByText("@of-one")).toBeNull();
  });

  // Breakage: inviting or changing a role offered to whom the server refuses.
  it("offers to manage only to whoever may, and follows a change of role", async () => {
    show();
    await act(async () => answers.o1!({ members: [member("bea")], invitations: [] }));
    expect(screen.getByRole("button", { name: /^Invitations/ })).toBeTruthy();
    expect(screen.getAllByRole("combobox").length).toBe(2);
    await act(async () => useOrgsStore.setState({ rights: { o1: may(false) } }));
    expect(screen.queryByRole("button", { name: /^Invitations/ })).toBeNull();
    expect(screen.getAllByRole("combobox").length).toBe(1);
  });
});
