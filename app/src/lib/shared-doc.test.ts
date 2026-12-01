import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@/lib/api", () => ({ apiUrl: (p: string) => p }));

import {
  citedAttachmentIds,
  clearDraft,
  filesProblem,
  loadDraft,
  loadName,
  postSharedMessage,
  responderKey,
  rewriteAttachmentUrls,
  saveDraft,
  saveName,
  sharedAttachmentId,
  SharedDocGone,
  SharedDocRefused,
  type PublicMessage,
} from "@/lib/shared-doc";
import { mergeMessages } from "@/lib/shared-points";

const A = "11111111-2222-3333-4444-555555555555";
const B = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";

describe("doc attachment citations", () => {
  // Las tres formas en que un cuerpo cita un adjunto: la relativa que guarda
  // el editor, con dominio, y con el pase de la web colgando.
  const body = [
    `![shot](/api/v1/docs/d1/attachments/${A}/raw)`,
    `[log](https://cac.example/api/v1/docs/d1/attachments/${B}/raw?token=abc)`,
    `again ![same](/api/v1/docs/d1/attachments/${A}/raw)`,
    `not a doc ![t](/api/v1/tasks/t1/attachments/${B.replace("a", "f")}/raw)`,
  ].join("\n\n");

  it("finds each cited attachment once", () => {
    expect(citedAttachmentIds(body).sort()).toEqual([A, B].sort());
  });

  // Una imagen va a la ruta compartida y un enlace a un fragmento: nada queda
  // apuntando a la ruta del documento ni con el pase de la web.
  it("sends every citation through the shared route", () => {
    const out = rewriteAttachmentUrls(body);
    expect(out).toContain(`![shot](/api/v1/shared-docs/attachments/${A})`);
    expect(out).toContain(`![same](/api/v1/shared-docs/attachments/${A})`);
    expect(out).toContain(`[log](#shared-attachment=${B})`);
    expect(out).not.toContain("/api/v1/docs/");
    expect(out).not.toContain("token=abc");
    expect(sharedAttachmentId(`/api/v1/shared-docs/attachments/${A}`)).toBe(A);
    expect(sharedAttachmentId(`#shared-attachment=${B}`)).toBe(B);
    expect(sharedAttachmentId("/tasks?page=x")).toBeNull();
  });
});

const TOKEN = "share-7.firma-secreta";

const msg = (id: string, seq: number): PublicMessage => ({
  id,
  seq,
  pageId: "p1",
  point: "1",
  kind: "message",
  name: "Vera",
  team: false,
  verified: false,
  viaAgent: false,
  mine: false,
  stale: false,
  createdAt: "2026-11-20T10:00:00Z",
});

describe("what this browser remembers of a link", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => vi.restoreAllMocks());

  // Atrapa guardar bajo una clave con el token entero: la firma abre la
  // puerta, y un `localStorage` se lee desde las herramientas del navegador.
  it("never stores the token, in a key or in a value", () => {
    responderKey(TOKEN, true);
    saveName(TOKEN, "Vera");
    saveDraft(TOKEN, "p1", "1.1", { body: "hola" });
    const all = Object.entries(localStorage).flat().join("\n");
    expect(all).not.toContain("firma-secreta");
    expect(Object.keys(localStorage).every((k) => k.startsWith("cac.shared.share-7."))).toBe(true);
  });

  // La forma que acepta el servidor (`responderKeyRe`): 32 a 128 de base64url.
  it("makes a responder key the server accepts, and keeps it", () => {
    expect(responderKey(TOKEN)).toBeNull();
    const key = responderKey(TOKEN, true)!;
    expect(key).toMatch(/^[A-Za-z0-9_-]{32,128}$/);
    expect(responderKey(TOKEN)).toBe(key);
    expect(responderKey("share-8.otra", true)).not.toBe(key);
  });

  // Atrapa dejar que un `localStorage` que lanza tumbe la página: en una
  // ventana privada o con los datos bloqueados todo tiene que seguir.
  it("works without storage, keeping the key for the life of the tab", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    vi.spyOn(Storage.prototype, "removeItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    const key = responderKey("share-9.sin-almacen", true);
    expect(key).toMatch(/^[A-Za-z0-9_-]{32,128}$/);
    expect(responderKey("share-9.sin-almacen")).toBe(key);
    expect(loadName(TOKEN)).toBeNull();
    expect(() => saveName(TOKEN, "Vera")).not.toThrow();
    expect(loadDraft(TOKEN, "p1", "1")).toEqual({});
    expect(() => saveDraft(TOKEN, "p1", "1", { body: "x" })).not.toThrow();
    expect(() => clearDraft(TOKEN, "p1", "1")).not.toThrow();
  });

  // Atrapa colgar el borrador de la posición o del hash de la página: si la
  // página cambia mientras se escribe, lo escrito sigue en su punto.
  it("keeps a draft by the id of its point, whatever the page does", () => {
    saveDraft(TOKEN, "p1", "4.1", { body: "Es el doctor", fileName: "foto.png" });
    expect(loadDraft(TOKEN, "p1", "4.1")).toEqual({ body: "Es el doctor", fileName: "foto.png" });
    expect(loadDraft(TOKEN, "p1", "4.2")).toEqual({});
    expect(loadDraft(TOKEN, "p2", "4.1")).toEqual({});
    clearDraft(TOKEN, "p1", "4.1");
    expect(loadDraft(TOKEN, "p1", "4.1")).toEqual({});
  });

  it("keeps the general comment apart from every point", () => {
    saveDraft(TOKEN, "p1", "", { body: "general" });
    expect(loadDraft(TOKEN, "p1", "")).toEqual({ body: "general" });
    expect(loadDraft(TOKEN, "p1", "_")).toEqual({ body: "general" });
    expect(loadDraft(TOKEN, "p1", "1")).toEqual({});
  });
});

describe("sending an answer", () => {
  const fetchMock = vi.fn();
  beforeEach(() => {
    localStorage.clear();
    fetchMock.mockReset();
    vi.stubGlobal("fetch", fetchMock);
  });
  afterEach(() => vi.unstubAllGlobals());
  const ok = () => new Response(JSON.stringify({ success: true, data: msg("m1", 1) }), { status: 201 });
  const answer = { pageId: "p1", point: "1.1", baseHash: "h", name: "Vera" };

  it("sends JSON with both headers, and the text to amend apart from the comment", async () => {
    fetchMock.mockResolvedValue(ok());
    await postSharedMessage(TOKEN, { ...answer, verdict: "approve", amendedText: "Mejor así" });
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/v1/shared-docs/messages");
    expect(init.method).toBe("POST");
    expect(init.headers["X-Doc-Share"]).toBe(TOKEN);
    expect(init.headers["X-Doc-Responder"]).toBe(responderKey(TOKEN));
    expect(JSON.parse(init.body)).toEqual({ ...answer, verdict: "approve", amendedText: "Mejor así" });
  });

  // Con un fichero va multipart; el navegador pone el `Content-Type` con su
  // frontera, y uno puesto a mano la rompería.
  // Atrapa también perder el voto al llevar fotos: un «sí» con su portada
  // manda `verdict` en el formulario, y cada fichero como un `file` más.
  it("sends files as a form, with the vote, without a Content-Type of its own", async () => {
    fetchMock.mockResolvedValue(ok());
    const a = new File(["png"], "foto.png", { type: "image/png" });
    const b = new File(["pdf"], "plano.pdf", { type: "application/pdf" });
    await postSharedMessage(TOKEN, { ...answer, verdict: "approve", amendedText: "Así", body: "mira" }, [a, b]);
    const init = fetchMock.mock.calls[0][1];
    const form = init.body as FormData;
    expect(form).toBeInstanceOf(FormData);
    expect(form.getAll("file")).toEqual([a, b]);
    expect(form.get("point")).toBe("1.1");
    expect(form.get("body")).toBe("mira");
    expect(form.get("verdict")).toBe("approve");
    expect(form.get("amendedText")).toBe("Así");
    expect(form.get("choice")).toBeNull();
    expect(init.headers["Content-Type"]).toBeUndefined();
  });

  it("says when the files do not fit, before sending", () => {
    const f = (bytes: number) => ({ size: bytes }) as File;
    expect(filesProblem([f(1), f(1)])).toBeNull();
    expect(filesProblem(Array.from({ length: 9 }, () => f(1)))).toBe("too-many-files");
    expect(filesProblem([f(31 << 20)])).toBe("too-large");
    expect(filesProblem([f(26 << 20), f(26 << 20)])).toBe("too-large");
  });

  // Un «no» nunca es mudo: la clave estable y la frase del servidor llegan.
  it("turns a refusal into its code and reason, and a 404 into «gone»", async () => {
    fetchMock.mockResolvedValueOnce(new Response(JSON.stringify({ success: false, error: "field-not-allowed", message: "no choice here" }), { status: 422 }));
    const err = await postSharedMessage(TOKEN, answer).catch((e) => e);
    expect(err).toBeInstanceOf(SharedDocRefused);
    expect(err).toMatchObject({ status: 422, code: "field-not-allowed", reason: "no choice here" });
    fetchMock.mockResolvedValueOnce(new Response("", { status: 404 }));
    await expect(postSharedMessage(TOKEN, answer)).rejects.toBeInstanceOf(SharedDocGone);
  });
});

describe("merging the poll's messages", () => {
  it("adds what is new in order of seq, and ignores what it already had", () => {
    const have = [msg("a", 1), msg("c", 3)];
    expect(mergeMessages(have, [msg("b", 2), msg("c", 3)]).map((m) => m.id)).toEqual(["a", "b", "c"]);
  });

  // Atrapa devolver una lista nueva sin novedades: cada sondeo repintaría la
  // página y volvería a montar las celdas de sus tablas.
  it("gives back the very same list when nothing is new", () => {
    const have = [msg("a", 1)];
    expect(mergeMessages(have, [msg("a", 1)])).toBe(have);
    expect(mergeMessages(have, [])).toBe(have);
  });
});
