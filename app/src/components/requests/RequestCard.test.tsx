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

const post = vi.fn(async (_path: string, body: unknown) => ({ success: true, data: { ...base("approve_message"), status: "answered", answer: body } }));
vi.mock("@/lib/api", () => ({
  api: { get: vi.fn(), post: (p: string, b: unknown) => post(p, b), patch: vi.fn(), delete: vi.fn(), postForm: vi.fn() },
  apiUrl: (p: string) => `http://localhost${p}`,
}));
const copied: string[] = [];
vi.mock("@/lib/clipboard", () => ({ copyText: async (t: string) => void copied.push(t) }));

const { MemoryRouter } = await import("react-router-dom");
const { default: RequestCard } = await import("@/components/requests/RequestCard");
const { useAuthStore } = await import("@/store/auth.store");
const { useAgentRequestsStore } = await import("@/store/agent-requests.store");
import type { AgentRequest, RequestKind } from "@/lib/requests";

function base(kind: RequestKind): AgentRequest {
  return {
    id: "u1", code: "req-7k2m9x", orgId: "o1", kind, summary: "Mira esto", version: 1, status: "open",
    task: { id: "t1", ref: "cac-10", title: "Panel", priority: "high", status: "in_progress", link: "/tasks?task=t1" },
    body: {}, requestedOf: { id: "me", name: "Jose" }, requestedBy: { id: "me", name: "Jose" }, via: "mcp",
    createdAt: new Date().toISOString(), updatedAt: new Date().toISOString(), canAnswer: true, link: "/requests?open=req-7k2m9x",
  };
}

const mount = (r: AgentRequest) => render(<MemoryRouter><RequestCard request={r} /></MemoryRouter>);
const sent = () => post.mock.calls.map(([p, b]) => [p, b]);

beforeEach(() => {
  post.mockClear();
  copied.length = 0;
});
afterEach(cleanup);

describe("contestar un pedido", () => {
  it("aprobar manda el borrador tal cual; editar, el texto final", async () => {
    mount({ ...base("approve_message"), body: { draft: "Hola equipo", destination: "Basecamp" } });
    expect(screen.getByText("Hola equipo")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(sent()).toEqual([["/api/v1/requests/req-7k2m9x/answer", { approved: true }]]));

    cleanup();
    post.mockClear();
    mount({ ...base("approve_message"), body: { draft: "Hola equipo", destination: "Basecamp" } });
    fireEvent.click(screen.getByRole("button", { name: "Edit and approve" }));
    fireEvent.change(screen.getByLabelText("Final text"), { target: { value: "Hola a todos" } });
    fireEvent.click(screen.getByRole("button", { name: "Approve this text" }));
    await waitFor(() => expect(sent()).toEqual([["/api/v1/requests/req-7k2m9x/answer", { approved: true, finalText: "Hola a todos" }]]));
  });

  it("rechazar pide motivo antes de mandar", async () => {
    mount({ ...base("approve_message"), body: { draft: "x", destination: "y" } });
    fireEvent.click(screen.getByRole("button", { name: "Reject" }));
    const send = screen.getByRole("button", { name: "Reject with this reason" });
    expect((send as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("Why it's rejected"), { target: { value: "tono" } });
    fireEvent.click(send);
    await waitFor(() => expect(sent()).toEqual([["/api/v1/requests/req-7k2m9x/answer", { approved: false, reason: "tono" }]]));
  });

  it("«No funciona» no sale sin decir qué se vio", async () => {
    mount({ ...base("test"), body: { steps: ["abrir el panel"], expected: "07:30" } });
    fireEvent.click(screen.getByRole("button", { name: "Doesn't work" }));
    expect(post).not.toHaveBeenCalled();
    expect(screen.getByLabelText("What you saw (required)")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("What you saw (required)"), { target: { value: "sale 07:00" } });
    fireEvent.click(screen.getByRole("button", { name: "Doesn't work" }));
    await waitFor(() => expect(sent()).toEqual([["/api/v1/requests/req-7k2m9x/answer", { works: false, note: "sale 07:00" }]]));
  });

  it("decidir: un botón por opción, la recomendada marcada, y manda la pulsada", async () => {
    mount({ ...base("decide"), body: { options: [
      { label: "Darles SendMessage", consequence: "hablan entre ellos", recommended: true },
      { label: "Dejarlo", consequence: "nada cambia" },
    ] } });
    expect(screen.getByText("Recommended")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Dejarlo/ }));
    await waitFor(() => expect(sent()).toEqual([["/api/v1/requests/req-7k2m9x/answer", { option: "Dejarlo" }]]));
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
    await waitFor(() => expect(sent()).toEqual([["/api/v1/requests/req-7k2m9x/answer", { output: "ok" }]]));
  });

  it("ejecutar con pasos a mano: lista numerada, sin comando ni «Output», manda la nota", async () => {
    mount({ ...base("run"), body: { steps: ["Abre el panel", "Crea la organización"], where: "Panel", expected: "Aparece" } });
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Abre el panel", "Crea la organización"]);
    expect(screen.queryByRole("button", { name: "Copy the command" })).toBeNull();
    expect(screen.queryByLabelText("Output (paste what came out)")).toBeNull();
    fireEvent.change(screen.getByLabelText("Note (optional)"), { target: { value: "hecho" } });
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    await waitFor(() => expect(sent()).toEqual([["/api/v1/requests/req-7k2m9x/answer", { note: "hecho" }]]));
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

/**
 * Breakages caught: a declined command read as «Done»; a withdrawal cac made on
 * its own blamed on the agent; «Reopen» offered for what an agent withdrew or to
 * someone else; a reopen that leaves it among the resolved.
 */
describe("closed requests", () => {
  const me = () => useAuthStore.setState({ session: { id: "me", username: "jose" } });
  const gone = (withdrawReason: string): AgentRequest => ({ ...base("run"), status: "withdrawn", canAnswer: false, withdrawReason, body: { command: "make drill" } });

  it("a declined command says it will not run, and why", () => {
    mount({ ...base("run"), status: "answered", canAnswer: false, body: { command: "make drill" }, answer: { declined: true, reason: "not today" } });
    expect(screen.getByText("Won't be run: not today")).toBeTruthy();
    expect(screen.queryByText("Done")).toBeNull();
  });

  it("what cac withdrew on its own says why and reopens", async () => {
    me();
    for (const [reason, said] of [["task_done", "the task was finished"], ["already_published", "that message was already published"]]) {
      mount(gone(reason));
      expect(screen.getByText(`Withdrawn on its own: ${said}`)).toBeTruthy();
      cleanup();
    }
    const request = gone("task_done");
    useAgentRequestsStore.setState({ open: [], closed: [request], mineOpen: [] });
    post.mockResolvedValueOnce({ success: true, data: { ...request, status: "open" } as never });
    mount(request);
    fireEvent.click(screen.getByRole("button", { name: "Reopen" }));
    await waitFor(() => expect(useAgentRequestsStore.getState().open.map((r) => r.code)).toEqual([request.code]));
    expect(useAgentRequestsStore.getState().closed).toEqual([]);
    expect(post.mock.calls[0]?.[0]).toBe("/api/v1/requests/req-7k2m9x/reopen");
  });

  it("offers no reopen for an agent's withdrawal nor to someone else", () => {
    me();
    mount(gone("replaced"));
    expect(screen.getByText("Withdrawn by the agent")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Reopen" })).toBeNull();
    cleanup();
    mount({ ...gone("task_done"), requestedOf: { id: "other", name: "Ana" } });
    expect(screen.queryByRole("button", { name: "Reopen" })).toBeNull();
  });
});

/**
 * Breakages caught: a thread comment dropped or told as «yours» to someone
 * else; a comment that takes the buttons away; an answer by chat that does not
 * name its session; a declined command whose reason is said twice.
 */
describe("what the server says about an answer", () => {
  const threadComment = { excerpt: "thanks, I will look later", url: "https://example.test/thread#c1", at: new Date().toISOString() };
  const obtain = (): AgentRequest => ({ ...base("obtain"), body: { what: "the key", from: "Bea" }, threadComment });

  it("shows the thread comment with its link and keeps the buttons", () => {
    useAuthStore.setState({ session: { id: "me", username: "jose" } });
    mount(obtain());
    expect(screen.getByText("You left a comment on the thread")).toBeTruthy();
    expect(screen.getByText("thanks, I will look later")).toBeTruthy();
    expect(screen.getByRole("button", { name: "See the comment" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Got it" })).toBeTruthy();
    cleanup();
    mount({ ...obtain(), canAnswer: false, requestedOf: { id: "bea", name: "Bea" } });
    expect(screen.getByText("Bea left a comment on the thread")).toBeTruthy();
    cleanup();
    mount({ ...obtain(), status: "answered", canAnswer: false });
    expect(screen.queryByText("You left a comment on the thread")).toBeNull();
  });

  it("an answer recorded by chat names its session", () => {
    const answered = (answeredSession?: string): AgentRequest => ({
      ...base("obtain"), status: "answered", canAnswer: false, body: { what: "k", from: "b" }, answer: {},
      answeredVia: "session", answeredBy: { id: "me", name: "Jose" }, answeredAt: new Date().toISOString(), answeredSession,
    });
    mount(answered("1a2b3c4d-5e6f-7a8b"));
    expect(screen.getByText(/· recorded by chat, session 1a2b3c4d$/)).toBeTruthy();
    cleanup();
    mount(answered());
    expect(screen.getByText(/· from a session$/)).toBeTruthy();
  });

  it("says a declined command's reason once", () => {
    mount({ ...base("run"), status: "answered", canAnswer: false, body: { command: "make drill" }, answer: { declined: true, reason: "not today", note: "NOT RUN: not today" } });
    expect(screen.getByText("Won't be run: not today")).toBeTruthy();
    expect(screen.queryByText("NOT RUN: not today")).toBeNull();
  });
});
