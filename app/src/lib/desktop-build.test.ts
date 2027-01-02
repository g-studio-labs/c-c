import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

/**
 * La app de escritorio no lleva el core compilado para el navegador, y quien
 * publica su release no lo genera: con el alias apuntando a `wasm/pkg`, la
 * versión salía sin instaladores.
 */
// En otro proceso: Vite no carga su configuración dentro de jsdom.
function coreFor(mode: string, command: "build" | "serve"): string {
  const read = `import { loadConfigFromFile } from "vite";
    const { config } = await loadConfigFromFile(${JSON.stringify({ mode, command })});
    process.stdout.write(config.resolve.alias["cac-web"]);`;
  return execFileSync("node", ["--input-type=module", "-e", read], { encoding: "utf-8" });
}

describe("the core a build takes", () => {
  it.each([
    ["production", "build"],
    ["development", "serve"],
  ] as const)("outside the web (%s, %s) is a file that is in the repository", (mode, command) => {
    const file = coreFor(mode, command);
    expect(file).not.toContain(path.join("wasm", "pkg"));
    expect(existsSync(file)).toBe(true);
  });

  it("for the web is the compiled one", () => {
    expect(coreFor("web", "build")).toContain(path.join("wasm", "pkg", "cac_web.js"));
  });
});
