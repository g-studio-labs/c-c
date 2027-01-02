import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/**
 * Adding somebody directly. Whether they enter at once or have to accept is of
 * the core (`org_asks.rs`); the screen says which of the two it was.
 * Breakage it catches: telling somebody who was only invited as if they were in.
 */
const { addOrInvite, toast } = vi.hoisted(() => ({
  addOrInvite: vi.fn(),
  toast: { success: vi.fn(), error: vi.fn(), info: vi.fn() },
}));
vi.mock("@/store/orgs.store", () => ({
  useOrgsStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel({
      createInvitation: vi.fn(),
      revokeInvitation: vi.fn(),
      resendInvitation: vi.fn(),
      listOrgInvitations: vi.fn().mockResolvedValue([]),
      addOrInvite,
    }),
}));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => vi.fn() }));
vi.mock("@/components/UserPicker", () => ({
  default: ({ onSelect }: { onSelect: (u: { id: string; username: string }) => void }) => (
    <button onClick={() => onSelect({ id: "u-dan", username: "dan" })}>choose</button>
  ),
}));
vi.mock("sonner", () => ({ toast }));

const { default: OrgInvitations } = await import("@/components/org/OrgInvitations");

const onAdded = vi.fn();
const add = () => {
  render(
    <OrgInvitations orgId="o" orgName="Uno" invites={[]} setInvites={() => {}} canManage defaultRole="member" onAdded={onAdded} />,
  );
  fireEvent.click(screen.getByText("choose"));
  fireEvent.click(screen.getByRole("button", { name: /(add directly|añadir directamente)/i }));
};

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("adding somebody directly", () => {
  it("says that they were invited when they have to accept", async () => {
    addOrInvite.mockResolvedValue("invited");
    add();
    await waitFor(() => expect(toast.info).toHaveBeenCalled());
    expect(addOrInvite).toHaveBeenCalledWith("o", { userId: "u-dan", role: "member" });
    expect(onAdded).not.toHaveBeenCalled();
  });

  it("reads the members again when they are in", async () => {
    addOrInvite.mockResolvedValue("added");
    add();
    await waitFor(() => expect(onAdded).toHaveBeenCalled());
    expect(toast.info).not.toHaveBeenCalled();
  });
});
