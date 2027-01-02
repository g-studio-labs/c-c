import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/**
 * «Por atender»: lo tuyo por defecto, lo del equipo con el filtro, lo resuelto
 * plegado abajo, y `?open=` resalta el pedido que pidió abrir un agente.
 *
 * Qué pedidos son de quién, y de qué organización, lo decide el core
 * (`core/tests/requests.rs`); aquí, que la pantalla lo pida y lo enseñe.
 *
 * Roturas que atrapa: que «Equipo» no cambie lo que se pide; mezclar resueltos con abiertos o enseñarlos desplegados;
 * no resaltar el pedido del enlace (o abrir «Resueltos» sin motivo).
 *
 * Y lo que cambia mientras se lee no mueve la pantalla (25-nov): contestar el
 * pedido del enlace desplegaba «Resueltos» y bajaba hasta él, y cada recarga
 * volvía a desplazar; un pedido que entra por encima empujaba lo que se leía.
 */

import type { RequestsView } from "cac-web";

import type { AgentRequest } from "@/lib/requests";

vi.mock("@/lib/core/comms", () => import("@/test-comms"));

const { doneOf, forget, replies, sayComms } = await import("@/test-comms");
const { MemoryRouter } = await import("react-router-dom");
const { default: AgentRequests } = await import("@/pages/AgentRequests");
const { useAgentRequestsStore } = await import("@/store/agent-requests.store");
const { useOrgsStore } = await import("@/store/orgs.store");
// El estado con el que arranca la app: el filtro por defecto es parte de lo que se prueba.
const initial = useAgentRequestsStore.getState();

const req = (code: string, status: "open" | "answered", who = "me"): AgentRequest => ({
  id: code, code, orgId: "o1", kind: "obtain", summary: `Pedido ${code}`, version: 1, status,
  task: { id: "t1", ref: "cac-10", title: "Panel", priority: "high", status: "in_progress" },
  body: { what: "x", from: "y" }, requestedOf: { id: who, name: who }, requestedBy: { id: "me", name: "me" },
  createdAt: new Date().toISOString(), canAnswer: status === "open" && who === "me",
  ...(status === "answered" && { answer: {}, answeredBy: { id: "me", name: "me" } }),
}) as AgentRequest;

const view = (over: Partial<RequestsView> = {}): RequestsView => ({
  scope: "mine", open: [req("req-aaaaaa", "open")], closed: [req("req-cccccc", "answered")],
  loaded: true, loading: false, failed: false, mineCount: 1, elsewhere: [], ...over,
});
/** What the core says when the screen asks for the list. */
const holds = (over: Partial<RequestsView>) => (replies.loadRequests = () => sayComms("requests", view(over)));

beforeEach(() => {
  forget();
  holds({});
  useAgentRequestsStore.setState(initial, true);
  useOrgsStore.setState({
    currentOrgId: "o1",
    orgs: [{ id: "o1", name: "DWIT" }, { id: "o2", name: "G Studio" }] as never,
  });
});
afterEach(cleanup);

const mount = (url = "/requests") =>
  render(<MemoryRouter initialEntries={[url]}><AgentRequests /></MemoryRouter>);

describe("Por atender", () => {
  it("por defecto, lo tuyo; resueltos plegados", async () => {
    mount();
    await screen.findByText("Pedido req-aaaaaa");
    expect(doneOf("loadRequests")).toEqual([{ do: "loadRequests", highlight: null }]);
    expect(screen.queryByText("Pedido req-cccccc")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Resolved \(1\)/ }));
    expect(screen.getByText("Pedido req-cccccc")).toBeTruthy();
  });

  it("«Equipo» pide los de todos y los de otro se ven sin botones", async () => {
    replies.setRequestScope = ({ scope }) =>
      sayComms("requests", view({ scope, open: [req("req-aaaaaa", "open"), req("req-bbbbbb", "open", "bea")] }));
    mount();
    await screen.findByText("Pedido req-aaaaaa");
    fireEvent.click(screen.getByRole("tab", { name: "Team" }));
    await screen.findByText("Pedido req-bbbbbb");
    expect(doneOf("setRequestScope")).toEqual([{ do: "setRequestScope", scope: "team" }]);
    expect(screen.getAllByRole("button", { name: "Got it" })).toHaveLength(1);
  });

  it("?open= resalta el pedido, también si ya está resuelto", async () => {
    mount("/requests?open=req-cccccc");
    await screen.findByText("Pedido req-cccccc");
    expect(doneOf("loadRequests")[0].highlight).toBe("req-cccccc");
    expect(document.getElementById("request-req-cccccc")?.dataset.highlighted).toBe("true");
    expect(document.getElementById("request-req-aaaaaa")?.dataset.highlighted).toBeUndefined();
  });

  it("contestar el pedido del enlace no despliega «Resueltos» ni vuelve a desplazar", async () => {
    const scrolled = vi.fn();
    const before = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scrolled;
    onTestFinished(() => {
      Element.prototype.scrollIntoView = before;
    });
    mount("/requests?open=req-aaaaaa");
    await screen.findByText("Pedido req-aaaaaa");
    expect(scrolled).toHaveBeenCalledTimes(1);
    const answered = { ...req("req-aaaaaa", "answered") };
    act(() => {
      const s = useAgentRequestsStore.getState();
      useAgentRequestsStore.setState({ open: [], closed: [answered, ...s.closed] });
    });
    act(() => useAgentRequestsStore.setState({ open: [req("req-dddddd", "open")] }));
    expect(screen.queryByText("Pedido req-cccccc")).toBeNull();
    expect(scrolled).toHaveBeenCalledTimes(1);
  });

  it("un pedido que entra por encima no mueve lo que se está leyendo", async () => {
    const { container } = mount();
    await screen.findByText("Pedido req-aaaaaa");
    const scroller = container.firstElementChild as HTMLDivElement;
    // Sin maquetación en jsdom: cada tarjeta mide 100 y se coloca por su puesto.
    const box = (top: number) => ({ top, bottom: top + 100, left: 0, right: 0, width: 0, height: 100, x: 0, y: top, toJSON: () => ({}) });
    const spy = vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      if (this === scroller) return box(0) as DOMRect;
      const cards = [...scroller.querySelectorAll("[data-request-card]")];
      return box(cards.indexOf(this) * 100 - scroller.scrollTop) as DOMRect;
    });
    act(() => useAgentRequestsStore.setState({ open: [req("req-aaaaaa", "open"), req("req-bbbbbb", "open")] }));
    scroller.scrollTop = 100;
    fireEvent.scroll(scroller);
    act(() => useAgentRequestsStore.setState({ open: [req("req-eeeeee", "open"), req("req-ffffff", "open"), req("req-aaaaaa", "open"), req("req-bbbbbb", "open")] }));
    expect(scroller.scrollTop).toBe(300);
    spy.mockRestore();
  });

  // Rotura que atrapa: no avisar de los de otra organización, o que el aviso no lleve a ella.
  it("avisa de los de las otras organizaciones, y pulsarlo cambia a ella", async () => {
    holds({ elsewhere: [{ orgId: "o2", orgName: "G Studio", count: 2 }] });
    mount();
    await screen.findByText("Pedido req-aaaaaa");
    expect(screen.getByTestId("requests-elsewhere").textContent).toBe("2 more requests in G Studio");
    fireEvent.click(screen.getByTestId("requests-elsewhere"));
    await waitFor(() => expect(useOrgsStore.getState().currentOrgId).toBe("o2"));
  });
});
