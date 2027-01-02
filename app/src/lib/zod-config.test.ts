import { readFileSync } from "node:fs";
import { afterEach, expect, it, vi } from "vitest";

afterEach(() => vi.unstubAllGlobals());

it("a form is checked without asking to run code made on the spot", async () => {
  const made = vi.fn();
  vi.stubGlobal("Function", new Proxy(Function, { construct: (target, args) => (made(), Reflect.construct(target, args)) }));
  await import("./zod-config");
  const { z } = await import("zod");
  expect(z.object({ name: z.string().min(1) }).safeParse({ name: "" }).success).toBe(false);
  expect(made).not.toHaveBeenCalled();
});

it("is set before the app brings any form", () => {
  const main = readFileSync("src/main.tsx", "utf8");
  expect(main.indexOf("./lib/zod-config")).toBeGreaterThan(-1);
  expect(main.indexOf("./lib/zod-config")).toBeLessThan(main.indexOf("./App"));
});
