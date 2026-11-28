import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

/**
 * Un enlace a una subpágina de doc abre esa subpágina (command-and-control-582).
 * Rotura que atrapa: restaurar el último lugar de la org a la que lleva el
 * enlace (su lista y su documento) por encima de lo que el enlace abrió, o
 * perder `page` al leer la URL.
 */

const { api } = vi.hoisted(() => ({
  api: { get: vi.fn(), post: vi.fn(), patch: vi.fn(), delete: vi.fn(), postForm: vi.fn() },
}));
vi.mock("@/lib/api", () => ({ api, apiUrl: (p: string) => `http://localhost${p}` }));
vi.mock("@/components/ItemCalendar", () => ({ default: () => null }));
vi.mock("@/components/docs/DocTabs", () => ({ default: () => null }));

const { default: Tasks } = await import("./Tasks");
const { useTasksStore } = await import("@/store/tasks.store");
const { useDocPages } = await import("@/store/doc-pages.store");
const { useOrgsStore } = await import("@/store/orgs.store");
const { usePlacesStore } = await import("@/store/places.store");
const { installOrgSwitch } = await import("@/store/org-switch");
const { PromptProvider } = await import("@/components/PromptDialog");
const { ConfirmProvider } = await import("@/components/ConfirmDialog");

installOrgSwitch();

beforeEach(() => {
  api.get.mockImplementation(async (url: string) => {
    if (url.startsWith("/api/v1/docs/space/sp-b/pages/"))
      return { success: true, data: { page: { id: "pg-1" } } };
    if (url.startsWith("/api/v1/docs/space/sp-b/pages")) return { success: true, data: [] };
    if (url.startsWith("/api/v1/docs/space/sp-b"))
      return { success: true, data: { doc: null, tabs: [], decisions: [], attachments: [], orgId: "org-b" } };
    if (url.startsWith("/api/v1/docs/space/sp-old"))
      return { success: true, data: { doc: null, tabs: [], decisions: [], attachments: [], orgId: "org-b" } };
    return { success: true, data: [] };
  });
  useOrgsStore.setState({ orgs: [{ id: "org-a", name: "A" }, { id: "org-b", name: "B" }], currentOrgId: "org-a" } as never);
  useTasksStore.setState({ openTaskId: null, detail: null, activeDoc: null, activeListId: null });
  useDocPages.setState({ shownTab: "overview", activePageId: null, owner: null });
  usePlacesStore.setState({
    byOrg: { "org-b": { listId: "list-old", doc: { kind: "space", id: "sp-old", name: "Vieja" } } },
  });
});
afterEach(cleanup);

const abrir = (entry: string) =>
  render(
    <ConfirmProvider>
      <PromptProvider>
        <MemoryRouter initialEntries={[entry]}>
          <Tasks />
        </MemoryRouter>
      </PromptProvider>
    </ConfirmProvider>,
  );

describe("un enlace a una subpágina", () => {
  it("desde otra organización abre la subpágina, no el último lugar de la org del enlace", async () => {
    abrir("/tasks?doc=space:sp-b&page=pg-1");
    await waitFor(() => expect(useOrgsStore.getState().currentOrgId).toBe("org-b"));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(useTasksStore.getState().activeDoc?.id).toBe("sp-b");
    expect(useDocPages.getState().activePageId).toBe("pg-1");
  });

  it("recién arrancada, sin organización todavía, y luego llega la organización", async () => {
    useOrgsStore.setState({ currentOrgId: null } as never);
    abrir("/tasks?doc=space:sp-b&page=pg-1");
    await act(async () => {
      useOrgsStore.setState({ currentOrgId: "org-b" } as never);
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(useTasksStore.getState().activeDoc?.id).toBe("sp-b");
    expect(useDocPages.getState().activePageId).toBe("pg-1");
  });
});
