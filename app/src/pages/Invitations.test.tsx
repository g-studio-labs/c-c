import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const { ask, toast } = vi.hoisted(() => ({
  ask: vi.fn(),
  toast: { success: vi.fn(), warning: vi.fn(), error: vi.fn() },
}));
vi.mock("@/lib/core/org", () => ({ askOrg: ask }));
vi.mock("sonner", () => ({ toast }));

const { useInvitationsStore } = await import("@/store/invitations.store");
const { default: Invitations } = await import("./Invitations");

beforeEach(() => {
  ask.mockReset().mockResolvedValue(null);
  useInvitationsStore.setState({ pending: [{ id: "i1", orgName: "Nueve", invitedBy: "bea", role: "member" }] as never });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const accept = async () => {
  render(<Invitations />);
  await waitFor(() => expect(ask).toHaveBeenCalledWith({ ask: "loadInvitations" }));
  fireEvent.click(screen.getByRole("button", { name: /Accept/ }));
  await waitFor(() => expect(ask).toHaveBeenCalledWith({ ask: "acceptInvitation", id: "i1" }));
};

describe("accepting an invitation", () => {
  // Breakage: a plain success when the session could not be renewed: one is in
  // and the organization looks empty, with nothing that says to sign in again.
  it("says to sign in again when the session could not be renewed", async () => {
    ask.mockImplementation(async ({ ask }: { ask: string }) => (ask === "acceptInvitation" ? false : null));
    await accept();
    await waitFor(() => expect(toast.warning).toHaveBeenCalledWith(expect.stringContaining("Nueve"), { description: expect.stringMatching(/sign out/i) }));
    expect(toast.success).not.toHaveBeenCalled();
    expect(toast.error).not.toHaveBeenCalled();
  });

  it("says that one is in when it could, and why when it was not accepted", async () => {
    ask.mockImplementation(async ({ ask }: { ask: string }) => (ask === "acceptInvitation" ? true : null));
    await accept();
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith(expect.stringContaining("Nueve")));
    expect(toast.warning).not.toHaveBeenCalled();

    cleanup();
    ask.mockReset().mockImplementation(async ({ ask }: { ask: string }) => {
      if (ask === "acceptInvitation") throw new Error("gone");
    });
    await accept();
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.any(String), { description: "gone" }));
  });
});
