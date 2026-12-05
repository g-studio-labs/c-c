import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

const platform = vi.hoisted(() => ({ isTauri: false }));
vi.mock("@/lib/platform", () => ({
  get isTauri() {
    return platform.isTauri;
  },
  isWebBuild: true,
}));

const { default: InstallAppCard } = await import("@/components/InstallAppCard");

const DESKTOP = "Mozilla/5.0 (X11; Linux x86_64) Chrome/120";
const PHONE = "Mozilla/5.0 (Linux; Android 14; Pixel 8) Chrome/120 Mobile";

function setUA(ua: string) {
  Object.defineProperty(navigator, "userAgent", { value: ua, configurable: true });
}
const mount = () =>
  render(
    <MemoryRouter>
      <InstallAppCard />
    </MemoryRouter>,
  );

beforeEach(() => {
  localStorage.clear();
  platform.isTauri = false;
  setUA(DESKTOP);
});
afterEach(cleanup);

describe("la tarjeta «Instala cac en tu computadora»", () => {
  it("sale en la web de escritorio y ofrece el sistema de quien mira", () => {
    mount();
    expect(screen.getAllByText(/Instala cac en tu computadora|Install cac on your computer/).length).toBeGreaterThan(0);
    expect(screen.getByRole("link", { name: /Linux/ }).getAttribute("href")).toBe("/download");
  });

  it("no sale dentro de Tauri", () => {
    platform.isTauri = true;
    mount();
    expect(screen.queryByRole("region")).toBeNull();
  });

  it("no sale en un teléfono", () => {
    setUA(PHONE);
    mount();
    expect(screen.queryByRole("region")).toBeNull();
  });

  it("«No, gracias» la oculta y no vuelve a salir", () => {
    const first = mount();
    fireEvent.click(screen.getByRole("button", { name: /No, gracias|No, thanks/ }));
    expect(screen.queryByRole("region")).toBeNull();
    first.unmount();
    mount();
    expect(screen.queryByRole("region")).toBeNull();
  });
});
