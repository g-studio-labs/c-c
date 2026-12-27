import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

// Invitar a un cliente con sus espacios, cambiarlos y quitarlo.
const { api, confirm, tasks, toast } = vi.hoisted(() => ({
  api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() },
  confirm: vi.fn(),
  toast: { success: vi.fn(), error: vi.fn() },
  tasks: {
    tree: [
      { id: "s1", orgId: "o1", name: "Website" },
      { id: "s2", orgId: "o1", name: "Mobile" },
      { id: "g", orgId: "o1", name: "General", kind: "general" },
      { id: "x", orgId: "other", name: "Elsewhere" },
    ],
    fetchTree: vi.fn().mockResolvedValue(undefined),
  },
}));
vi.mock("@/lib/api", () => ({ api, "codigoDe": () => "" }));
vi.mock("@/store/tasks.store", () => ({ useTasksStore: (sel: (s: typeof tasks) => unknown) => sel(tasks) }));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => confirm }));
vi.mock("sonner", () => ({ toast }));

const { default: OrgClients } = await import("./OrgClients");

beforeEach(() => {
  tasks.fetchTree.mockResolvedValue(undefined);
  api.get.mockResolvedValue({ data: [{ userId: "u1", name: "Pat", email: "pat@example.com", pending: true, spaceIds: ["s1"] }] });
  api.post.mockResolvedValue({ data: { status: "created", emailSent: false, link: "https://cac.test/app/welcome#t" } });
  api.put.mockResolvedValue({});
  api.delete.mockResolvedValue({});
  confirm.mockResolvedValue(false);
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("organization clients", () => {
  it("invites with the chosen spaces and shows the link when the email did not go out", async () => {
    render(<OrgClients orgId="o1" />);
    expect(screen.queryByLabelText("General — new client")).toBeNull();
    expect(screen.queryByLabelText("Elsewhere — new client")).toBeNull();
    fireEvent.change(screen.getByLabelText("Client name"), { target: { value: " Lee " } });
    fireEvent.change(screen.getByLabelText("Client email"), { target: { value: "lee@example.com" } });
    const invite = screen.getByRole("button", { name: /Invite client/ }) as HTMLButtonElement;
    expect(invite.disabled).toBe(true);
    fireEvent.click(screen.getByLabelText("Mobile — new client"));
    fireEvent.click(invite);
    await waitFor(() =>
      expect(api.post).toHaveBeenCalledWith(
        "/api/v1/organizations/o1/clients/",
        { name: "Lee", email: "lee@example.com", spaceIds: ["s2"] },
        true,
      ),
    );
    expect((await screen.findByTestId("client-link")).textContent).toBe("https://cac.test/app/welcome#t");
  });

  it("changes spaces, and asks before the last one goes", async () => {
    render(<OrgClients orgId="o1" />);
    fireEvent.click(await screen.findByLabelText("Mobile — pat@example.com"));
    await waitFor(() => expect(api.put).toHaveBeenCalledWith("/api/v1/organizations/o1/clients/u1", { spaceIds: ["s1", "s2"] }));
    fireEvent.click(screen.getByLabelText("Website — pat@example.com"));
    await waitFor(() => expect(confirm).toHaveBeenCalled());
    expect(api.delete).not.toHaveBeenCalled();
    confirm.mockResolvedValue(true);
    fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(api.delete).toHaveBeenCalledWith("/api/v1/organizations/o1/clients/u1"));
    expect(api.put).toHaveBeenCalledTimes(1);
  });

  it("says when the person still has to confirm their email", async () => {
    api.get.mockResolvedValue({ data: [{ userId: "u1", name: "Pat", email: "pat@example.com", pending: false, awaitingConfirmation: true, spaceIds: ["s1"] }] });
    api.post.mockResolvedValue({ data: { status: "awaiting-confirmation", emailSent: true } });
    render(<OrgClients orgId="o1" />);
    expect(await screen.findByText("Waiting for email confirmation")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Client name"), { target: { value: "Lee" } });
    fireEvent.change(screen.getByLabelText("Client email"), { target: { value: "lee@example.com" } });
    fireEvent.click(screen.getByLabelText("Mobile — new client"));
    fireEvent.click(screen.getByRole("button", { name: /Invite client/ }));
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith("lee@example.com has to confirm their email first. We sent them the link."));
  });

  it("says what happened to a space added for an unconfirmed account", async () => {
    api.put.mockResolvedValue({ data: { status: "awaiting-confirmation", emailSent: false } });
    render(<OrgClients orgId="o1" />);
    fireEvent.click(await screen.findByLabelText("Mobile — pat@example.com"));
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("email didn't go out")));
  });

  it("says why there is no sign-up link to hand over", async () => {
    api.post.mockResolvedValue({ data: { status: "created", emailSent: false, linkWithheld: true } });
    render(<OrgClients orgId="o1" />);
    fireEvent.change(screen.getByLabelText("Client name"), { target: { value: "Lee" } });
    fireEvent.change(screen.getByLabelText("Client email"), { target: { value: "lee@example.com" } });
    fireEvent.click(screen.getByLabelText("Mobile — new client"));
    fireEvent.click(screen.getByRole("button", { name: /Invite client/ }));
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("also in another organization")));
  });
});
