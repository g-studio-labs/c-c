import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/**
 * The palette, and the two things it must not get wrong.
 *
 * It must not ask on every keystroke, and — the one that actually bites — a
 * slow early answer must never land on top of a later one. Typing "port" fires
 * four requests if you are unlucky with the debounce, and without a guard the
 * reply to "por" can arrive last and leave the list showing results for a query
 * nobody is looking at any more.
 */

const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask }));
vi.mock("@/store/orgs.store", () => ({
  useOrgsStore: (sel: (s: unknown) => unknown) => sel({ currentOrgId: "org-1" }),
}));

const { MemoryRouter } = await import("react-router-dom");
const { default: CommandPalette } = await import("@/components/CommandPalette");

const row = (title: string, over: object = {}) => ({ key: title, title, link: "/tasks", place: null, orgId: null, snippet: [], ...over });
const section = (kind: string, label: string, ...rows: object[]) => ({ kind, label, rows });

afterEach(() => {
  ask.mockReset();
  cleanup();
});

const montar = () =>
  render(
    <MemoryRouter>
      <CommandPalette open onOpenChange={() => {}} />
    </MemoryRouter>,
  );

const escribir = (t: string) =>
  fireEvent.change(screen.getByLabelText("Search"), { target: { value: t } });

describe("la paleta", () => {
  it("con la caja vacía ofrece qué hacer, no una lista vacía", () => {
    montar();
    expect(screen.getByText("New task")).toBeTruthy();
    expect(screen.getByText("New space")).toBeTruthy();
  });

  it("y las esconde en cuanto empiezas a buscar", async () => {
    ask.mockResolvedValue([]);
    montar();
    escribir("portento");
    // A partir de ahí buscas algo, y una lista de acciones estorba.
    await waitFor(() => expect(screen.queryByText("New task")).toBeNull());
  });

  it("no ofrece crear folder ni lista: ninguna de las dos sabe dónde iría", () => {
    montar();
    expect(screen.queryByText("New folder")).toBeNull();
    expect(screen.queryByText("New list")).toBeNull();
  });

  it("no molesta al servidor con una sola letra", async () => {
    montar();
    escribir("a");
    await new Promise((r) => setTimeout(r, 250));
    expect(ask).not.toHaveBeenCalled();
  });

  it("no pide los grupos: desde aquí no hay dónde abrirlos", async () => {
    ask.mockResolvedValue([]);
    montar();
    escribir("portento");
    await waitFor(() => expect(ask).toHaveBeenCalledWith({ ask: "search", query: "portento", locale: "en", groups: false }));
  });

  it("una respuesta vieja y lenta no pisa a la nueva", async () => {
    let resolverPrimera: (v: unknown) => void = () => {};
    ask
      .mockImplementationOnce(() => new Promise((r) => { resolverPrimera = r; }))
      .mockResolvedValueOnce([section("tasks", "Tasks", row("la nueva"))]);

    montar();
    escribir("uno");
    await waitFor(() => expect(ask).toHaveBeenCalledTimes(1));
    escribir("dos");
    await waitFor(() => expect(ask).toHaveBeenCalledTimes(2));
    await screen.findByText("la nueva");

    // Y ahora contesta la primera, tarde.
    resolverPrimera([section("tasks", "Tasks", row("la vieja"))]);
    await new Promise((r) => setTimeout(r, 50));
    expect(screen.queryByText("la vieja")).toBeNull();
    expect(screen.getByText("la nueva")).toBeTruthy();
  });

  it("enseña cada fuente por separado, con lo encontrado resaltado", async () => {
    ask.mockResolvedValue([
      section("tasks", "Tasks", row("una tarea")),
      section("docs", "Documentation", row("Apps", { place: "Runbook", snippet: [{ text: "cómo se ", found: false }, { text: "despliega", found: true }] })),
    ]);
    montar();
    escribir("algo");
    await screen.findByText("una tarea");
    expect(screen.getByText("Tasks")).toBeTruthy();
    expect(screen.getByText("Documentation")).toBeTruthy();
    expect(screen.getByText("Runbook")).toBeTruthy();
    expect([...document.querySelectorAll("mark")].map((m) => m.textContent)).toEqual(["despliega"]);
  });
});
