import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const { api, toast, auth } = vi.hoisted(() => ({
  api: { patch: vi.fn().mockResolvedValue({}), get: vi.fn().mockResolvedValue({ data: [] }) },
  toast: { success: vi.fn(), error: vi.fn() },
  auth: { session: { username: "pat", name: "Pat", email: "pat@example.com" } },
}));
vi.mock("@/lib/api", () => ({ api, "codigoDe": (e: { code?: string }) => e.code ?? "", refreshSession: vi.fn() }));
vi.mock("@/store/auth.store", () => ({ useAuthStore: (sel: (s: typeof auth) => unknown) => sel(auth) }));
vi.mock("@/components/client/ClientSpacesCard", () => ({ default: () => null }));
vi.mock("@/components/PasskeysSection", () => ({ PasskeysSection: () => null }));
vi.mock("sonner", () => ({ toast }));

const { default: Profile } = await import("./Profile");

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("profile email", () => {
  it("says a new email waits for its link, and only then", async () => {
    render(<Profile />);
    const save = () => fireEvent.click(screen.getByRole("button", { name: "Save" }));
    save();
    await waitFor(() => expect(toast.success).toHaveBeenLastCalledWith("Profile saved"));
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "New@example.com" } });
    save();
    await waitFor(() =>
      expect(toast.success).toHaveBeenLastCalledWith("We sent a link to new@example.com. Your email changes when you open it."),
    );
    // El campo sigue diciendo el correo que la cuenta tiene hoy.
    expect((screen.getByLabelText("Email") as HTMLInputElement).value).toBe("pat@example.com");
  });

  it("says when the confirmation email could not be sent", async () => {
    api.patch.mockRejectedValueOnce(Object.assign(new Error("x"), { code: "email-not-sent" }));
    render(<Profile />);
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "new@example.com" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith("Could not save your profile", {
        description: expect.stringContaining("your email didn't change"),
      }),
    );
    expect(toast.success).not.toHaveBeenCalled();
  });
});
