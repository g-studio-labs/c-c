import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

/**
 * Un directo que un agente escribió con tu token llega con tu propio
 * `actorId` y `viaAgent`: el repartidor refresca la conversación y no la
 * descarta como eco (command-and-control-701).
 * Mutantes: volver a descartar todo lo propio; refrescar también lo propio
 * sin `viaAgent` (el eco de la app); sacar el aviso del autor.
 */
const rama = () => {
  const f = readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");
  return f.slice(f.indexOf('case "dm:message":'), f.indexOf("// ── El timbre de la voz"));
};

describe("un directo del agente propio", () => {
  it("refresca la conversación solo si lo escribió un agente", () => {
    const r = rama();
    expect(r).toMatch(/if \(mine\(p\)\) \{\s*if \(p\.viaAgent\) void useDMStore\.getState\(\)\.onIncoming\(p\.conversationId\);\s*break;\s*\}/);
  });

  it("no avisa ni suena por tus propias palabras", () => {
    const r = rama();
    expect(r.indexOf("if (mine(p))")).toBeLessThan(r.indexOf("toast.message"));
  });
});
