import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/**
 * The form. Keeping the new session instead of renewing with the revoked one
 * is of the core (`change_password`). Breakages it catches: closing the dialog
 * when it was refused; not saying why.
 */
const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask }));
const { toast } = vi.hoisted(() => ({ toast: { success: vi.fn(), warning: vi.fn() } }));
vi.mock("sonner", () => ({ toast }));

const { ChangePasswordForm } = await import("./ChangePassword");

beforeEach(() => void ask.mockReset());
afterEach(cleanup);

function cambiar() {
  const [actual, nueva, otra] = Array.from(document.querySelectorAll("input"));
  fireEvent.change(actual, { target: { value: "vieja-clave" } });
  fireEvent.change(nueva, { target: { value: "nueva-clave-larga" } });
  fireEvent.change(otra, { target: { value: "nueva-clave-larga" } });
  const botones = screen.getAllByRole("button");
  fireEvent.click(botones[botones.length - 1]);
}

describe("cambiar la contraseña", () => {
  it("la manda y cierra", async () => {
    ask.mockResolvedValue(true);
    const onDone = vi.fn();
    render(<ChangePasswordForm onDone={onDone} />);
    cambiar();
    await waitFor(() => expect(onDone).toHaveBeenCalled());
    expect(ask).toHaveBeenCalledWith({ ask: "changePassword", current: "vieja-clave", next: "nueva-clave-larga" });
  });

  // Breakage: saying only that it changed, when they will have to sign in again.
  it("says so when the new session could not be stored", async () => {
    ask.mockResolvedValue(false);
    render(<ChangePasswordForm />);
    cambiar();
    await waitFor(() => expect(toast.warning).toHaveBeenCalledWith(expect.stringMatching(/sign in again/i)));
  });

  it("si no se pudo dice por qué y no cierra", async () => {
    ask.mockRejectedValue(new Error("no es ésa"));
    const onDone = vi.fn();
    render(<ChangePasswordForm onDone={onDone} />);
    cambiar();
    expect(await screen.findByText("no es ésa")).toBeTruthy();
    expect(onDone).not.toHaveBeenCalled();
  });

  // Changing the password leaves passkeys working, and whoever changes it
  // because someone else got in has to be told.
  it("says that passkeys keep working", () => {
    render(<ChangePasswordForm />);
    expect(screen.getByText(/passkeys/i)).toBeTruthy();
  });
});
