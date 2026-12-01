import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

vi.mock("@/lib/api", () => ({
  api: { post: vi.fn(), get: vi.fn(), delete: vi.fn() },
  apiUrl: (p: string) => p,
  codigoDe: () => "",
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {}, convertFileSrc: (p: string) => p }));

import SharedDoc from "@/pages/SharedDoc";
import { saveName, type PublicMessage, type PublicPoint } from "@/lib/shared-doc";

const TOKEN = "share-1.sig";

const consensus = { state: "none", votes: [] };
const point = (id: string, kind: PublicPoint["kind"], extra: Partial<PublicPoint> = {}): PublicPoint => ({
  id,
  kind,
  options: kind === "elegir" ? ["A", "B"] : [],
  text: `texto de ${id}`,
  status: "pending",
  retired: false,
  consensus: consensus as PublicPoint["consensus"],
  ...extra,
});
const message = (id: string, seq: number, pointId: string, extra: Partial<PublicMessage> = {}): PublicMessage => ({
  id,
  seq,
  pageId: "p1",
  point: pointId,
  kind: "message",
  name: "Vera",
  team: false,
  verified: false,
  viaAgent: false,
  mine: false,
  stale: false,
  createdAt: "2026-11-20T10:00:00Z",
  ...extra,
});

const BODY = [
  "## Títulos",
  "",
  "| # | Página | Propuesta |",
  "|---|---|---|",
  "| [[1.2 aprobar]] | Inicio | Un título nuevo |",
  "",
  "## 2. Portada [[2 elegir:A,B]]",
  "",
  "- [[4.1 dato]] ¿La foto es el doctor?",
].join("\n");

const POINTS = [point("1.2", "aprobar"), point("2", "elegir"), point("4.1", "dato")];

const tree = (over: Record<string, unknown> = {}, body = BODY, points: PublicPoint[] = POINTS) => ({
  title: "Propuestas",
  expiresAt: "2026-12-01T18:00:00Z",
  mode: "respond",
  audience: "Equipo de ejemplo",
  roster: [],
  messages: [] as PublicMessage[],
  cursor: 0,
  pages: [{ id: "p1", parentId: null, title: "Propuestas", body, bodyHash: "h1", points }],
  ...over,
});

const fetchMock = vi.fn();
let docs: ReturnType<typeof tree>[];
let activity: { messages: PublicMessage[]; pages: { id: string; bodyHash: string; points: PublicPoint[] }[]; cursor: number };
const posts: { init: RequestInit }[] = [];

beforeEach(() => {
  fetchMock.mockReset();
  posts.length = 0;
  localStorage.clear();
  saveName(TOKEN, "Vera");
  vi.stubGlobal("fetch", fetchMock);
  window.location.hash = "#" + TOKEN;
  docs = [tree()];
  activity = { messages: [], pages: [{ id: "p1", bodyHash: "h1", points: POINTS }], cursor: 0 };
  fetchMock.mockImplementation(async (url: string, init?: RequestInit) => {
    if (init?.method === "POST") {
      posts.push({ init });
      return new Response(JSON.stringify({ success: true, data: message("m-new", 9, "1.2", { mine: true, verdict: "approve" }) }), { status: 201 });
    }
    if (url === "/api/v1/shared-docs") return new Response(JSON.stringify({ success: true, data: docs.length > 1 ? docs.shift() : docs[0] }));
    if (url.startsWith("/api/v1/shared-docs/activity")) return new Response(JSON.stringify({ success: true, data: activity }));
    return new Response("", { status: 404 });
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "visible" });
});

const chip = async (id: string) => {
  await screen.findByRole("button", { name: `Open point ${id}` });
  await act(async () => {});
  return screen.getByRole("button", { name: `Open point ${id}` });
};
const sentBody = () => JSON.parse(String(posts[posts.length - 1]?.init.body));

describe("a link to read", () => {
  // Atrapa pintar los controles sin mirar el modo: un enlace de leer no
  // admite respuestas, y el servidor lo rechazaría con 403.
  it("paints no controls: the markers are plain chips and nothing can be sent", async () => {
    docs = [tree({ mode: "read" })];
    render(<SharedDoc />);
    await screen.findByText("Inicio");
    expect(screen.getByText("1.2 · pending")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Open point/ })).toBeNull();
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    expect(screen.queryByText(/To answer/)).toBeNull();
    expect(screen.queryByText(/Answering as/)).toBeNull();
    expect(fetchMock.mock.calls.some(([u]) => String(u).includes("activity"))).toBe(false);
  });

  it("is also what a link without a mode is", async () => {
    docs = [{ ...tree(), mode: undefined, messages: undefined, pages: [{ id: "p1", parentId: null, title: "P", body: BODY }] } as never];
    render(<SharedDoc />);
    await screen.findByText("Inicio");
    expect(screen.queryByRole("button", { name: /Open point/ })).toBeNull();
  });
});

describe("where the chip lands", () => {
  // Atrapa pintar la ficha al final de la página o de un párrafo, y no donde
  // está el marcador: en la fila de la tabla y en el título.
  it("is in the table row for 1.2 and in the heading for 2", async () => {
    render(<SharedDoc />);
    const row = (await chip("1.2")).closest("tr")!;
    expect(within(row).getByText("Inicio")).toBeTruthy();
    expect((await chip("2")).closest("h2")?.textContent).toContain("Portada");
    expect((await chip("4.1")).closest("li")?.textContent).toContain("foto");
    // Y el marcador crudo ya no se ve.
    expect(document.body.textContent).not.toContain("[[");
  });

  it("opens the point from the chip", async () => {
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    expect(screen.getByRole("dialog", { name: "Point 1.2" })).toBeTruthy();
    const asked = within(screen.getByRole("dialog")).getByRole("region", { name: "What is asked" });
    expect(within(asked).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Página: Inicio", "Propuesta: Un título nuevo"]);
    fireEvent.click(await chip("4.1"));
    expect(within(screen.getByRole("region", { name: "What is asked" })).getByText("texto de 4.1")).toBeTruthy();
  });
});

describe("what a point offers", () => {
  // Atrapa ofrecer Sí / No a todo: un `elegir:A,B` son sus dos opciones.
  it("gives A and B for a choice, and not Yes / No", async () => {
    render(<SharedDoc />);
    fireEvent.click(await chip("2"));
    const panel = screen.getByRole("dialog");
    expect(within(panel).getByRole("button", { name: "A" })).toBeTruthy();
    expect(within(panel).getByRole("button", { name: "B" })).toBeTruthy();
    expect(within(panel).queryByRole("button", { name: "Yes" })).toBeNull();
  });

  it("gives Yes and No for an approval, and a text box and a file for a datum", async () => {
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: "Yes" })).toBeTruthy();
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: "No" })).toBeTruthy();
    fireEvent.click(await chip("4.1"));
    expect(within(screen.getByRole("dialog")).getByLabelText("Your answer")).toBeTruthy();
    expect(within(screen.getByRole("dialog")).getByText("Attach a file (optional)")).toBeTruthy();
    expect(within(screen.getByRole("dialog")).queryByRole("button", { name: "Yes" })).toBeNull();
  });

  // Atrapa mandar el texto de «sí, con este texto» como `body`: el servidor lo
  // guarda aparte y el agente lo aplica en el destino, no como un comentario.
  it("sends «Yes, with this text» as amendedText and not as body", async () => {
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    const panel = screen.getByRole("dialog");
    fireEvent.click(within(panel).getByRole("button", { name: "Yes, with this text" }));
    fireEvent.change(within(panel).getByLabelText("The text it is a yes for"), { target: { value: "Un título mejor" } });
    fireEvent.click(within(panel).getByRole("button", { name: "Send" }));
    await waitFor(() => expect(posts).toHaveLength(1));
    expect(sentBody()).toMatchObject({ pageId: "p1", point: "1.2", name: "Vera", verdict: "approve", amendedText: "Un título mejor" });
    expect(sentBody().body).toBeUndefined();
    expect((posts[0].init.headers as Record<string, string>)["X-Doc-Share"]).toBe(TOKEN);
  });

  it("sends a plain choice as choice, and «None» as a rejection", async () => {
    render(<SharedDoc />);
    fireEvent.click(await chip("2"));
    const panel = screen.getByRole("dialog");
    fireEvent.click(within(panel).getByRole("button", { name: "B" }));
    fireEvent.click(within(panel).getByRole("button", { name: "Send" }));
    await waitFor(() => expect(posts).toHaveLength(1));
    expect(sentBody()).toMatchObject({ point: "2", choice: "B" });
    expect(sentBody().verdict).toBeUndefined();
  });

  it("shows the server's reason when it says no", async () => {
    fetchMock.mockImplementation(async (url: string, init?: RequestInit) =>
      init?.method === "POST"
        ? new Response(JSON.stringify({ success: false, error: "point-unknown", message: "no such point" }), { status: 422 })
        : new Response(JSON.stringify({ success: true, data: url === "/api/v1/shared-docs" ? tree() : activity })),
    );
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    const panel = screen.getByRole("dialog");
    fireEvent.click(within(panel).getByRole("button", { name: "Yes" }));
    fireEvent.click(within(panel).getByRole("button", { name: "Send" }));
    expect((await screen.findByRole("alert")).textContent).toContain("no longer on the page");
  });
});

describe("files on any point (P13)", () => {
  const png = (name: string) => new File(["png"], name, { type: "image/png" });
  const attach = (panel: HTMLElement, files: File[]) =>
    fireEvent.change(within(panel).getByLabelText("Attach a file (optional)"), { target: { files } });

  // Atrapa volver a dejar el fichero sólo en los `dato`, mandar uno solo, o
  // perder el voto al ir con fichero (el formulario sólo llevaba `body`).
  it("attaches several photos to a yes, and sends the vote with them", async () => {
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    const panel = screen.getByRole("dialog");
    fireEvent.click(within(panel).getByRole("button", { name: "Yes" }));
    attach(panel, [png("a.png"), png("b.png")]);
    attach(panel, [png("c.png")]);
    fireEvent.click(within(panel).getByRole("button", { name: "Remove b.png" }));
    fireEvent.click(within(panel).getByRole("button", { name: "Send" }));
    await waitFor(() => expect(posts).toHaveLength(1));
    const form = posts[0].init.body as FormData;
    expect((form.getAll("file") as File[]).map((f) => f.name)).toEqual(["a.png", "c.png"]);
    expect(form.get("verdict")).toBe("approve");
    expect(form.get("point")).toBe("1.2");
  });

  // Atrapa dejar pasar al servidor lo que ya se sabe que no cabe.
  it("does not send nine files, and says why", async () => {
    render(<SharedDoc />);
    fireEvent.click(await chip("2"));
    const panel = screen.getByRole("dialog");
    attach(panel, Array.from({ length: 9 }, (_, i) => png(`${i}.png`)));
    expect((await within(panel).findByRole("alert")).textContent).toContain("up to 8 files");
    fireEvent.click(within(panel).getByRole("button", { name: "Send" }));
    await act(async () => {});
    expect(posts).toHaveLength(0);
  });

  // Atrapa que el panel calle que se puede adjuntar hasta después del nombre.
  it("says files can be attached before a name is picked", async () => {
    localStorage.clear();
    docs = [tree({ roster: ["Vera", "Memo"] })];
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    expect(within(screen.getByRole("dialog")).getByText(/attach photos or PDFs/)).toBeTruthy();
  });

  // Atrapa enseñar sólo el primer fichero de un mensaje, o bajar siempre el primero.
  it("shows every file of an answer and fetches each by its number", async () => {
    const files = [
      { fileName: "plano.pdf", contentType: "application/pdf", bytes: 3 },
      { fileName: "cotizacion.pdf", contentType: "application/pdf", bytes: 3 },
    ];
    docs = [tree({ messages: [message("a", 1, "1.2", { verdict: "approve", attachment: files[0], attachments: files })], cursor: 1 })];
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    const panel = screen.getByRole("dialog");
    fireEvent.click(within(panel).getByRole("button", { name: /cotizacion\.pdf/ }));
    await waitFor(() => expect(fetchMock.mock.calls.some(([u]) => u === "/api/v1/shared-docs/messages/a/attachments/1")).toBe(true));
    expect(within(panel).getByRole("button", { name: /plano\.pdf/ })).toBeTruthy();
  });

  // Un mensaje de antes (sólo `attachment`) se sigue viendo.
  it("still shows the one file of an older answer", async () => {
    docs = [tree({ messages: [message("a", 1, "4.1", { attachment: { fileName: "viejo.pdf", contentType: "application/pdf", bytes: 3 } })], cursor: 1 })];
    render(<SharedDoc />);
    fireEvent.click(await chip("4.1"));
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: /viejo\.pdf/ })).toBeTruthy();
  });
});

describe("the point in the panel (P13)", () => {
  // Atrapa enseñar la fila cruda (`[Blog](…) | Hoy | **Propuesta**`) en vez
  // de una lista con los títulos de su tabla, formateada.
  it("shows a table row as «Column: value», with its link and its bold", async () => {
    const body = [
      "| # | Página | Hoy | Propuesta |",
      "|---|---|---|---|",
      "| [[1.2 aprobar]] | [Blog: gripa](https://example.com/gripa) | Gripa | **Gripa: síntomas** (54) |",
    ].join("\n");
    docs = [tree({}, body, [POINTS[0]])];
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    const asked = within(screen.getByRole("dialog")).getByRole("region", { name: "What is asked" });
    expect(asked.textContent).not.toContain("|");
    expect(asked.textContent).not.toContain("**");
    expect(asked.textContent).not.toContain("](");
    const items = within(asked).getAllByRole("listitem").map((li) => li.textContent);
    expect(items).toEqual(["Página: Blog: gripa", "Hoy: Gripa", "Propuesta: Gripa: síntomas (54)"]);
    expect(within(asked).getByRole("link", { name: "Blog: gripa" })).toBeTruthy();
    expect(within(asked).getByText("Gripa: síntomas").tagName).toBe("STRONG");
  });
});

describe("the page stays put (P13)", () => {
  // Atrapa volver a montar el cuerpo al elegir un nombre: sus imágenes se
  // recargaban y la página saltaba.
  it("does not remount the page body when a name is picked", async () => {
    localStorage.clear();
    docs = [tree({ roster: ["Vera", "Memo"] })];
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    const heading = screen.getByRole("heading", { name: "Títulos" });
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Memo" }));
    expect(await within(screen.getByRole("dialog")).findByRole("button", { name: "Yes" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Títulos" })).toBe(heading);
    expect(heading.isConnected).toBe(true);
    expect(screen.getByRole("button", { name: "Open point 1.2" }).getAttribute("aria-pressed")).toBe("true");
  });
});

describe("what the others said", () => {
  // Atrapa pintar «Vera: sí · Lalo: no» como aprobado: un desacuerdo se ve
  // como desacuerdo, con quién dijo qué.
  it("shows a disagreement as a disagreement, not as approved", async () => {
    const disagreeing = point("1.2", "aprobar", {
      consensus: { state: "disagreement", votes: [{ name: "Vera", verdict: "approve" }, { name: "Lalo", verdict: "reject" }] },
    });
    docs = [tree({ messages: [message("a", 1, "1.2", { verdict: "approve" }), message("b", 2, "1.2", { name: "Lalo", verdict: "reject" })], cursor: 2 }, BODY, [disagreeing, POINTS[1], POINTS[2]])];
    render(<SharedDoc />);
    expect(await screen.findByText("1.2 · disagreement")).toBeTruthy();
    fireEvent.click(await chip("1.2"));
    const panel = screen.getByRole("dialog");
    expect(within(panel).getByText("Disagreement")).toBeTruthy();
    expect(within(panel).getByText("Vera: Yes · Lalo: No")).toBeTruthy();
    expect(within(panel).queryByText("Everyone says yes")).toBeNull();
  });

  // Atrapa pintar con `Markdown` o `dangerouslySetInnerHTML` lo que escribe
  // alguien sin cuenta: un `<img onerror>` tiene que verse como letras.
  it("paints an answer with an <img onerror> as text, not as an element", async () => {
    const evil = '<img src="x" onerror="alert(1)"> **negrita**';
    docs = [tree({ messages: [message("a", 1, "1.2", { body: evil, name: "<b>Vera</b>" })], cursor: 1 })];
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    const panel = screen.getByRole("dialog");
    expect(within(panel).getByText(evil)).toBeTruthy();
    expect(within(panel).getByText("<b>Vera</b>")).toBeTruthy();
    expect(document.querySelector('img[src="x"]')).toBeNull();
    expect(within(panel).getByText(evil).closest("li")?.querySelector("strong, b")).toBeNull();
  });

  it("says «unverified» for someone outside, and «team» for the team", async () => {
    docs = [tree({ messages: [message("a", 1, "1.2", { body: "hola" }), message("b", 2, "1.2", { name: "Lalo", team: true, verified: true, body: "ya" })], cursor: 2 })];
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    expect(within(screen.getByRole("dialog")).getByText("unverified")).toBeTruthy();
    expect(within(screen.getByRole("dialog")).getByText("team")).toBeTruthy();
  });
});

describe("polling", () => {
  const hide = (hidden: boolean) =>
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => (hidden ? "hidden" : "visible") });
  const polls = () => fetchMock.mock.calls.filter(([u]) => String(u).includes("/activity")).length;

  // Atrapa sondear con la pestaña oculta: cada pestaña olvidada gastaría
  // 180 peticiones por hora del tope del enlace.
  it("stops while the tab is hidden and asks again as soon as it is back", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    render(<SharedDoc />);
    await screen.findByRole("button", { name: "Open point 1.2" });
    hide(true);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(60_000);
    });
    expect(polls()).toBe(0);
    hide(false);
    await act(async () => {
      document.dispatchEvent(new Event("visibilitychange"));
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(polls()).toBe(1);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(20_000);
    });
    expect(polls()).toBe(2);
  });

  it("shows what is new from the poll, asking from the cursor it has", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    docs = [tree({ cursor: 4 })];
    activity = { messages: [message("n", 5, "1.2", { name: "Lalo", body: "llegó después" })], pages: [{ id: "p1", bodyHash: "h1", points: POINTS }], cursor: 5 };
    render(<SharedDoc />);
    await screen.findByRole("button", { name: "Open point 1.2" });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(20_000);
    });
    expect(fetchMock.mock.calls.some(([u]) => u === "/api/v1/shared-docs/activity?since=4")).toBe(true);
    fireEvent.click(await chip("1.2"));
    expect(within(screen.getByRole("dialog")).getByText("llegó después")).toBeTruthy();
  });

  // Atrapa guardar el borrador por posición, o en un estado que se desmonta:
  // la página cambia con un punto nuevo delante y lo escrito tiene que seguir.
  it("keeps the draft when the page changes under it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const NEW_BODY = "- [[0.5 aprobar]] algo nuevo al principio\n\n" + BODY;
    docs = [tree(), tree({}, NEW_BODY, [point("0.5", "aprobar"), ...POINTS])];
    render(<SharedDoc />);
    fireEvent.click(await chip("4.1"));
    fireEvent.change(screen.getByLabelText("Your answer"), { target: { value: "Es el doctor, sí" } });
    fireEvent.click(screen.getByRole("button", { name: "Close" }));

    activity = { messages: [], pages: [{ id: "p1", bodyHash: "h2", points: [point("0.5", "aprobar"), ...POINTS] }], cursor: 0 };
    await act(async () => {
      await vi.advanceTimersByTimeAsync(20_000);
    });
    expect(await screen.findByText("The page changed.")).toBeTruthy();
    // No se recarga sola.
    expect(screen.queryByRole("button", { name: "Open point 0.5" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "See the new version" }));
    expect(await chip("0.5")).toBeTruthy();
    fireEvent.click(await chip("4.1"));
    expect((screen.getByLabelText("Your answer") as HTMLTextAreaElement).value).toBe("Es el doctor, sí");
  });
});

describe("who answers", () => {
  it("asks for a name before the first answer, and offers only the roster when it has one", async () => {
    localStorage.clear();
    docs = [tree({ roster: ["Vera", "Memo"] })];
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    const panel = screen.getByRole("dialog");
    expect(within(panel).getByText("Who is answering?")).toBeTruthy();
    expect(within(panel).queryByRole("button", { name: "Send" })).toBeNull();
    expect(within(panel).queryByRole("textbox")).toBeNull();
    fireEvent.click(within(panel).getByRole("button", { name: "Memo" }));
    expect(await within(panel).findByRole("button", { name: "Yes" })).toBeTruthy();
    expect(screen.getByText("Answering as Memo")).toBeTruthy();
  });

  // Atrapa aceptar un nombre guardado que ya no es de la lista del enlace: la
  // lista es quién puede contestar, y se guardó con otra lista.
  it("asks again for a name that is no longer in the roster", async () => {
    saveName(TOKEN, "Mallory");
    docs = [tree({ roster: ["Vera", "Memo"] })];
    render(<SharedDoc />);
    fireEvent.click(await chip("1.2"));
    expect(within(screen.getByRole("dialog")).getByText("Who is answering?")).toBeTruthy();
    expect(screen.queryByText(/Answering as Mallory/)).toBeNull();
  });

  it("counts the points the person has not answered, and «Next» opens the first", async () => {
    render(<SharedDoc />);
    expect(await screen.findByText("3 pending")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    expect(screen.getByRole("dialog", { name: "Point 1.2" })).toBeTruthy();
  });

  it("sends a general comment with an empty point", async () => {
    render(<SharedDoc />);
    await chip("1.2");
    const general = screen.getByRole("region", { name: "General comment" });
    fireEvent.change(within(general).getByLabelText("Comment (optional)"), { target: { value: "Gracias" } });
    fireEvent.click(within(general).getByRole("button", { name: "Send" }));
    await waitFor(() => expect(posts).toHaveLength(1));
    expect(sentBody()).toMatchObject({ pageId: "p1", point: "", body: "Gracias" });
  });
});
