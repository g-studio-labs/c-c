import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Nothing of a person is left for the next one, in memory or stored.
 *
 * Breakages it catches: someone else coming in (here or from another tab) into
 * the page of the one before; a store that kept something the next person
 * reads; losing what was not sent when it is the same person who comes back;
 * a store that keeps its things where the rule does not reach.
 */
const stored = (id: string | null) =>
  localStorage.setItem("cac-auth", JSON.stringify({ state: { session: id && { id }, accessToken: id && "a" }, version: 0 }));

/** A page being loaded with what is stored. */
async function page() {
  vi.resetModules();
  const { sit } = await import("./seat");
  const reload = vi.fn();
  return { sit: (person: string | null) => sit(person, reload), reload };
}

beforeEach(() => localStorage.clear());

describe("whose page it is", () => {
  it("coming in to a page of nobody needs no reload, nor renewing", async () => {
    const { sit, reload } = await page();
    expect([sit(null), sit("ana"), sit("ana")]).toEqual([true, true, true]);
    expect(reload).not.toHaveBeenCalled();
    expect(localStorage.getItem("cac-owner")).toBe("ana");
  });

  it("leaving loads the page again", async () => {
    stored("ana");
    const { sit, reload } = await page();
    sit("ana");
    expect(sit(null)).toBe(false);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("someone else coming in directly loads it again, and shows nothing of theirs here", async () => {
    stored("ana");
    const { sit, reload } = await page();
    sit("ana");
    expect(sit("beto")).toBe(false);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("and so does someone else after a session that ran out", async () => {
    localStorage.setItem("cac-owner", "ana");
    stored(null);
    const { sit, reload } = await page();
    expect(sit(null)).toBe(true);
    expect(sit("beto")).toBe(false);
    expect(reload).toHaveBeenCalledTimes(1);
  });
});

describe("what is stored", () => {
  it("is dropped before the stores read it when the one who comes is another", async () => {
    localStorage.setItem("cac-owner", "ana");
    localStorage.setItem("cac-notes", "of ana");
    localStorage.setItem("cac-theme", "dark");
    stored("beto");
    await page();
    expect(Object.keys(localStorage).sort()).toEqual(["cac-auth", "cac-owner", "cac-theme"]);
    expect(localStorage.getItem("cac-owner")).toBe("beto");
  });

  it("is kept for the same person, also after their session ran out", async () => {
    localStorage.setItem("cac-owner", "ana");
    localStorage.setItem("cac-notes", "not sent yet");
    stored(null);
    const { sit, reload } = await page();
    sit("ana");
    expect(reload).not.toHaveBeenCalled();
    expect(localStorage.getItem("cac-notes")).toBe("not sent yet");
  });

  it("of a version that did not say whose it was is of whoever is in", async () => {
    localStorage.setItem("cac-notes", "of ana");
    stored("ana");
    await page();
    expect(localStorage.getItem("cac-notes")).toBe("of ana");
    expect(localStorage.getItem("cac-owner")).toBe("ana");
  });

  it("written by a page that was going away is dropped by the next", async () => {
    localStorage.setItem("cac-owner", "-");
    localStorage.setItem("cac-notes", "late");
    const { sit, reload } = await page();
    expect(localStorage.getItem("cac-notes")).toBeNull();
    sit("beto");
    expect(reload).not.toHaveBeenCalled();
  });
});

describe("a browser that does not behave", () => {
  const half = [
    { session: { id: "ana", username: "ana" } },
    { session: { id: "ana", username: "ana" }, accessToken: "a" },
    { session: { id: "ana" }, accessToken: "a", refreshToken: "r" },
  ];

  // El core no lee un registro así y dice que no hay nadie: recargar no lo cambia.
  it.each(half)("a session half stored does not load the page for ever: %o", async (state) => {
    localStorage.setItem("cac-auth", JSON.stringify({ state, version: 0 }));
    const { sit, reload } = await page();
    expect(sit(null)).toBe(true);
    expect(reload).not.toHaveBeenCalled();
  });

  it("whoever left in another tab while the page loaded does load it again", async () => {
    stored("ana");
    const { sit, reload } = await page();
    stored(null);
    expect(sit(null)).toBe(false);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("with the site's data blocked the page still opens", async () => {
    const blocked = vi.spyOn(window, "localStorage", "get").mockImplementation(() => {
      throw new DOMException("The operation is insecure.", "SecurityError");
    });
    try {
      const { sit, reload } = await page();
      expect([sit(null), sit("ana")]).toEqual([true, true]);
      expect(reload).not.toHaveBeenCalled();
    } finally {
      blocked.mockRestore();
    }
  });

  it("is looked after before any store reads what is stored", () => {
    const main = readFileSync(join(process.cwd(), "src/main.tsx"), "utf-8");
    expect(main.match(/^import .*$/m)?.[0]).toBe('import "./lib/core/seat";');
  });
});

describe("every store is covered", () => {
  const files = (dir: string): string[] =>
    readdirSync(dir).flatMap((name) => {
      const path = join(dir, name);
      if (statSync(path).isDirectory()) return files(path);
      return /\.tsx?$/.test(name) && !/\.test\.|\.d\.ts$|test-/.test(name) ? [path] : [];
    });
  const sources = files(join(process.cwd(), "src")).map((path) => [path, readFileSync(path, "utf-8")] as const);

  const persists = (text: string) => /\bpersist\(/.test(text) && text.includes("zustand/middleware");

  /** The name goes last, in the options: before it a store may have others. */
  const nameOf = (text: string) => {
    const name = [...text.matchAll(/\bname: ("[^"]+"|[A-Z_]+)/g)].pop()?.[1] ?? "none";
    return name.startsWith('"') ? name : (text.match(new RegExp(`const ${name} = ("[^"]+")`))?.[1] ?? name);
  };

  it("what a store keeps is under cac-", () => {
    const names = sources.filter(([, text]) => persists(text)).map(([path, text]) => `${path}: ${nameOf(text)}`);
    expect(names.length).toBeGreaterThan(12);
    expect(names.filter((name) => !name.includes(': "cac-'))).toEqual([]);
  });

  /**
   * Who keeps something by hand. Adding one here is saying why the next person
   * may find it, or that it goes under `cac-`.
   */
  const BY_HAND = [
    // Of this browser: whether it was offered the app, how wide a panel is.
    "src/components/InstallAppCard.tsx",
    "src/components/ui/sidebar.tsx",
    "src/lib/open-in-app.ts",
    // Of whoever holds a link, that has no account here.
    "src/lib/shared-doc.ts",
    "src/pages/JoinCall.tsx",
    // Under `cac-`.
    "src/lib/core-session.ts",
    "src/lib/core/library.ts",
    "src/lib/core/seat.ts",
    "src/lib/op-env.ts",
    "src/lib/push.ts",
    "src/store/auth.store.ts",
    "src/store/mywork.store.ts",
    "src/store/orgs.store.ts",
  ];

  it("and nobody else keeps anything by hand", () => {
    const byHand = sources
      .filter(([, text]) => /(?:local|session)Storage\b\s*[).,;[]|indexedDB\b|\bcaches\.|document\.cookie/.test(text.replace(/^\s*(\*|\/\/|\/\*).*$/gm, "")))
      .map(([path]) => path.slice(process.cwd().length + 1));
    expect(byHand.sort()).toEqual([...BY_HAND].sort());
  });
});
