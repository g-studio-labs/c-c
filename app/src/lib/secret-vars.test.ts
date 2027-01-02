import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { exposedSecrets } from "./secret-vars";

// La misma tabla que leen el backend y la nativa.
const table: { declared: { name: string }[]; cases: { vars: Record<string, unknown>; want: string[] }[] } = JSON.parse(readFileSync(path.resolve(__dirname, "../../../backend/internal/core/domain/testdata/secret_vars.json"), "utf8"));

describe("exposedSecrets", () => {
  it.each(table.cases)("$vars", ({ vars, want }) => {
    expect(exposedSecrets(vars, table.declared)).toEqual(want);
  });
});
