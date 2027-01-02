import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => vi.fn(async () => true) }));
vi.mock("sonner", () => ({ toast: { info: vi.fn(), error: vi.fn(), success: vi.fn() } }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@/lib/api", () => ({
  api: { get: vi.fn(async () => ({ success: true, data: [] })), post: vi.fn(), delete: vi.fn() },
  apiUrl: (p: string) => `https://cac.example${p}`,
  codigoDe: () => "",
}));

import GuestInviteDialog from "@/components/voice/GuestInviteDialog";
import { useCalls } from "@/store/calls.store";
import { toast } from "sonner";

afterEach(cleanup);

const invite = {
  id: "inv-9", orgId: "org-1", spaceId: "esp-1", title: "Con el cliente", createdBy: "u-ana",
  expiresAt: "2026-10-09T00:00:00Z", maxGuests: 0, link: "inv-9.firma", occupants: [],
};
const create = vi.fn(async () => invite as never);
const inviteFromCall = vi.fn(async () => ({ invite, movedWithMe: 2 }) as never);

beforeEach(() => {
  inviteFromCall.mockClear();
  create.mockClear();
  vi.mocked(toast.info).mockClear();
  Object.assign(navigator, { clipboard: { writeText: vi.fn(async () => {}) } });
  useCalls.setState({
    bySpace: {},
    load: vi.fn(async () => {}),
    create,
    inviteFromCall,
  });
});

// Desde la llamada del canal, crear el enlace **muda la llamada**: un invitado
// no puede entrar a la sala del canal, así que la conversación se va entera a
// la reunión. A quienes estaban ya no se les llama para que te sigan: se
// vienen solos (lo hace el servidor con `moveCall`; ver call_move_test.go).
describe("invitar por enlace desde la llamada", () => {
  it("muda la llamada entera y dice cuántos vienen", async () => {
    render(
      <MemoryRouter>
        <GuestInviteDialog open onOpenChange={() => {}} orgId="org-1" spaceId="esp-1" fromCall />
      </MemoryRouter>,
    );
    fireEvent.change(screen.getByLabelText("What it's about"), { target: { value: "Con el cliente" } });
    fireEvent.click(screen.getByRole("button", { name: /Create link and move/ }));
    await vi.waitFor(() => expect(toast.info).toHaveBeenCalledWith(expect.stringContaining("2")));
    expect(inviteFromCall).toHaveBeenCalledWith("Con el cliente", expect.any(Number));
    expect(create).not.toHaveBeenCalled();
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith("https://cac.example/app/join#inv-9.firma");
  });

  // Sin venir de una llamada, sólo crea y copia: no saca a nadie de ningún sitio.
  it("desde la cabecera del canal no muda nada", async () => {
    render(
      <MemoryRouter>
        <GuestInviteDialog open onOpenChange={() => {}} orgId="org-1" spaceId="esp-1" />
      </MemoryRouter>,
    );
    fireEvent.change(screen.getByLabelText("What it's about"), { target: { value: "Con el cliente" } });
    fireEvent.click(screen.getByRole("button", { name: /^Create link$/ }));
    await vi.waitFor(() => expect(navigator.clipboard.writeText).toHaveBeenCalled());
    expect(create).toHaveBeenCalledTimes(1);
    expect(inviteFromCall).not.toHaveBeenCalled();
  });
});

/**
 * El portapapeles se pide **en el clic**, antes de que la invitación exista.
 *
 * Pedir primero el enlace al servidor y copiarlo después pierde el gesto, y
 * WebKit (el webview de Linux, Safari) lo rechaza con `NotAllowedError`: el
 * enlace no se copiaba (8-oct-2026). Aquí `create` se queda pendiente a
 * propósito y se comprueba que la escritura ya se pidió.
 */
describe("copiar el enlace sin perder el clic", () => {
  it("pide el portapapeles antes de tener la invitación, y le da el enlace al llegar", async () => {
    const escritos: Promise<string>[] = [];
    class FakeItem {
      constructor(public items: Record<string, Promise<Blob>>) {}
    }
    vi.stubGlobal("ClipboardItem", FakeItem);
    Object.assign(navigator, {
      clipboard: {
        write: vi.fn(async (items: FakeItem[]) => {
          escritos.push(items[0].items["text/plain"].then((b) => b.text()));
        }),
      },
    });
    let crear!: (v: unknown) => void;
    useCalls.setState({ create: vi.fn(() => new Promise((r) => (crear = r))) as never });
    render(
      <MemoryRouter>
        <GuestInviteDialog open onOpenChange={() => {}} orgId="org-1" spaceId="esp-1" />
      </MemoryRouter>,
    );
    fireEvent.change(screen.getByLabelText("What it's about"), { target: { value: "Con el cliente" } });
    fireEvent.click(screen.getByRole("button", { name: /^Create link$/ }));
    // La invitación todavía no existe, y la escritura ya está pedida.
    expect(navigator.clipboard.write).toHaveBeenCalledTimes(1);
    crear({
      id: "inv-9", orgId: "org-1", spaceId: "esp-1", title: "Con el cliente", createdBy: "u-ana",
      expiresAt: "2026-10-09T00:00:00Z", maxGuests: 0, link: "inv-9.firma", occupants: [],
    });
    expect(await escritos[0]).toBe("https://cac.example/app/join#inv-9.firma");
    vi.unstubAllGlobals();
  });
});
