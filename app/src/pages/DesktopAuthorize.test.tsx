import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

/**
 * A donde abre la app de escritorio para entrar con el navegador. Lo que se fija:
 *
 * 1. Enseña el equipo y el sistema que da `inspect`, y no aprueba al montarse.
 * 2. `approve` manda exactamente {requestId, username, password}.
 * 3. Sólo navega a una redirección de loopback que case con el patrón.
 * 4. Los campos llevan el `autocomplete` con el que 1Password rellena.
 * 5. Un pedido caducado o desconocido enseña el aviso y no el formulario.
 * 6. El `#` se borra de la barra.
 */
const { post } = vi.hoisted(() => ({ post: vi.fn() }));
vi.mock("@/lib/api", () => ({
  api: { post, get: vi.fn(), delete: vi.fn() },
  apiUrl: (p: string) => p,
  codigoDe: (e: unknown) => (e as { code?: string })?.code ?? "",
}));

const { default: DesktopAuthorize } = await import("./DesktopAuthorize");

const info = (status = "pending") => ({
  success: true,
  data: { deviceName: "portatil-de-caro", deviceOs: "linux", appVersion: "0.1.12", createdAt: "x", expiresAt: "y", status },
});
const apiError = (code: string) => Object.assign(new Error(code), { code });

const realLocation = window.location;
const replace = vi.fn();
let replaceState: ReturnType<typeof vi.spyOn>;

const montar = () =>
  render(
    <MemoryRouter>
      <DesktopAuthorize />
    </MemoryRouter>,
  );

const fill = (label: RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const autorizar = () => screen.getByRole("button", { name: /Authorize and return to the app/ }) as HTMLButtonElement;

beforeEach(() => {
  post.mockReset();
  replace.mockReset();
  replaceState = vi.spyOn(window.history, "replaceState").mockImplementation(() => {});
  Object.defineProperty(window, "location", {
    configurable: true,
    value: { hash: "#req-1", pathname: "/app/desktop-authorize", search: "", replace },
  });
});
afterEach(() => {
  cleanup();
  Object.defineProperty(window, "location", { configurable: true, value: realLocation });
});

describe("autorizar la app de escritorio", () => {
  it("enseña el equipo y no aprueba nada al montarse", async () => {
    post.mockResolvedValue(info());
    montar();
    await screen.findByText(/portatil-de-caro/);
    expect(screen.getByText(/linux/)).toBeTruthy();
    expect(post).toHaveBeenCalledTimes(1);
    expect(post).toHaveBeenCalledWith("/api/v1/auth/desktop/inspect", { requestId: "req-1" }, false);
    expect(post.mock.calls.some(([p]) => String(p).endsWith("/approve"))).toBe(false);
  });

  it("borra el id de la barra", async () => {
    post.mockResolvedValue(info());
    montar();
    await screen.findByText(/portatil-de-caro/);
    expect(replaceState).toHaveBeenCalledWith(null, "", "/app/desktop-authorize");
  });

  it("los campos llevan el autocomplete con el que 1Password rellena", async () => {
    post.mockResolvedValue(info());
    montar();
    await screen.findByText(/portatil-de-caro/);
    expect(screen.getByLabelText(/Username/).getAttribute("autocomplete")).toBe("username");
    expect(screen.getByLabelText(/Password/).getAttribute("autocomplete")).toBe("current-password");
  });

  it("aprueba con exactamente id, usuario y contraseña, y vuelve al loopback", async () => {
    const redirect = "http://127.0.0.1:49152/callback?code=c&state=s";
    post.mockImplementation(async (path: string) => (path.endsWith("/inspect") ? info() : { success: true, data: { redirect } }));
    montar();
    await screen.findByText(/portatil-de-caro/);
    expect(autorizar().disabled).toBe(true);
    fill(/Username/, "caro");
    fill(/Password/, "una-clave-larga");
    fireEvent.click(autorizar());
    await waitFor(() => expect(replace).toHaveBeenCalledWith(redirect));
    expect(post).toHaveBeenLastCalledWith(
      "/api/v1/auth/desktop/approve",
      { requestId: "req-1", username: "caro", password: "una-clave-larga" },
      false,
    );
  });

  it("no sigue una redirección que no es el loopback de la app", async () => {
    for (const evil of [
      "https://evil.example/callback?code=c",
      "http://localhost:49152/callback?code=c",
      "http://127.0.0.1:49152.evil.example/callback?code=c",
      "http://127.0.0.1:49152/other?code=c",
    ]) {
      post.mockImplementation(async (path: string) => (path.endsWith("/inspect") ? info() : { success: true, data: { redirect: evil } }));
      montar();
      await screen.findByText(/portatil-de-caro/);
      fill(/Username/, "caro");
      fill(/Password/, "una-clave-larga");
      fireEvent.click(autorizar());
      await screen.findByRole("alert");
      expect(replace).not.toHaveBeenCalled();
      cleanup();
    }
  });

  it("un pedido caducado enseña el aviso y no el formulario", async () => {
    post.mockResolvedValue(info("expired"));
    montar();
    expect(await screen.findByText(/This request expired/)).toBeTruthy();
    expect(screen.queryByLabelText(/Password/)).toBeNull();
  });

  it("un pedido ya autorizado dice eso, no que caducó", async () => {
    post.mockResolvedValue(info("approved"));
    montar();
    expect(await screen.findByText(/This request was already authorized/)).toBeTruthy();
    expect(screen.queryByText(/This request expired/)).toBeNull();
    expect(screen.queryByLabelText(/Password/)).toBeNull();
  });

  it("un pedido desconocido enseña el aviso y no el formulario", async () => {
    post.mockRejectedValue(apiError("request-unknown"));
    montar();
    expect(await screen.findByText(/This request expired/)).toBeTruthy();
    expect(screen.queryByLabelText(/Password/)).toBeNull();
  });

  it("sin id en la URL no pregunta nada y dice que no vale", async () => {
    Object.defineProperty(window, "location", {
      configurable: true,
      value: { hash: "", pathname: "/app/desktop-authorize", search: "", replace },
    });
    montar();
    expect(await screen.findByText(/This request expired/)).toBeTruthy();
    expect(post).not.toHaveBeenCalled();
  });

  it("si al aprobar el pedido ya caducó, cambia el formulario por el aviso", async () => {
    post.mockImplementation(async (path: string) => {
      if (path.endsWith("/inspect")) return info();
      throw apiError("request-expired");
    });
    montar();
    await screen.findByText(/portatil-de-caro/);
    fill(/Username/, "caro");
    fill(/Password/, "una-clave-larga");
    fireEvent.click(autorizar());
    expect(await screen.findByText(/This request expired/)).toBeTruthy();
    expect(screen.queryByLabelText(/Password/)).toBeNull();
  });
});
