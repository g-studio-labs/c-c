/**
 * Los puntos de una página compartida (command-and-control-577, D1): lo que un
 * enlace deja aprobar, elegir o contestar, marcado en el markdown con
 * `[[<id>]]` o `[[<id> <tipo>]]`.
 *
 * Este parser es **el mismo** que `ParsePoints` de Go y `parse_points` del
 * core de Rust: el servidor registra los puntos con el suyo, y aquí se
 * necesitan los mismos para saber cuáles de los marcadores de una página valen
 * (y en qué orden) sin pedírselo al servidor. Lo que los ata es
 * `core/tests/fixtures/doc_points.json`, que escribe Go y lee
 * `doc-points.test.ts`.
 *
 * No calcula el hash: lo guarda el servidor y la web no lo usa.
 */

export type PointKind = "aprobar" | "elegir" | "dato";
export type PointBlock = "row" | "item" | "heading" | "paragraph";
export type PointWarnKind = "duplicate" | "second-in-block" | "bad-kind" | "bad-options";

export interface DocPoint {
  id: string;
  kind: PointKind;
  options: string[];
  text: string;
  block: PointBlock;
}

export interface PointWarning {
  id: string;
  kind: PointWarnKind;
}

const MAX_POINT_TEXT = 1000;

// El `\s` de RE2 (el de Go) es sólo ASCII; el de JS no. Y el espacio de «las
// palabras» (`Fields`, `split_whitespace`) es el de Unicode, sin U+FEFF.
const SPACE_CHARS = " \\t\\n\\f\\r";
const RE_SPACE = `[${SPACE_CHARS}]`;
const UNICODE_SPACE = "\\t\\n\\v\\f\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000";
const WORDS = new RegExp(`[${UNICODE_SPACE}]+`, "g");
const EDGES = new RegExp(`^[${UNICODE_SPACE}]+|[${UNICODE_SPACE}]+$`, "g");

const MARKER = new RegExp(
  String.raw`\\?\[\\?\[([^\[\]\\${SPACE_CHARS}]+)(?:${RE_SPACE}+([^\[\]\\]*))?\\?\]\\?\]`,
  "g",
);
const ID = /^[0-9A-Za-z][0-9A-Za-z.-]{0,19}$/;
const OPTION = /^[0-9A-Za-z-]{1,20}$/;
const LIST_ITEM = new RegExp(String.raw`^${RE_SPACE}*(?:[-*+]|\d{1,9}[.)])${RE_SPACE}+`);

const trimWs = (text: string) => text.replace(EDGES, "");
const collapse = (text: string) => trimWs(text).replace(WORDS, " ");

interface Marker {
  start: number;
  end: number;
  id: string;
  kind: PointKind | "";
  options: string[];
  warn: PointWarnKind | "";
}

/** Un código en línea se enmascara con espacios del mismo largo: ahí un marcador es texto. */
function maskInlineCode(line: string): string {
  return line.replace(/`[^`]*`/g, (s) => " ".repeat(s.length));
}

function parseKind(rest: string): Pick<Marker, "kind" | "options" | "warn"> {
  if (rest === "" || rest === "aprobar") return { kind: "aprobar", options: [], warn: "" };
  if (rest === "dato") return { kind: "dato", options: [], warn: "" };
  if (rest.startsWith("elegir:")) {
    const options = rest.slice("elegir:".length).split(",");
    const distinct = new Set(options);
    if (options.length < 2 || options.length > 8 || distinct.size !== options.length || options.some((o) => !OPTION.test(o))) {
      return { kind: "", options: [], warn: "bad-options" };
    }
    return { kind: "elegir", options, warn: "" };
  }
  return { kind: "", options: [], warn: "bad-kind" };
}

/**
 * Los marcadores de una línea. Un id que no cumple su forma no es un
 * marcador: se queda como texto, sin aviso.
 */
function findMarkers(line: string): Marker[] {
  const masked = maskInlineCode(line);
  const out: Marker[] = [];
  for (const m of masked.matchAll(MARKER)) {
    if (!ID.test(m[1])) continue;
    const parsed = parseKind(trimWs(m[2] ?? ""));
    out.push({ start: m.index, end: m.index + m[0].length, id: m[1], ...parsed });
  }
  return out;
}

/**
 * Los marcadores de un texto que valen sintácticamente (sin aviso): lo que se
 * pinta como ficha. Uno con el tipo mal escrito se queda como texto, para que
 * quien redacta lo vea.
 */
export function markerSpans(text: string): { start: number; end: number; id: string }[] {
  return findMarkers(text)
    .filter((m) => m.warn === "")
    .map(({ start, end, id }) => ({ start, end, id }));
}

function removeMarkers(line: string, markers: Marker[]): string {
  let out = "";
  let pos = 0;
  for (const m of markers) {
    out += line.slice(pos, m.start);
    pos = m.end;
  }
  return out + line.slice(pos);
}

const stripMarkers = (s: string) => removeMarkers(s, findMarkers(s));

function clip(text: string): string {
  const s = collapse(text);
  const chars = [...s];
  return chars.length > MAX_POINT_TEXT ? trimWs(chars.slice(0, MAX_POINT_TEXT).join("")) : s;
}

const isTableRow = (line: string) => trimWs(line).startsWith("|");

function isTableSeparator(line: string): boolean {
  const t = trimWs(line).replace(/^\|+|\|+$/g, "");
  return t.replace(/^[-:| ]+/, "") === "" && t.includes("-");
}

const startsIndented = (line: string) => line.startsWith(" ") || line.startsWith("\t");
const isListItem = (line: string) => LIST_ITEM.test(line);

function markdownHeading(line: string): { text: string; level: number } {
  let n = 0;
  while (n < line.length && line[n] === "#") n++;
  if (n < 1 || n > 6 || !line.slice(n).startsWith(" ")) return { text: "", level: 0 };
  return { text: trimWs(trimWs(line.slice(n)).replace(/#+$/, "")), level: n };
}

function scanLines(body: string): { line: string; code: boolean; level: number }[] {
  let fence = "";
  return body.split("\n").map((line) => {
    const t = line.replace(/^[ \t]+/, "");
    const marker = t.startsWith("```") ? "```" : t.startsWith("~~~") ? "~~~" : "";
    if (fence === "" && marker !== "") fence = marker;
    else if (fence !== "" && marker === fence) fence = "";
    const code = fence !== "" || marker !== "";
    return { line, code, level: code ? 0 : markdownHeading(line).level };
  });
}

function rowText(line: string, markers: Marker[]): string {
  const clean = removeMarkers(line, markers).replaceAll("\\|", "\0");
  return clean
    .split("|")
    .map((c) => collapse(c.replaceAll("\0", "|")))
    .filter((c) => c !== "")
    .join(" | ");
}

/**
 * Los puntos de un cuerpo en el orden en que aparecen, y lo que no pudo
 * aceptar. El bloque de un punto es su fila de tabla, su elemento de lista
 * (con las líneas que continúan), su título (con la sección hasta el siguiente
 * de su nivel o superior) o su párrafo.
 */
export function parsePoints(body: string): { points: DocPoint[]; warnings: PointWarning[] } {
  const scanned = scanLines(body);
  const lines = scanned.map((l) => l.line);
  const code = scanned.map((l) => l.code);
  const level = scanned.map((l) => l.level);
  const markers = lines.map(findMarkers);
  const n = lines.length;
  const points: DocPoint[] = [];
  const warnings: PointWarning[] = [];
  const seen = new Set<string>();

  const register = (block: PointBlock, from: number, to: number, text: () => string) => {
    let taken = false;
    for (let i = from; i < to; i++) {
      for (const m of markers[i]) {
        if (m.warn !== "") {
          warnings.push({ id: m.id, kind: m.warn });
        } else if (taken) {
          warnings.push({ id: m.id, kind: "second-in-block" });
        } else if (seen.has(m.id)) {
          warnings.push({ id: m.id, kind: "duplicate" });
          taken = true;
        } else {
          seen.add(m.id);
          taken = true;
          points.push({ id: m.id, kind: m.kind as PointKind, options: m.options, text: text(), block });
        }
      }
    }
  };

  let i = 0;
  while (i < n) {
    if (code[i] || trimWs(lines[i]) === "") {
      i++;
    } else if (level[i] > 0) {
      const start = i;
      let end = start + 1;
      while (end < n && (code[end] || level[end] === 0 || level[end] > level[start])) end++;
      register("heading", start, start + 1, () => {
        const parts = [stripMarkers(markdownHeading(lines[start]).text)];
        for (let j = start + 1; j < end; j++) if (!code[j]) parts.push(stripMarkers(lines[j]));
        return clip(parts.join(" "));
      });
      i++;
    } else if (isTableRow(lines[i])) {
      if (!isTableSeparator(lines[i])) {
        const row = i;
        register("row", row, row + 1, () => clip(rowText(lines[row], markers[row])));
      }
      i++;
    } else if (isListItem(lines[i])) {
      const start = i;
      let end = i + 1;
      while (end < n && !code[end] && trimWs(lines[end]) !== "" && startsIndented(lines[end]) && !isTableRow(lines[end]) && !isListItem(lines[end])) end++;
      register("item", start, end, () => {
        const first = removeMarkers(lines[start], markers[start]).replace(LIST_ITEM, "");
        const parts = [first];
        for (let j = start + 1; j < end; j++) parts.push(removeMarkers(lines[j], markers[j]));
        return clip(parts.join(" "));
      });
      i = end;
    } else {
      const start = i;
      let end = i + 1;
      while (end < n && !code[end] && trimWs(lines[end]) !== "" && level[end] === 0 && !isTableRow(lines[end]) && !isListItem(lines[end])) end++;
      register("paragraph", start, end, () => {
        const parts: string[] = [];
        for (let j = start; j < end; j++) parts.push(removeMarkers(lines[j], markers[j]));
        return clip(parts.join(" "));
      });
      i = end;
    }
  }
  return { points, warnings };
}
