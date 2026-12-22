import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { tocaLaCampana } from "@/hooks/use-report-events";

/**
 * Un tipo de evento nuevo hay que darlo de alta en **dos** sitios, y olvidarse
 * de uno no rompe nada de forma visible: simplemente ese aviso no llega. Que
 * lleguen todos al repartidor lo guarda `use-report-events.web.test.ts`; hasta
 * que el stream fue del core, en un navegador había una tercera lista a mano, y
 * se quedaron fuera cuatro.
 */

describe("dar de alta el evento de una reunión", () => {
  // 1) La campana: sin esto suena la tarjeta pero no queda constancia, y quien
  // no estaba delante no se entera nunca de que hubo reunión.
  it("deja fila en la campana", () => {
    expect(tocaLaCampana("meeting:reminder")).toBe(true);
  });

  it("y no cambia lo que ya dejaba o no dejaba", () => {
    expect(tocaLaCampana("chat:message")).toBe(true);
    // La llamada no deja fila a propósito: tiene tarjeta y caduca en veinte
    // segundos, así que una fila sería un aviso de algo que ya no se puede
    // contestar.
    expect(tocaLaCampana("voice.ring")).toBe(false);
    expect(tocaLaCampana("cualquier:cosa")).toBe(false);
  });

  // 2) El switch que reparte: sin el `case`, el evento cae en el `default` y se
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

  it("no deja fila en la campana", () => {
    expect(tocaLaCampana("voice.moved")).toBe(false);
  });
});

// Que el otro leyó: llega a una sola persona y no deja fila en la campana.
describe("dar de alta la lectura de un directo", () => {
  const source = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");
  it("el repartidor la atiende y la campana no suena", () => {
    expect(source()).toContain('case "dm:read":');
    expect(tocaLaCampana("dm:read")).toBe(false);
  });
});

// Un mensaje del chat de una llamada: llega a la org y no deja fila.
describe("dar de alta el chat de la llamada", () => {
  const source = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");
  it("el repartidor lo atiende y la campana no suena", () => {
    expect(source()).toContain('case "call:message":');
    expect(tocaLaCampana("call:message")).toBe(false);
  });
});
