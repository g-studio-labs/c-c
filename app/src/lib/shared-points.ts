import { markerSpans } from "@/lib/doc-points";
import type { PublicMessage, PublicPoint } from "@/lib/shared-doc";

/**
 * Lo que se enseña de un punto en la página compartida, calculado de lo que
 * manda el servidor. Aquí no se decide nada: el consenso lo calcula el
 * servidor, y nadie lo convierte en «aprobado» solo (plan v2, D5).
 */

export type ChipState = "pending" | "answered" | "disagreement" | "applied" | "discarded";

/** Un mensaje de alguien de fuera: el equipo y los cambios de estado no cuentan como respuesta. */
const isAnswer = (m: PublicMessage) => m.kind === "message" && !m.team;

/**
 * Los mensajes nuevos entran por su id (el sondeo repite lo que ya estaba), en
 * orden de `seq`. Si no hay ninguno nuevo se devuelve **la misma lista**: un
 * sondeo sin novedades no debe repintar la página, que vuelve a montar las
 * celdas de sus tablas.
 */
export function mergeMessages(have: PublicMessage[], incoming: PublicMessage[]): PublicMessage[] {
  const known = new Set(have.map((m) => m.id));
  const fresh = incoming.filter((m) => !known.has(m.id));
  if (!fresh.length) return have;
  return [...have, ...fresh].sort((a, b) => a.seq - b.seq);
}

export const messagesOf = (messages: PublicMessage[], pageId: string, point: string) =>
  messages.filter((m) => m.pageId === pageId && m.point === point);

export function chipState(point: PublicPoint | undefined, thread: PublicMessage[]): { state: ChipState; answers: number } {
  const answers = thread.filter(isAnswer).length;
  if (point?.status === "applied") return { state: "applied", answers };
  if (point?.status === "discarded") return { state: "discarded", answers };
  if (point?.consensus.state === "disagreement") return { state: "disagreement", answers };
  return { state: answers > 0 ? "answered" : "pending", answers };
}

/** Si esta persona ya dijo algo en el punto: un voto, una opción, un texto o un fichero. */
export const answeredByMe = (thread: PublicMessage[]) => thread.some((m) => m.mine && m.kind === "message");

/**
 * Los puntos de la página que esta persona aún no ha contestado y que siguen
 * abiertos, en el orden en que están en la página.
 */
export function pendingFor(order: string[], points: Map<string, PublicPoint>, messages: PublicMessage[], pageId: string): string[] {
  return order.filter((id) => {
    const p = points.get(id);
    if (!p || p.retired || p.status === "applied" || p.status === "discarded") return false;
    return !answeredByMe(messagesOf(messages, pageId, id));
  });
}

/** El texto de un punto sin la sintaxis de las imágenes: `![hoy](…)` es ruido en un panel. */
export function plainPointText(text: string): string {
  return text.replace(/!\[([^\]]*)\]\([^)]*\)/g, (_all, alt: string) => (alt ? `[${alt}]` : "[imagen]"));
}

/** Si hay un nombre con el que contestar: uno puesto y, si el enlace trae lista, uno de la lista. */
export const isNamed = (name: string, roster: string[]) => name !== "" && (roster.length === 0 || roster.includes(name));

const isRow = (line: string) => line.trim().startsWith("|");
const isSeparatorRow = (line: string) => isRow(line) && /^[\s|:-]+$/.test(line) && line.includes("-");

/** Las celdas de una fila de tabla, con `\|` como parte de la celda. */
function rowCells(line: string): string[] {
  const inner = line.trim().replace(/^\|/, "").replace(/(?<!\\)\|$/, "");
  return inner
    .replaceAll("\\|", "\0")
    .split("|")
    .map((c) => c.replaceAll("\0", "|").trim());
}

/**
 * Lo que pregunta un punto, en markdown para el panel: si es una fila de
 * tabla, una lista «**Columna**: valor» con los títulos de su tabla (la fila
 * cruda, `a | b | c`, no se lee); si no, su texto. Sin imágenes, que en un
 * panel son ruido.
 */
export function pointDetail(body: string, id: string, text: string): string {
  const lines = body.split("\n");
  const at = lines.findIndex((l) => isRow(l) && markerSpans(l).some((m) => m.id === id));
  if (at < 0) return plainPointText(text);
  let top = at;
  while (top > 0 && isRow(lines[top - 1])) top--;
  if (top === at || !isSeparatorRow(lines[top + 1] ?? "")) return plainPointText(text);
  let row = lines[at];
  for (const m of markerSpans(row).reverse()) row = row.slice(0, m.start) + row.slice(m.end);
  const heads = rowCells(lines[top]);
  const items = rowCells(row).flatMap((cell, i) => {
    const value = plainPointText(cell).trim();
    if (!value) return [];
    const head = (heads[i] ?? "").trim();
    return [head && head !== "#" ? `- **${head}**: ${value}` : `- ${value}`];
  });
  return items.length ? items.join("\n") : plainPointText(text);
}
