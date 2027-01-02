import { afterEach, describe, expect, it, vi, beforeEach } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";

/**
 * Every new screen, mounted once with data in the stores.
 *
 * There is a class of bug here that nothing else in this project can see: a
 * zustand selector that derives — `.map()`, `.filter()`, an object literal —
 * returns a new reference every call, and the store re-renders forever. It
 * type-checks, it builds, and every unit test passes; the only thing that
 * catches it is mounting the component with something in the store.
 *
 * It has now shipped twice. This is the cheapest guard against a third.
 */

// `restoreMocks: true` en la configuración desarma estos mocks después del
// primer test, y entonces `api.get` devuelve `undefined`. Una pantalla que
// hace `await` dentro de un `try` no se entera; una que encadena `.then` casta
// con un TypeError que no habla de lo que se está comprobando. Se rearman en
// `beforeEach`, abajo.
const { api } = vi.hoisted(() => ({
  api: {
    get: vi.fn(), post: vi.fn(), patch: vi.fn(), delete: vi.fn(), postForm: vi.fn(),
  },
}));
vi.mock("@/lib/api", () => ({ api, apiUrl: (p: string) => `http://localhost${p}` }));
vi.mock("@/components/chat/ChannelView", () => ({ default: () => null }));
vi.mock("@/components/DMThread", () => ({ default: () => null }));
vi.mock("@/components/ItemCalendar", () => ({ default: () => null }));

const { MemoryRouter } = await import("react-router-dom");
const { useTasksStore } = await import("@/store/tasks.store");
const { useOrgsStore } = await import("@/store/orgs.store");
const { useAuthStore } = await import("@/store/auth.store");
const { PromptProvider } = await import("@/components/PromptDialog");
const { ConfirmProvider } = await import("@/components/ConfirmDialog");
const { SidebarProvider } = await import("@/components/ui/sidebar");

const arbol = [
  {
    id: "sp-1", orgId: "org-1", name: "Uno", color: "#888",
    folders: [{ id: "fo-1", name: "Carpeta", folders: [], lists: [] }],
    lists: [{ id: "li-1", name: "Lista", taskCount: 9, openCount: 1 }],
  },
];

beforeEach(() => {
  api.get.mockResolvedValue({ success: true, data: [] });
  api.post.mockResolvedValue({ success: true });
  api.patch.mockResolvedValue({ success: true });
  api.delete.mockResolvedValue({ success: true });
  useTasksStore.setState({ tree: arbol, loadingTree: false, error: null } as never);
  useOrgsStore.setState({
    orgs: [{ id: "org-1", name: "Uno", slug: "uno", role: "admin", memberCount: 3 }],
    currentOrgId: "org-1",
    rights: { "org-1": { manage: true, writeSkills: true, delete: false, tabs: ["members", "invites", "general"] } },
  } as never);
  useAuthStore.setState({
    session: { id: "u-1", username: "ana", superadmin: false },
    accessToken: "t",
  } as never);
});
afterEach(cleanup);

// Con `SidebarProvider` porque en la app **todas** estas pantallas se pintan
// dentro de él —`AppLayout` lo envuelve todo— y alguna ya lee su contexto. Un
// fixture que las monta sueltas prueba un montaje que no existe.
const montar = (el: React.ReactNode) =>
  render(
    <MemoryRouter>
      <ConfirmProvider>
        <PromptProvider>
          <SidebarProvider>{el}</SidebarProvider>
        </PromptProvider>
      </ConfirmProvider>
    </MemoryRouter>,
  );

describe("las pantallas nuevas se montan sin renderizar en bucle", () => {
  it("Canales", async () => {
    // Con el panel de Comunicación al lado, como en la app: la lista de
    // canales vive ahí desde el 12-oct-2026, y es la que lee los stores.
    const { default: Channels } = await import("@/pages/Channels");
    const { default: CommsPanel } = await import("@/components/sidebar/panels/CommsPanel");
    montar(<><CommsPanel /><Channels /></>);
    await waitFor(() => expect(document.body.textContent).toContain("Channels"));
    expect(document.body.textContent).toContain("Uno");
  });

  it("Directos", async () => {
    const { default: DirectMessages } = await import("@/pages/DirectMessages");
    const { default: CommsPanel } = await import("@/components/sidebar/panels/CommsPanel");
    montar(<><CommsPanel /><DirectMessages /></>);
    await waitFor(() => expect(document.body.textContent).toContain("Direct messages"));
  });

  it("Organización", async () => {
    const { default: OrganizationSettings } = await import("@/pages/OrganizationSettings");
    montar(<OrganizationSettings />);
    await waitFor(() => expect(document.body.textContent).toContain("Members"));
  });

  it("Resumen", async () => {
    const { default: Overview } = await import("@/pages/Overview");
    montar(<Overview />);
    await waitFor(() => expect(document.body.textContent).toContain("Open reports"));
  });

  it("Servidores, sin el cascarón que traía de cuando era la app entera", async () => {
    const { default: Dashboard } = await import("@/pages/Dashboard");
    montar(<Dashboard />);
    await waitFor(() => expect(document.body.textContent).toContain("Servers"));
    // Su propio menú de cuenta se fue al pie del sidebar: tener dos sitios
    // desde los que cerrar sesión es tener uno de más.
    expect(document.body.textContent).not.toContain("Sign out");
    // Y el resumen de pendientes que iba encima ahora es la pantalla Resumen.
    expect(document.body.textContent).not.toContain("VPS Control Plane");
  });

  it("el árbol de espacios", async () => {
    const { default: SpacesNavigator } = await import("@/components/tree/SpacesNavigator");
    montar(<SpacesNavigator />);
    await waitFor(() => expect(document.body.textContent).toContain("Uno"));
  });

  it("el árbol cuenta lo que queda, que es lo que enseña «Mi trabajo»", async () => {
    const { default: SpacesNavigator } = await import("@/components/tree/SpacesNavigator");
    montar(<SpacesNavigator />);
    // Nueve tareas vivas, una abierta. El árbol decía 9 y la pantalla de al
    // lado 1, sin que nada explicara la diferencia.
    const badge = await screen.findByTitle("1 open · 9 in total");
    expect(badge.textContent).toBe("1");
  });
});

describe("el sidebar", () => {
  it("la organización va en el riel, y se nombra una sola vez en el panel", async () => {
    const { default: AppSidebar } = await import("@/components/AppSidebar");
    const { container } = montar(
      <SidebarProvider>
        <AppSidebar />
      </SidebarProvider>,
    );
    // Abajo del riel, con su nombre para quien no ve el icono: es el sitio
    // donde se encuentran la navegación y los ajustes, y no ninguno de los dos.
    await waitFor(() => expect(screen.getByRole("button", { name: "Organization" })).toBeTruthy());
    // El panel de Trabajo abre con el resumen, y «Tareas» no compite con el
    // árbol de espacios: los espacios *son* esa navegación.
    expect(container.textContent).toContain("Overview");
    expect(container.textContent).not.toContain("Tasks");
    // La organización se nombra **una** vez: el selector de la cabecera del
    // panel. El botón del riel no lleva texto visible, sólo su nombre.
    expect(container.textContent!.match(/Uno/g)?.length).toBe(1);
    // Y esa única fila lleva la seña. Sin espacios en la cuenta: el sidebar
    // vuelve a pedir el árbol al montarse y aquí la api contesta vacío.
    expect(container.textContent).toContain("admin · 3 members");
  });
});
