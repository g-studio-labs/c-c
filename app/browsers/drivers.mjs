// The same few gestures on two ways of driving a browser: Playwright (Firefox,
// Chromium and its own WebKit) and `safaridriver`, with nothing but `fetch`, so
// that the Mac installs nothing.
//
// An element is found with an expression that runs in the page.
import { spawn } from "node:child_process";
import { setTimeout as sleep } from "node:timers/promises";

export async function playwrightDriver(name, from) {
  const { default: playwright } = await import(from);
  const browser = await playwright[name].launch();
  const context = await browser.newContext({ locale: "en-US" });
  let page = await context.newPage();
  const tabs = [page];
  const element = async (expression) => (await page.evaluateHandle(expression)).asElement();
  return {
    version: `${name} ${browser.version()} (Playwright)`,
    // Whether it loaded is for the journey to look at: a live stream keeps some
    // old Firefox from ever saying so.
    open: (url) => page.goto(url, { waitUntil: "commit" }),
    reload: () => page.reload({ waitUntil: "commit" }),
    run: (expression) => page.evaluate(expression),
    click: async (expression) => (await element(expression)).click(),
    type: async (expression, text) => (await element(expression)).type(text),
    clear: async (expression) => (await element(expression)).fill(""),
    async newTab() {
      tabs.push((page = await context.newPage()));
      return tabs.length - 1;
    },
    async tab(n) {
      page = tabs[n];
      await page.bringToFront();
    },
    screenshot: () => page.screenshot(),
    close: () => browser.close(),
  };
}

const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";

/** `safaridriver`, started and stopped here. */
export async function safariDriver(port = 4477) {
  const child = spawn("/usr/bin/safaridriver", ["--port", String(port)], { stdio: "inherit" });
  try {
    return await webDriver(`http://localhost:${port}`, "safari", () => child.kill());
  } catch (error) {
    child.kill();
    throw error;
  }
}

/** Any other that is already up: geckodriver, chromedriver. */
export async function webDriver(endpoint, browserName, stop = () => {}) {
  const ask = async (method, path, body) => {
    const reply = await fetch(`${endpoint}${path}`, { method, body: body && JSON.stringify(body), headers: { "Content-Type": "application/json" } });
    const { value } = await reply.json();
    if (!reply.ok) throw new Error(`${method} ${path}: ${value?.error}: ${value?.message}`);
    return value;
  };
  for (let i = 0; !(await ask("GET", "/status").then(() => true, () => false)); i++) {
    if (i === 50) throw new Error(`no driver answers at ${endpoint}; Safari wants \`sudo safaridriver --enable\` first`);
    await sleep(200);
  }
  const session = await ask("POST", "/session", { capabilities: { alwaysMatch: { browserName } } });
  const at = `/session/${session.sessionId}`;
  const run = (expression) => ask("POST", `${at}/execute/sync`, { script: `return (${expression});`, args: [] });
  const element = async (expression) => (await run(expression))[ELEMENT];
  const tabs = [await ask("GET", `${at}/window`)];
  return {
    version: `${session.capabilities.browserName} ${session.capabilities.browserVersion} (${session.capabilities.platformName})`,
    open: (url) => ask("POST", `${at}/url`, { url }),
    reload: () => ask("POST", `${at}/refresh`, {}),
    run,
    click: async (expression) => ask("POST", `${at}/element/${await element(expression)}/click`, {}),
    type: async (expression, text) => ask("POST", `${at}/element/${await element(expression)}/value`, { text }),
    clear: async (expression) => ask("POST", `${at}/element/${await element(expression)}/clear`, {}),
    async newTab() {
      const { handle } = await ask("POST", `${at}/window/new`, { type: "tab" });
      tabs.push(handle);
      await ask("POST", `${at}/window`, { handle });
      return tabs.length - 1;
    },
    tab: (n) => ask("POST", `${at}/window`, { handle: tabs[n] }),
    screenshot: async () => Buffer.from(await ask("GET", `${at}/screenshot`), "base64"),
    async close() {
      await ask("DELETE", at).catch(() => {});
      stop();
    },
  };
}
