import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/**
 * Cada tipo de pedido se contesta con sus botones, y sólo quien puede.
 *
 * Roturas que atrapa: un botón que manda otra cosa (aprobar con el texto
 * vacío, una opción que no es la pulsada); «No funciona» que sale sin nota;
 * rechazar sin motivo; botones de contestar en el pedido de otra persona
 * (en «Equipo»); el ID que no se copia o se copia otro; la recomendada que no
 * se distingue.
 */

vi.mock("@/lib/core/comms", () => import("@/test-comms"));
const copied: string[] = [];
vi.mock("@/lib/clipboard", () => ({ copyText: async (t: string) => void copied.push(t) }));

const { doneOf, forget } = await import("@/test-comms");
const { MemoryRouter } = await import("react-router-dom");
const { default: RequestCard } = await import("@/components/requests/RequestCard");
import type { AgentRequest, RequestKind } from "@/lib/requests";

function base(kind: RequestKind): AgentRequest {
  return {
    id: "u1", code: "req-7k2m9x", orgId: "o1", kind, summary: "Mira esto", version: 1, status: "open",
    task: { id: "t1", ref: "cac-10", title: "Panel", priority: "high", status: "in_progress" },
    body: {}, requestedOf: { id: "me", name: "Jose" }, requestedBy: { id: "me", name: "Jose" }, via: "mcp",
    createdAt: new Date().toISOString(), canAnswer: true,
  } as AgentRequest;
}

const mount = (r: AgentRequest) => render(<MemoryRouter><RequestCard request={r} /></MemoryRouter>);
const sent = () => doneOf("answerRequest").map(({ code, draft }) => [code, draft]);

beforeEach(() => {
  forget();
  copied.length = 0;
});
afterEach(cleanup);

describe("contestar un pedido", () => {
  it("aprobar manda el borrador tal cual; editar, el texto final", async () => {
    mount({ ...base("approve_message"), body: { draft: "Hola equipo", destination: "Basecamp" } });
    expect(screen.getByText("Hola equipo")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(sent()).toEqual([["req-7k2m9x", { kind: "approve", edited: null, original: "" }]]));

    cleanup();
    forget();
    mount({ ...base("approve_message"), body: { draft: "Hola equipo", destination: "Basecamp" } });
    fireEvent.click(screen.getByRole("button", { name: "Edit and approve" }));
    fireEvent.change(screen.getByLabelText("Final text"), { target: { value: "Hola a todos" } });
    fireEvent.click(screen.getByRole("button", { name: "Approve this text" }));
    await waitFor(() => expect(sent()).toEqual([["req-7k2m9x", { kind: "approve", edited: "Hola a todos", original: "Hola equipo" }]]));
  });

  it("rechazar pide motivo antes de mandar", async () => {
    mount({ ...base("approve_message"), body: { draft: "x", destination: "y" } });
    fireEvent.click(screen.getByRole("button", { name: "Reject" }));
    const send = screen.getByRole("button", { name: "Reject with this reason" });
    expect((send as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("Why it's rejected"), { target: { value: "tono" } });
    fireEvent.click(send);
    await waitFor(() => expect(sent()).toEqual([["req-7k2m9x", { kind: "reject", reason: "tono" }]]));
  });

  it("«No funciona» no sale sin decir qué se vio", async () => {
    mount({ ...base("test"), body: { steps: ["abrir el panel"], expected: "07:30" } });
    fireEvent.click(screen.getByRole("button", { name: "Doesn't work" }));
    expect(sent()).toEqual([]);
    expect(screen.getByLabelText("What you saw (required)")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("What you saw (required)"), { target: { value: "sale 07:00" } });
    fireEvent.click(screen.getByRole("button", { name: "Doesn't work" }));
    await waitFor(() => expect(sent()).toEqual([["req-7k2m9x", { kind: "fails", note: "sale 07:00", screenshotUrl: "" }]]));
  });

  it("decidir: un botón por opción, la recomendada marcada, y manda la pulsada", async () => {
    mount({ ...base("decide"), body: { options: [
      { label: "Darles SendMessage", consequence: "hablan entre ellos", recommended: true },
      { label: "Dejarlo", consequence: "nada cambia" },
    ] } });
    expect(screen.getByText("Recommended")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Dejarlo/ }));
    await waitFor(() => expect(sent()).toEqual([["req-7k2m9x", { kind: "choose", option: "Dejarlo", note: "" }]]));
  });

  it("decidir: etiqueta y consecuencia largas se ajustan a su caja y la recomendada no usa fondo", () => {
    const url = "https://3.basecamp.com/5906277/buckets/47000000/messages/9000000000#__recording_9100000000";
    mount({ ...base("decide"), body: { options: [
      { label: "Publicar " + "la respuesta completa en el hilo ".repeat(3), consequence: "Queda dicho " + url + " ".repeat(1) + "y ".repeat(200), recommended: true },
      { label: "Dejarlo", consequence: "nada cambia" },
    ] } });
    const [rec, other] = screen.getAllByRole("button").filter((b) => b.textContent?.includes("Publicar") || b.textContent?.includes("Dejarlo"));
    for (const b of [rec, other]) {
      expect(b.className).toContain("h-auto");
      expect(b.className).toContain("whitespace-normal");
      expect(b.className).toContain("[overflow-wrap:anywhere]");
      expect(b.className).not.toContain("bg-primary");
    }
    expect(rec.getAttribute("data-recommended")).toBe("true");
    expect(rec.className).toContain("border-primary");
    expect(other.getAttribute("data-recommended")).toBeNull();
    expect(screen.getByText(/Queda dicho/).className).toContain("[overflow-wrap:anywhere]");
  });

  it("ejecutar: copia el comando y manda lo pegado", async () => {
    mount({ ...base("run"), body: { command: "git tag v1.7.0", where: "cac", expected: "la etiqueta" } });
    fireEvent.click(screen.getByRole("button", { name: "Copy the command" }));
    await waitFor(() => expect(copied).toEqual(["git tag v1.7.0"]));
    fireEvent.change(screen.getByLabelText("Output (paste what came out)"), { target: { value: "ok" } });
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    await waitFor(() => expect(sent()).toEqual([["req-7k2m9x", { kind: "done", note: "", output: "ok" }]]));
  });

  it("ejecutar con pasos a mano: lista numerada, sin comando ni «Output», manda la nota", async () => {
    mount({ ...base("run"), body: { steps: ["Abre el panel", "Crea la organización"], where: "Panel", expected: "Aparece" } });
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Abre el panel", "Crea la organización"]);
    expect(screen.queryByRole("button", { name: "Copy the command" })).toBeNull();
    expect(screen.queryByLabelText("Output (paste what came out)")).toBeNull();
    fireEvent.change(screen.getByLabelText("Note (optional)"), { target: { value: "hecho" } });
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    await waitFor(() => expect(sent()).toEqual([["req-7k2m9x", { kind: "done", note: "hecho", output: "" }]]));
  });

  it("el ID se copia con un clic", async () => {
    mount({ ...base("obtain"), body: { what: "la llave", from: "Bea" } });
    fireEvent.click(screen.getByRole("button", { name: "Copy the ID req-7k2m9x" }));
    await waitFor(() => expect(copied).toEqual(["req-7k2m9x"]));
  });

  it("el pedido de otra persona se lee sin botones", () => {
    mount({ ...base("obtain"), body: { what: "la llave", from: "Bea" }, canAnswer: false, requestedOf: { id: "bea", name: "Bea" } });
    expect(screen.queryByRole("button", { name: "Got it" })).toBeNull();
    expect(screen.getByText("Asked of Bea: only they can answer it.")).toBeTruthy();
  });
});
