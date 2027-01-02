// What a person does in the web app, in one browser, on the built app served
// with the headers of production and a made-up backend (`server.mjs`).
//
//   node journey.mjs --dist <dist-web> --browser safari|firefox|webkit|chromium
//        [--out <folder>] [--playwright <module> | --webdriver <url>] [--expect works|public-only|nothing] [--probe-pdf]
//
// It leaves a screenshot of each step in the folder. When a step fails, also
// the page as it was; the rest are walked all the same. `--probe-pdf` writes down
// how the browser draws a PDF, piece by piece (`pdf-probe.mjs`).
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";

import { playwrightDriver, safariDriver, webDriver } from "./drivers.mjs";
import { probePdf, watchCanvas } from "./pdf-probe.mjs";
import { PDF, PDF_PATH, startServer } from "./server.mjs";

const { values: options } = parseArgs({
  options: {
    dist: { type: "string", default: "dist-web" },
    browser: { type: "string", default: "safari" },
    out: { type: "string", default: "browser-results" },
    playwright: { type: "string", default: "playwright" },
    webdriver: { type: "string" },
    expect: { type: "string", default: "works" },
    "probe-pdf": { type: "boolean", default: false },
  },
});
const catalogs = ["en", "es"].map((language) => JSON.parse(readFileSync(new URL(`../src/locales/${language}/common.json`, import.meta.url), "utf8")));
const anyOf = (key, section = "start") => JSON.stringify(catalogs.map((catalog) => catalog[section][key]));

const out = resolve(options.out);
mkdirSync(out, { recursive: true });
const server = await startServer(resolve(options.dist));
const control = async (what) => (await fetch(`${server.url}/__control/${what}`)).json();
const browser = options.webdriver
  ? await webDriver(options.webdriver, options.browser)
  : options.browser === "safari"
    ? await safariDriver()
    : await playwrightDriver(options.browser, options.playwright);
console.log(`== ${browser.version}`);

const WAIT_MS = 20_000;
async function until(what, condition) {
  const end = Date.now() + WAIT_MS;
  let last;
  while (Date.now() < end) {
    // A page on its way out answers nothing.
    last = await Promise.resolve(condition()).catch((error) => void (last = error));
    if (last) return last;
    await sleep(100);
  }
  throw new Error(`never: ${what}`);
}
const seen = (what, expression) => until(what, () => browser.run(`!!(${expression})`));
const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
const withText = (selector, text) => `[...document.querySelectorAll(${JSON.stringify(selector)})].find((one) => one.textContent.includes(${JSON.stringify(text)}))`;
const shows = (text) => `document.body.innerText.includes(${JSON.stringify(text)})`;
const LOGIN = q('input[type="password"]');
const INSIDE = `${q("main")} && !location.pathname.endsWith("/login")`;

async function enter(username) {
  await seen("the sign-in form", LOGIN);
  await browser.type(q('input[name="username"]'), username);
  await browser.type(LOGIN, "made-up-password");
  await browser.click(q('button[type="submit"]'));
  await seen(`${username} inside`, INSIDE);
}

const supported = {
  async "the core does not download: it is said, with a way to try again"() {
    await control("core-off");
    await browser.open(`${server.url}/app/login`);
    await seen("the notice", `${q('[role="alert"]')} && ${anyOf("failedTitle")}.some((text) => document.body.innerText.includes(text))`);
    await shot("core-off");
    await control("core-on");
    await browser.click(`[...document.querySelectorAll('[role="alert"] button')].find((one) => ${anyOf("retry")}.includes(one.textContent.trim()))`);
    await seen("the sign-in form after trying again", LOGIN);
    const { coreAnswers } = await control("state");
    assert.ok(coreAnswers.length > 0 && coreAnswers.every(({ encoding }) => encoding === "gzip"), `the core travels compressed: ${JSON.stringify(coreAnswers)}`);
    // What went wrong on purpose is not to be counted at the end.
    await control("reset");
  },
  async "signs in"() {
    assert.equal(await browser.run("isSecureContext && !!navigator.locks"), true, "a secure page with Web Locks");
    await enter("ana");
    await until("the live stream", async () => (await control("state")).streams > 0);
  },
  async "reloads and is still inside"() {
    await browser.reload();
    await seen("inside after the reload", INSIDE);
    const { logins, who } = await control("state");
    assert.deepEqual({ logins, who }, { logins: 1, who: "ana" });
  },
  async "my work"() {
    await browser.open(`${server.url}/app/my-work`);
    await seen("the task", shows("Made-up task of ana"));
  },
  async "opens a conversation and a message arrives live"() {
    await browser.open(`${server.url}/app/dm?c=c-1`);
    await seen("the thread", withText("[data-thread]", "A first made-up message"));
    await until("the live stream", async () => (await control("state")).streams > 0);
    const text = "¿Llegó en vivo? Sí, mañana 🚀";
    await control(`message?text=${encodeURIComponent(text)}`);
    await seen("the live message", withText("[data-thread]", text));
  },
  async "the token expires and the core renews it once"() {
    const before = (await control("state")).refreshes;
    await control("expire");
    await control(`message?text=${encodeURIComponent("After expiring")}`);
    await seen("the message after expiring", withText("[data-thread]", "After expiring"));
    const { refreshes, reused } = await control("state");
    assert.deepEqual({ refreshes: refreshes - before, reused }, { refreshes: 1, reused: 0 });
  },
  async "a PDF is drawn"() {
    await browser.run(watchCanvas);
    await control(`message?text=${encodeURIComponent("[invented.pdf](/api/v1/dm/c-1/attachments/a-1/raw)")}`);
    const canvas = q('[data-pdf-card="invented.pdf"] canvas');
    const pixels = `((canvas) => [[0.3, 0.7], [0.9, 0.1]].map(([x, y]) => [...canvas.getContext("2d").getImageData(canvas.width * x, canvas.height * y, 1, 1).data]))(${canvas})`;
    // The card shows its page when pdf.js says it is done. The pixels are read
    // after that and once: reading them while it draws is not what a person does.
    try {
      await seen("the card with its page", `${canvas}?.offsetHeight > 0`);
      await shot("the card");
      const [square, paper] = await browser.run(pixels);
      assert.ok(square[0] < 50 && square[3] === 255 && paper[0] > 200 && paper[3] === 255, `a black square on white paper: ${JSON.stringify({ square, paper })}`);
    } finally {
      // Whether what was wrong puts itself right.
      await sleep(1000);
      const later = await browser.run(pixels).catch(String);
      const drawing = await browser.run(`({ later: ${JSON.stringify(later)}, visibility: document.visibilityState, focused: document.hasFocus(), ...window.__canvas })`);
      save("pdf-card.json", JSON.stringify(drawing, null, 1));
      if (options["probe-pdf"]) {
        await browser.run(probePdf(PDF.toString("latin1"), `${PDF_PATH}?token=made-up-ticket`));
        await seen("the answer of the probe", "window.__probe");
        save("pdf-probe.json", JSON.stringify(await browser.run("window.__probe"), null, 1));
      }
    }
  },
  async "leaving leaves nothing behind, here and in the other tab"() {
    const second = await browser.newTab();
    await browser.open(`${server.url}/app/my-work`);
    await seen("the other tab, inside without signing in", shows("Made-up task of ana"));
    await browser.tab(0);
    await browser.click(q('button[aria-expanded="false"][title^="Ana Invented"]'));
    await seen("the account menu", `document.querySelector("button .lucide-log-out")`);
    await browser.click(`document.querySelector("button .lucide-log-out").closest("button")`);
    await seen("the sign-in form", LOGIN);
    await browser.tab(second);
    await seen("the sign-in form in the other tab", LOGIN);
    await browser.tab(0);
    const kept = await browser.run(`JSON.stringify([localStorage, sessionStorage].flatMap((box) => Object.entries({ ...box })))`);
    for (const trace of ["ana", "Ana Invented", "u-ana", "access-", "refresh-", "made-up message"]) assert.ok(!kept.includes(trace), `«${trace}» is still stored: ${kept}`);
    assert.equal((await control("state")).who, null, "the server was told");
  },
  async "someone else sees only their own"() {
    await enter("bob");
    await browser.open(`${server.url}/app/my-work`);
    await seen("Bob's task", shows("Made-up task of bob"));
    assert.equal(await browser.run(`document.documentElement.innerHTML.includes("Made-up task of ana")`), false);
    await browser.open(`${server.url}/app/dm`);
    await seen("the conversations", INSIDE);
    assert.equal(await browser.run(`document.documentElement.innerHTML.includes("A first made-up message")`), false);
  },
  async "the page complained about nothing"() {
    const { log } = await control("state");
    // zod asks once whether the page lets it `eval`; it is told no, and goes on.
    const asked = ({ kind, text }) => kind === "csp" && /^script-src(-elem)? eval$/.test(text);
    assert.deepEqual(log.filter((one) => one.kind !== "warn" && !asked(one)), []);
  },
};

const old = `${anyOf("oldTitle")}.some((text) => document.body.innerText.includes(text))`;
// It can paint but compiles the core wrong: only what does without it.
const publicOnly = {
  async "it is told that the browser is too old, and the core is not even asked for"() {
    await browser.open(`${server.url}/app/login`);
    await seen("the notice", `${q('[role="alert"]')} && ${old}`);
    assert.deepEqual((await control("state")).coreAnswers, []);
  },
  async "a public page works"() {
    await browser.open(`${server.url}/app/download`);
    await seen("the page", `${anyOf("lead", "download")}.some((text) => document.body.innerText.includes(text)) && !(${old})`);
  },
};
const nothing = {
  async "it is told that the browser is too old, and there is no blank page"() {
    await browser.open(`${server.url}/app/download`);
    await seen("the notice", `${q("#unsupported-browser")} && ${old}`);
  },
};
const journey = { works: supported, "public-only": publicOnly, nothing }[options.expect];

const save = (name, content) => writeFileSync(join(out, `${options.browser}-${name}`), content);
let count = 0;
async function shot(name) {
  count += 1;
  const file = join(out, `${options.browser}-${String(count).padStart(2, "0")}-${name.replace(/[^a-z]+/gi, "-").slice(0, 50)}.png`);
  await browser.screenshot().then((bytes) => writeFileSync(file, bytes), (error) => console.log(`   no screenshot: ${error.message}`));
}

let failed = false;
try {
  for (const [name, step] of Object.entries(journey)) {
    const from = Date.now();
    try {
      await step();
      console.log(`ok: ${name} (${Date.now() - from} ms)`);
    } catch (error) {
      failed = true;
      console.error(`FAILED: ${name}\n${error.stack}`);
      const html = await browser.run("location.href + '\\n' + document.documentElement.outerHTML").catch(String);
      save(`${name.replace(/[^a-z]+/gi, "-").slice(0, 50)}-failed.html.txt`, html);
    } finally {
      await shot(name);
    }
  }
} finally {
  save("state.json", JSON.stringify({ browser: browser.version, ...(await control("state")) }, null, 2));
  await browser.close();
  server.close();
}
process.exit(failed ? 1 : 0);
