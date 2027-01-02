import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

// Como las demás pruebas de este hook: se lee el fuente, porque montar el
// stream entero para ver una rama del conmutador es más ruido que prueba.
const fuente = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");

describe("los eventos de la actividad llegan a su store", () => {
  it("un run va a la actividad", () => {
    expect(fuente()).toMatch(/case "ci:run":\s*useActivityStore\.getState\(\)\.onRun\(/);
  });
  it("y un deploy, además de al historial, a la actividad", () => {
    expect(fuente()).toMatch(/useActivityStore\.getState\(\)\.onDeployStatus\(dep\)/);
  });
  it("y el navegador se suscribe a los tres", () => {
    const src = fuente();
    for (const kind of ['"ci:run"', '"deploy:status"', '"deploy:log"', '"chat:message"', '"dm:message"']) {
      expect(src.indexOf(kind, src.indexOf("es.addEventListener") - 1500)).toBeGreaterThan(0);
    }
  });
});
