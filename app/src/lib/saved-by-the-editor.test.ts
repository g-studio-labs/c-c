import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { Editor } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import Link from "@tiptap/extension-link";
import { Markdown } from "tiptap-markdown";

import { tableExtensions } from "@/components/markdown/table";
import { parsePoints } from "@/lib/doc-points";

/**
 * Lo que el editor web guarda de una página con puntos. Escapa los corchetes
 * (`\[\[1.1\]\]`), y el parser tiene que seguir viéndolos: si no, los puntos
 * «se retiran» solos tras guardar desde la web (plan v2, riesgos).
 */

const ORIGINAL = [
  "## Títulos",
  "",
  "| # | Página | Hoy |",
  "|---|---|---|",
  "| [[1.1 aprobar]] | Inicio | Dra. Demo |",
  "| [[1.2 elegir:A,B]] | Otra | X |",
  "",
  "- [[4.1 dato]] ¿La foto es el doctor?",
  "- [[4.2]] ¿El logo es oficial?",
  "",
  "## 3. Título [[3]]",
  "",
  "Texto del punto.",
  "",
  "Un párrafo [[5 aprobar]] suelto con `[[9]]` en código.",
  "",
].join("\n");

let editor: Editor | null = null;
afterEach(() => {
  editor?.destroy();
  editor = null;
  document.body.innerHTML = "";
});

function savedBy(body: string): string {
  const el = document.createElement("div");
  document.body.appendChild(el);
  // Las mismas extensiones y opciones de Markdown que `MarkdownEditor`.
  editor = new Editor({
    element: el,
    extensions: [
      StarterKit.configure({ link: false }),
      Link,
      ...tableExtensions,
      Markdown.configure({ html: false, breaks: true, linkify: true, transformPastedText: true }),
    ],
    content: body,
  });
  return (editor.storage as unknown as { markdown: { getMarkdown: () => string } }).markdown.getMarkdown();
}

describe("a page saved by the web editor", () => {
  const saved = savedBy(ORIGINAL);

  it("escapes the brackets, which is the form the parser has to accept", () => {
    expect(saved).toContain("\\[\\[1.1 aprobar\\]\\]");
    expect(saved).toContain("`[[9]]`");
  });

  // Atrapa que el parser deje de aceptar la forma escapada, o que el editor
  // cambie cómo guarda y el contrato quede describiendo otra cosa.
  it("keeps every point, with its kind and options", () => {
    const before = parsePoints(ORIGINAL).points.map(({ id, kind, options }) => ({ id, kind, options }));
    const after = parsePoints(saved).points.map(({ id, kind, options }) => ({ id, kind, options }));
    expect(after).toEqual(before);
    expect(after.map((p) => p.id)).toEqual(["1.1", "1.2", "4.1", "4.2", "3", "5"]);
  });

  it("is the very body Go's contract carries", () => {
    const contract = JSON.parse(readFileSync(resolve(__dirname, "../../../core/tests/fixtures/doc_points.json"), "utf8")) as {
      cases: { name: string; body: string }[];
    };
    expect(contract.cases.find((c) => c.name === "saved_by_the_web_editor")?.body).toBe(saved);
  });
});
