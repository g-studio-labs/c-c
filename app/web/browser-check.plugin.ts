import { readFileSync } from "node:fs";
import type { Plugin } from "vite";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

/** `browser-check.js` with the words of the catalogs in it. */
export function browserCheck(): string {
  const words = (language: string) => {
    const { oldTitle, oldBody, oldPhone } = JSON.parse(read(`../src/locales/${language}/common.json`)).start;
    return { title: oldTitle, body: oldBody, phone: oldPhone };
  };
  return read("./browser-check.js").replace("__TEXTS__", () => JSON.stringify({ en: words("en"), es: words("es") }));
}

/**
 * Puts it in the page, before the app. Only for the web: the desktop brings
 * its own engine. As a file with a hash, because the CSP takes no script
 * written in the page and nginx keeps what is in `assets/` for ever.
 */
export function browserCheckPlugin(): Plugin {
  let file = "";
  let base = "/";
  return {
    name: "cac-browser-check",
    apply: "build",
    configResolved(config) {
      base = config.base;
    },
    buildStart() {
      file = this.emitFile({ type: "asset", name: "browser-check.js", source: browserCheck() });
    },
    transformIndexHtml: {
      order: "post",
      handler: (_, { bundle }) => {
        const name = Object.values(bundle ?? {}).find((one) => one.type === "asset" && one.names.includes("browser-check.js"))?.fileName;
        if (!name) throw new Error(`browser-check.js was not written (${file})`);
        // At the end of the body, so that there is a body to write in. The app
        // is a module, and modules wait for the whole page.
        return [{ tag: "script", attrs: { src: base + name }, injectTo: "body" }];
      },
    },
  };
}
