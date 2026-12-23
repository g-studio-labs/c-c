import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

import { ConfirmProvider } from "@/components/ConfirmDialog";

const get = vi.fn<(p: string) => Promise<unknown>>();
const remove = vi.fn<(p: string) => Promise<unknown>>(async () => ({ success: true }));
vi.mock("@/lib/api", () => ({
  api: { get: (p: string) => get(p), delete: (p: string) => remove(p) },
}));
const renewPush = vi.fn<(userId: string) => Promise<void>>(async () => {});
vi.mock("@/lib/push", () => ({ renewPush: (userId: string) => renewPush(userId) }));
vi.mock("@/lib/platform", async (original) => ({ ...(await original<object>()), isWebBuild: true }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const { default: Devices } = await import("@/pages/Devices");
const { useAuthStore } = await import("@/store/auth.store");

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
    renewPush.mockClear();
    useAuthStore.setState({ session: { id: "u-ana", username: "ana" } } as never);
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

  // The server drops subscriptions it cannot tie to a session, the closer's own
  // among them; sending it again is what keeps its notifications.
  it.each([
    ["one", /^(sign out|cerrar sesión)$/i, () => rows().then(([, other]) => within(other!).getByRole("button"))],
    ["the others", /all other devices|las demás sesiones/i, () => screen.findByRole("button", { name: /all other devices|las demás sesiones/i })],
  ])("sends its push subscription again after closing %s", async (_, confirmName, button) => {
    show();
    fireEvent.click(await button());
    expect(renewPush).not.toHaveBeenCalled();
    await answer(confirmName);
    await waitFor(() => expect(renewPush).toHaveBeenCalledWith("u-ana"));
    expect(remove.mock.invocationCallOrder[0]).toBeLessThan(renewPush.mock.invocationCallOrder[0]!);
  });

  it("does not send it again when nothing was closed", async () => {
    remove.mockImplementationOnce(async () => {
      throw new Error("nope");
    });
    show();
    const [, other] = await rows();
    fireEvent.click(within(other!).getByRole("button"));
    await answer(/^(sign out|cerrar sesión)$/i);
    await waitFor(() => expect(get).toHaveBeenCalledTimes(2));
    expect(renewPush).not.toHaveBeenCalled();
  });

  // A passkey on the lost device would sign in again: closing does not remove it.
  it.each([
    ["one", () => rows().then(([, other]) => within(other!).getByRole("button"))],
    ["the others", () => screen.findByRole("button", { name: /all other devices|las demás sesiones/i })],
  ])("says that passkeys stay when closing %s", async (_, button) => {
    show();
    fireEvent.click(await button());
    expect((await screen.findByRole("dialog")).textContent).toMatch(/passkeys/i);
  });
});
