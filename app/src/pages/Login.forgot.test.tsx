import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

/**
 * «¿Olvidaste tu contraseña?» en el login: un campo, prerrellenado con el
 * usuario si ya se escribió, y la misma respuesta exista o no la cuenta.
 * Mutantes: no prerrellenar; decir algo distinto según exista; tragarse el
 * error de «sin correo configurado».
 */
const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask }));
vi.mock("@/hooks/use-auth", () => ({ useAuth: () => ({ login: vi.fn() }) }));

const { default: Login } = await import("./Login");
const { useAuthStore } = await import("@/store/auth.store");

const montar = () =>
  render(
    <MemoryRouter initialEntries={["/login"]}>
      <Login />
    </MemoryRouter>,
  );

beforeEach(() => {
  ask.mockReset();
  useAuthStore.setState({ accessToken: null, session: null } as never);
});
afterEach(cleanup);

describe("olvidé mi contraseña", () => {
  it("pide el enlace con lo ya escrito y contesta igual exista o no", async () => {
    ask.mockResolvedValue(null);
    montar();
    fireEvent.change(document.querySelector("#username")!, { target: { value: "ana" } });
    fireEvent.click(screen.getByRole("button", { name: "Forgot your password?" }));
    const campo = screen.getByLabelText("Username or email") as HTMLInputElement;
    expect(campo.value).toBe("ana");
    fireEvent.click(screen.getByRole("button", { name: "Send the link" }));
    expect(await screen.findByText(/If there is an account with that username or email/)).toBeTruthy();
    expect(ask).toHaveBeenCalledWith({ ask: "forgotPassword", login: "ana", locale: "en" });

    fireEvent.click(screen.getByRole("button", { name: "Back to sign in" }));
    expect(document.querySelector("#password")).toBeTruthy();
  });

  it("sin correo en el servidor, lo dice", async () => {
    ask.mockRejectedValue(Object.assign(new Error("email-off"), { code: "email-off" }));
    montar();
    fireEvent.click(screen.getByRole("button", { name: "Forgot your password?" }));
    fireEvent.change(screen.getByLabelText("Username or email"), { target: { value: "ana@x.io" } });
    fireEvent.click(screen.getByRole("button", { name: "Send the link" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/doesn't have email set up/);
  });
});
