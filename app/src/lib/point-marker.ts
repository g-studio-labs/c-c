import { markerSpans } from "@/lib/doc-points";

/**
 * Cambia cada marcador `[[1.1 aprobar]]` de un texto por una ficha
 * (`<point-chip data-point-id>`), en `Markdown.tsx`. Quien lee no tiene que ver
 * la sintaxis: el tipo no se ve como palabra, se ve en lo que ofrece la ficha.
 *
 * Trabaja sobre los **nodos de texto** del árbol de markdown, así que lo que
 * ya es código (de valla o en línea) no se toca, y la forma escapada que
 * deja el editor web (`\[\[1.1\]\]`) llega aquí ya como `[[1.1]]`. Un marcador
 * con el tipo mal escrito se queda como texto, para que quien redacta lo vea.
 */

interface MdNode {
  type: string;
  value?: string;
  children?: MdNode[];
  data?: { hName: string; hProperties: Record<string, string> };
}

// Dentro de un enlace una ficha sería un botón dentro de un `<a>`.
const UNTOUCHED = new Set(["code", "inlineCode", "link", "linkReference", "definition"]);

function pieces(text: MdNode): MdNode[] {
  const spans = markerSpans(text.value ?? "");
  if (!spans.length) return [text];
  const out: MdNode[] = [];
  let pos = 0;
  for (const { start, end, id } of spans) {
    if (start > pos) out.push({ type: "text", value: text.value!.slice(pos, start) });
    out.push({ type: "pointMarker", data: { hName: "point-chip", hProperties: { "data-point-id": id } } });
    pos = end;
  }
  if (pos < text.value!.length) out.push({ type: "text", value: text.value!.slice(pos) });
  return out;
}

function walk(node: MdNode) {
  if (!node.children || UNTOUCHED.has(node.type)) return;
  node.children = node.children.flatMap((child) => {
    if (child.type === "text") return pieces(child);
    walk(child);
    return [child];
  });
}

export function remarkPointMarkers() {
  return (tree: MdNode) => walk(tree);
}
