import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

/**
 * The image of the web app carries the core inside. Breakages it catches: a
 * change to the core that is merged and never reaches the web; a base image
 * that changes on its own; a text of the app that stays out of the core.
 */
const read = (path: string) => readFileSync(join(process.cwd(), "..", path), "utf8");
const dockerfile = read("app/web/Dockerfile");

describe("the image of the web app", () => {
  it("is built again when the core changes", () => {
    const paths = read(".github/workflows/web.yml").split("workflow_dispatch")[0];
    for (const path of ["app/src/**", "core/**", "wasm/**", ".dockerignore"]) expect(paths).toContain(`- "${path}"`);
  });

  it("has every base by its sum", () => {
    const bases = [...dockerfile.matchAll(/^FROM (\S+)/gm)].map(([, base]) => base);
    expect(bases).toHaveLength(3);
    for (const base of bases) expect(base).toMatch(/@sha256:[0-9a-f]{64}$/);
  });

  it("compiles the core with the texts of this app, and compresses it", () => {
    expect(dockerfile).toContain("COPY app/src/locales /src/app/src/locales");
    expect(dockerfile).toMatch(/-name '\*\.wasm'.*gzip/);
    expect(read("app/web/nginx.conf")).toContain("gzip_static on;");
  });
});
