import { describe, expect, it, vi, beforeEach, afterEach } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

/**
 * The open channel lives in the address: a channel you are reading is a place
 * you can link to and come back to, which it was not while it lived in a store.
 * That it is in front is said by `ChannelView` (`ChannelView.front.test.tsx`).
 */

vi.mock("@/lib/api", () => ({
  api: { get: vi.fn(), post: vi.fn(), patch: vi.fn(), delete: vi.fn(), postForm: vi.fn() },
  apiUrl: (p: string) => `http://localhost${p}`,
}));
vi.mock("@/components/chat/ChannelView", () => ({
  default: ({ spaceName }: { spaceName: string }) => <div>viendo {spaceName}</div>,
}));

const { MemoryRouter } = await import("react-router-dom");
const { default: Channels } = await import("@/pages/Channels");
const { useTasksStore } = await import("@/store/tasks.store");

const arbol = [
  { id: "sp-1", orgId: "o", name: "Uno", color: "#888", folders: [], lists: [] },
  { id: "sp-2", orgId: "o", name: "Dos", color: "#888", folders: [], lists: [] },
];

beforeEach(() => {
  useTasksStore.setState({ tree: arbol } as never);
});
afterEach(cleanup);

// `SidebarProvider` porque la pantalla vive dentro del armazón —`AppLayout` lo
// envuelve todo— y encoge el rail cuando alguien comparte pantalla.
const { SidebarProvider } = await import("@/components/ui/sidebar");

const montar = (url: string) =>
  render(
    <MemoryRouter initialEntries={[url]}>
      <SidebarProvider>
        <Channels />
      </SidebarProvider>
    </MemoryRouter>,
  );

describe("la pantalla de canales", () => {
  it("abre el canal que dice la dirección", () => {
    montar("/chat?space=sp-2");
    expect(screen.getByText("viendo Dos")).toBeTruthy();
  });

  it("sin canal en la dirección abre el primero, en vez de no enseñar nada", () => {
    montar("/chat");
    expect(screen.getByText("viendo Uno")).toBeTruthy();
  });
});
