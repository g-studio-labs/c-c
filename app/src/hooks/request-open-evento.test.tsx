import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, waitFor } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { join } from "node:path";

/**
 * Un agente pide abrir un pedido (`open_request`): la app se pone delante,
 * navega a «Por atender» con él resaltado y le dice al servidor «lo abrí» con
 * el mismo nonce, que es lo que el MCP espera para decir `delivered`.
 *
 * Roturas que atrapa: abrir uno de una organización a la que no se puede
 * pasar (se navegaría y se diría «lo abrí»); no navegar; navegar sin el pedido; no mandar el «lo
 * abrí» o mandarlo con otro nonce (el agente diría que no hay app); abrirlo
 * dos veces; no atender el evento en el repartidor.
 */

const act = vi.fn(async (_action: { do: string; code?: string }): Promise<unknown> => undefined);
vi.mock("@/lib/core/comms", () => ({
  act: (action: { do: string }) => act(action),
  onComms: () => {},
  lookAt: async () => {},
}));
/** The organization the core finds for the request, if any. */
let owner: string | null = null;
const shown = () => act.mock.calls.map(([action]) => action).filter((action) => action.do === "requestShown");

const { MemoryRouter, useLocation } = await import("react-router-dom");
const { usePendingRequestOpen } = await import("@/hooks/use-pending-request-open");
const { useAgentRequestsStore } = await import("@/store/agent-requests.store");
const { useOrgsStore } = await import("@/store/orgs.store");

let where = "";
function Probe() {
  usePendingRequestOpen();
  const l = useLocation();
  where = l.pathname + l.search;
  return null;
}

beforeEach(() => {
  act.mockReset().mockImplementation(async (action) => (action.do === "placeOfRequest" ? owner : undefined));
  owner = null;
  useAgentRequestsStore.setState({ pendingOpen: null });
  useOrgsStore.setState({ currentOrgId: "o1", orgs: [{ id: "o1", name: "DWIT" }, { id: "o2", name: "G Studio" }] as never });
});
afterEach(cleanup);

describe("abrir un pedido desde un agente", () => {
  it("navega a él y dice «lo abrí» con su nonce, una sola vez", async () => {
    owner = "o1";
    render(<MemoryRouter initialEntries={["/my-work"]}><Probe /></MemoryRouter>);
    useAgentRequestsStore.getState().askToOpen("REQ-7K2M9X", "n-1");
    await waitFor(() => expect(where).toBe("/requests?open=REQ-7K2M9X"));
    await waitFor(() => expect(shown()).toEqual([{ do: "requestShown", code: "REQ-7K2M9X", nonce: "n-1" }]));
    expect(useAgentRequestsStore.getState().pendingOpen).toBeNull();
  });

  it("de otra organización: se pasa a ella antes de enseñarlo y de decir «lo abrí»", async () => {
    owner = "o2";
    render(<MemoryRouter initialEntries={["/my-work"]}><Probe /></MemoryRouter>);
    useAgentRequestsStore.getState().askToOpen("req-g1", "n-3");
    await waitFor(() => expect(where).toBe("/requests?open=req-g1"));
    expect(useOrgsStore.getState().currentOrgId).toBe("o2");
    await waitFor(() => expect(shown()).toEqual([{ do: "requestShown", code: "req-g1", nonce: "n-3" }]));
  });

  it("de una organización a la que no se puede pasar: ni se navega ni se dice «lo abrí»", async () => {
    owner = "o9";
    render(<MemoryRouter initialEntries={["/my-work"]}><Probe /></MemoryRouter>);
    useAgentRequestsStore.getState().askToOpen("req-x1", "n-6");
    await waitFor(() => expect(useAgentRequestsStore.getState().pendingOpen).toBeNull());
    await new Promise((r) => setTimeout(r, 50));
    expect(where).toBe("/my-work");
    expect(shown()).toEqual([]);
    expect(useOrgsStore.getState().currentOrgId).toBe("o1");
  });

  it("uno que no se encuentra en ninguna lista no se da por enseñado", async () => {
    render(<MemoryRouter initialEntries={["/my-work"]}><Probe /></MemoryRouter>);
    useAgentRequestsStore.getState().askToOpen("req-zzzzzz", "n-4");
    await waitFor(() => expect(where).toBe("/requests?open=req-zzzzzz"));
    await new Promise((r) => setTimeout(r, 50));
    expect(shown()).toEqual([]);
    expect(useOrgsStore.getState().currentOrgId).toBe("o1");
  });

  const fuente = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");

  it("el repartidor lo atiende y trae la ventana al frente", () => {
    const f = fuente();
    const rama = f.slice(f.indexOf('case "request:open":'), f.indexOf('case "meeting:reminder":'));
    expect(rama).toContain("askToOpen(o.code, o.nonce)");
    expect(rama).toContain("bringToFront()");
  });
});
