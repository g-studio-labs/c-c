import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

/**
 * Los eventos del muro (#189) llegan a su store. Sin la rama, el muro abierto
 * no vería lo que publican los demás hasta recargar. Se lee el fuente, como las demás pruebas de este hook.
 */
const fuente = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");

describe("los eventos del muro", () => {
  it("van al store del muro", () => {
    expect(fuente()).toMatch(
      /case "post:new":\s*case "post:updated":\s*case "post:comment":\s*case "post:reaction":\s*case "post:deleted":\s*void usePostsStore\.getState\(\)\.onEvent\(/,
    );
  });
});
