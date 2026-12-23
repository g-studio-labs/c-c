import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

import { ConfirmProvider } from "@/components/ConfirmDialog";

const get = vi.fn<(p: string) => Promise<unknown>>();
const remove = vi.fn<(p: string) => Promise<unknown>>(async () => ({ success: true }));
vi.mock("@/lib/api", () => ({
  api: { get: (p: string) => get(p), delete: (p: string) => remove(p) },
}));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const { default: Devices } = await import("@/pages/Devices");

const device = (id: string, over: Record<string, unknown> = {}) => ({
  id,
  kind: "web",
  deviceName: "Firefox",
  deviceOs: "linux",
  version: "152",
  signedInAt: "2026-12-21T02:00:00Z",
  lastUsedAt: "2026-12-22T10:00:00Z",
  current: false,
  ...over,
});

const show = () => render(<ConfirmProvider><Devices /></ConfirmProvider>);
const rows = () => screen.findAllByRole("listitem");
const answer = async (name: RegExp) => {
  const dialog = await screen.findByRole("dialog");
  fireEvent.click(within(dialog).getByRole("button", { name }));
};

describe("devices", () => {
  beforeEach(() => {
    get.mockReset();
    get.mockResolvedValue({
      data: [device("here", { current: true }), device("there", { deviceName: "Chrome" })],
    });
    remove.mockClear();
  });
  afterEach(cleanup);

  it("marks this device and offers to close only the others", async () => {
    show();
    const [mine, other] = await rows();
    expect(within(mine!).getByText(/this device|este dispositivo/i)).toBeTruthy();
    expect(within(mine!).queryByRole("button")).toBeNull();
    expect(within(other!).getByRole("button")).toBeTruthy();
    expect(other!.textContent).toContain("Web · Linux · 152");
  });

  it("does not say Android twice", async () => {
    get.mockResolvedValue({
      data: [device("a", { kind: "android", deviceName: "Pixel", deviceOs: "android", version: "1" })],
    });
    show();
    expect((await rows())[0]!.textContent).toContain("PixelAndroid · 1");
  });

  it("names a session that told nothing as unknown", async () => {
    get.mockResolvedValue({ data: [device("old", { kind: "", deviceName: "", deviceOs: "", version: "" })] });
    show();
    expect((await rows())[0]!.textContent).toMatch(/unknown device|dispositivo desconocido/i);
  });

  it("asks before closing one, and reads the list again", async () => {
    show();
    const [, other] = await rows();
    fireEvent.click(within(other!).getByRole("button"));
    await answer(/cancel/i);
    expect(remove).not.toHaveBeenCalled();

    fireEvent.click(within(other!).getByRole("button"));
    await answer(/^(sign out|cerrar sesión)$/i);
    await waitFor(() => expect(remove).toHaveBeenCalledWith("/api/v1/auth/sessions/there"));
    await waitFor(() => expect(get).toHaveBeenCalledTimes(2));
  });

  it("closes all the others at once", async () => {
    show();
    await rows();
    fireEvent.click(screen.getByRole("button", { name: /all other devices|las demás sesiones/i }));
    await answer(/all other devices|las demás sesiones/i);
    await waitFor(() => expect(remove).toHaveBeenCalledWith("/api/v1/auth/sessions"));
  });

  it("says that the list failed and asks again", async () => {
    get.mockRejectedValueOnce(new Error("boom"));
    show();
    const alert = await screen.findByRole("alert");
    fireEvent.click(within(alert).getByRole("button"));
    expect(await rows()).toHaveLength(2);
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
