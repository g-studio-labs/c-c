import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

/**
 * Un tipo de evento nuevo hay que darlo de alta en **dos** sitios, y olvidarse
 * de uno no rompe nada de forma visible: simplemente ese aviso no llega. Que
 * lleguen todos al repartidor lo guarda `use-report-events.web.test.ts`; hasta
 * que el stream fue del core, en un navegador había una tercera lista a mano, y
 * se quedaron fuera cuatro.
 */

describe("dar de alta el evento de una reunión", () => {
  // El switch que reparte: sin el `case`, el evento cae en el `default` y se
  // descarta en silencio.
  it("el repartidor lo atiende", () => {
    const fuente = readFileSync(
      join(process.cwd(), "src/hooks/use-report-events.ts"),
      "utf-8",
    );
    expect(fuente).toContain('case "meeting:reminder":');
  });

});

// La mudanza de una llamada: el mismo alta en dos sitios, y sin fila en la
// campana — es un cambio de sala, no algo que quede pendiente de leer.
describe("dar de alta la mudanza de una llamada", () => {
  const fuente = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");

  it("el repartidor la atiende", () => {
    expect(fuente()).toContain('case "voice.moved":');
  });
});

// Un mensaje del chat de una llamada: llega a la org.
describe("dar de alta el chat de la llamada", () => {
  const source = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");
  it("el repartidor lo atiende", () => {
    expect(source()).toContain('case "call:message":');
  });
});
