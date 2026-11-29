import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

import { markerSpans, parsePoints } from "@/lib/doc-points";

interface Case {
  name: string;
  body: string;
  points: { id: string; kind: string; options: string[]; text: string; hash: string; block: string }[];
  warnings: { id: string; kind: string }[];
}

// El contrato lo escribe Go (`docPointsContract`); el core de Rust lo lee con
// el mismo propósito. Aquí se lee sin el hash: lo guarda el servidor.
const cases = (
  JSON.parse(readFileSync(resolve(__dirname, "../../../core/tests/fixtures/doc_points.json"), "utf8")) as { cases: Case[] }
).cases;

describe("the TypeScript point parser", () => {
  it("has the contract's cases to read", () => {
    expect(cases.length).toBeGreaterThan(20);
  });

  // Atrapa cualquier regla del parser de Go que éste no copie: el `\|` de una
  // celda, la sección de un título, la forma escapada, el código en línea, un
  // segundo marcador por bloque, el `\s` ASCII del id.
  it.each(cases.map((c) => [c.name, c] as const))("gives what Go gives: %s", (_name, c) => {
    const got = parsePoints(c.body);
    expect(got.points).toEqual(c.points.map(({ hash: _hash, ...rest }) => rest));
    expect(got.warnings).toEqual(c.warnings);
  });
});

describe("the markers that are painted as chips", () => {
  it("skips a marker with a misspelled kind, so whoever writes it sees it", () => {
    expect(markerSpans("a [[1 aprobado]] b")).toEqual([]);
    expect(markerSpans("a [[1 aprobar]] b").map((m) => m.id)).toEqual(["1"]);
  });

  it("does not look inside inline code", () => {
    expect(markerSpans("usa `[[1.2]]` así y [[1.3]]").map((m) => m.id)).toEqual(["1.3"]);
  });

  it("takes the escaped form the web editor saves", () => {
    expect(markerSpans("\\[\\[1.1 elegir:A,B\\]\\]").map((m) => m.id)).toEqual(["1.1"]);
  });
});
