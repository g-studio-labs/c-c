import { beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/**
 * Editing your own data. What is read again after saving is of the core
 * (`update_profile`); here, what the screen sends. Breakage it catches: saving
 * something else than what was written.
 */
const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));
vi.mock("@/store/auth.store", () => ({
  useAuthStore: (sel: (s: unknown) => unknown) =>
    sel({ session: { id: "u", username: "rvolkov", name: "Romanshk", email: "r@x.com" } }),
}));

const { default: Profile } = await import("@/pages/Profile");

describe("el perfil", () => {
  beforeEach(() => {
    cleanup();
    ask.mockReset().mockResolvedValue(null);
  });

  it("llega con lo que ya tienes puesto", () => {
    render(<Profile />);
    expect((screen.getByLabelText(/nombre|name/i) as HTMLInputElement).value).toBe("Romanshk");
  });

  it("guarda el nombre, y el correo como estaba", async () => {
    render(<Profile />);
    fireEvent.change(screen.getByLabelText(/nombre|name/i), { target: { value: "Romanshk Volkov" } });
    fireEvent.click(screen.getByRole("button", { name: /guardar|save/i }));
    await waitFor(() => expect(ask).toHaveBeenCalledWith({ ask: "updateProfile", name: "Romanshk Volkov", email: "r@x.com" }));
  });
});
