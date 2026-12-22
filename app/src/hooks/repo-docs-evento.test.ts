import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

/**
 * `repo-docs:changed`: un push cambió los .md de un repo. Tiene que tener su
 * rama. Mutante: la rama sin `refreshRepo`.
 */
const fuente = () => readFileSync(join(process.cwd(), "src/hooks/use-report-events.ts"), "utf-8");

describe("el evento repo-docs:changed", () => {
  it("refresca lo de ese repo", () => {
    const s = fuente();
    const rama = s.slice(s.indexOf('case "repo-docs:changed":'));
    expect(rama.slice(0, 400)).toContain("refreshRepo(");
  });
});
