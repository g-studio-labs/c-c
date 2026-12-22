import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const fuente = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");

describe("los avisos de las llamadas", () => {
  // Alguien pidiendo entrar no es asunto de toda la organización: se avisa a
  // quien está en esa reunión y a quien la abrió.
  it("la sala de espera avisa sólo a quien le toca", () => {
    const f = fuente();
    const rama = f.slice(f.indexOf('case "call:knock":'), f.indexOf('case "voice.ring.cancel":'));
    expect(rama).toContain("onKnock(");
    expect(rama).toMatch(/aqui \|\| mia/);
  });
});
