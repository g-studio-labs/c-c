import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

const { api, auth } = vi.hoisted(() => ({
  api: { post: vi.fn() },
  auth: { signedIn: true, session: { username: "pat" }, isAuthenticated: () => auth.signedIn },
}));
vi.mock("@/lib/api", () => ({ api, "codigoDe": () => "link-invalid", refreshSession: vi.fn() }));
vi.mock("@/store/auth.store", () => ({ useAuthStore: (sel: (s: typeof auth) => unknown) => sel(auth) }));

const { default: ConfirmEmail } = await import("./ConfirmEmail");
const show = () => render(<MemoryRouter><ConfirmEmail /></MemoryRouter>);

beforeEach(() => {
  window.location.hash = "#tok";
  auth.signedIn = true;
  api.post.mockResolvedValue({ data: { email: "pat@example.com" } });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("confirm email", () => {
  it("confirms only when the button is pressed", async () => {
    show();
    expect(api.post).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Confirm my email" }));
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/api/v1/auth/confirm-email", { token: "tok" }, true));
    expect(await screen.findByText("pat@example.com is confirmed.")).toBeTruthy();
  });

  it("asks to sign in first", () => {
    auth.signedIn = false;
    show();
    expect(screen.queryByRole("button", { name: "Confirm my email" })).toBeNull();
    expect(screen.getByText(/Sign in to the account/)).toBeTruthy();
  });

  it("says when the link does not work", async () => {
    api.post.mockRejectedValue(new Error("nope"));
    show();
    fireEvent.click(screen.getByRole("button", { name: "Confirm my email" }));
    expect((await screen.findByRole("alert")).textContent).toContain("no longer works");
  });
});
