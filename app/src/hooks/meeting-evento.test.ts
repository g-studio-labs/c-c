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
