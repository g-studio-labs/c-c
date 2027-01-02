import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { browserCheck } from "../../web/browser-check.plugin";

/**
 * The notice of a browser that is too old. Each missing piece on its own has
 * to bring it up: one that is not looked at is a blank or unreadable page. The
 * real old browsers are in `browsers/run-local.sh`.
 */
const run = () => new Function(browserCheck())();
const notice = () => document.getElementById("unsupported-browser");

beforeEach(() => {
  vi.stubGlobal("CSS", { supports: () => true });
  vi.stubGlobal("CSSPropertyRule", class {});
  vi.stubGlobal("navigator", { language: "en-US" });
});
afterEach(() => {
  vi.unstubAllGlobals();
  notice()?.remove();
});

describe("a browser that is too old", () => {
  it("says nothing in one that has everything", () => {
    run();
    expect(notice()).toBeNull();
  });

  it.each([
    ["the lookbehind of Safari 16.4", () => vi.stubGlobal("RegExp", class { constructor() { throw new SyntaxError("invalid group specifier name"); } })],
    ["color-mix, of Chrome 111", () => vi.stubGlobal("CSS", { supports: () => false })],
    ["any CSS.supports", () => vi.stubGlobal("CSS", undefined)],
    ["@property, of Firefox 128", () => vi.stubGlobal("CSSPropertyRule", undefined)],
  ])("is told without %s", (_, lack) => {
    lack();
    run();
    expect(notice()?.textContent).toContain("Safari 17.4");
  });

  it("is told in the language of the browser", () => {
    vi.stubGlobal("CSSPropertyRule", undefined);
    vi.stubGlobal("navigator", { language: "es-MX" });
    run();
    expect(notice()?.lang).toBe("es");
    expect(notice()?.textContent).toContain("demasiado antiguo");
  });
});
