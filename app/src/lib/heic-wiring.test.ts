import { afterEach, describe, expect, it, vi } from "vitest";

/**
 * Toda subida pasa sus HEIC a JPEG antes de salir (command-and-control-629):
 * las de la app y la web por `api.postForm`/`api.patchForm` (tareas, docs,
 * chat, DM, notas, posts, reportes), y la página pública de un enlace por
 * `postSharedMessage`. Aquí sólo se mira que lo que sale es lo convertido; qué
 * se convierte lo prueba `heic.test.ts`.
 *
 * Roturas que atrapa: quitar la conversión de cualquiera de los tres caminos.
 */
const converted = new File(["jpeg"], "foto.jpg", { type: "image/jpeg" });
const convertedForm = new FormData();
convertedForm.append("file", converted);

vi.mock("@/lib/heic", () => ({
  convertHeic: vi.fn(async () => converted),
  convertHeicInForm: vi.fn(async () => convertedForm),
}));

const { api } = await import("./api");
const { postSharedMessage } = await import("./shared-doc");

afterEach(() => vi.unstubAllGlobals());

function capture() {
  const fetch = vi.fn(async (_url: string, _init?: RequestInit) =>
    new Response(JSON.stringify({ success: true, data: { id: "m", url: "/x" } }), { status: 201 }),
  );
  vi.stubGlobal("fetch", fetch);
  return () => fetch.mock.calls[0][1]?.body;
}

const heicForm = () => {
  const form = new FormData();
  form.append("file", new File(["ftypheic"], "foto.HEIC"));
  return form;
};

describe("una subida sale con sus HEIC ya en JPEG", () => {
  it("por postForm", async () => {
    const body = capture();
    await api.postForm("/api/v1/tasks/t/attachments", heicForm());
    expect(body()).toBe(convertedForm);
  });

  it("por patchForm", async () => {
    const body = capture();
    await api.patchForm("/api/v1/reports/r/comments/c", heicForm());
    expect(body()).toBe(convertedForm);
  });

  it("por la página pública de un enlace", async () => {
    const body = capture();
    await postSharedMessage(
      "token",
      { pageId: "p", point: "1", baseHash: "h", name: "Val", body: "va" },
      [new File(["ftypheic"], "foto.HEIC")],
    );
    expect((body() as FormData).get("file")).toBe(converted);
  });
});
