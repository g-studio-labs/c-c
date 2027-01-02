// What a person does in the web app, in one browser, on the built app served
// with the headers of production and a made-up backend (`server.mjs`).
//
//   node journey.mjs --dist <dist-web> --browser safari|firefox|webkit|chromium
//        [--out <folder>] [--playwright <module> | --webdriver <url>] [--expect works|public-only|nothing]
//
// It leaves a screenshot of each step in the folder. When a step fails, also
// the page as it was; the rest are walked all the same. What could
// not be checked is said in the log and kept in `<browser>-state.json`.
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";

import { playwrightDriver, safariDriver, webDriver } from "./drivers.mjs";
import { looseCanvas, pixelsOf, watchCanvas, watchKeys } from "./page-watch.mjs";
import { startServer } from "./server.mjs";

const { values: options } = parseArgs({
  options: {
    dist: { type: "string", default: "dist-web" },
    browser: { type: "string", default: "safari" },
    out: { type: "string", default: "browser-results" },
    playwright: { type: "string", default: "playwright" },
    webdriver: { type: "string" },
    expect: { type: "string", default: "works" },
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

/** What this run has to say and is not a failure. */
const notes = [];
function note(text) {
  notes.push(text);
  console.log(`${process.env.GITHUB_ACTIONS ? "::warning::" : "   NOTE: "}${browser.version}: ${text}`);
}

/**
 * Types as a person does: a click and the keys. The field has to hold what
 * reached the page: if it does not, the web lost it, and that fails whatever
 * the robot did. What never reached the page the robot lost: that is said, and
 * it types once more.
 */
async function write(field, text) {
  for (const last of [false, true]) {
    await browser.click(field);
    await seen("the field with the focus", `document.activeElement === ${field}`);
    await browser.run(watchKeys);
    await browser.type(field, text);
    const { value, keys, focused } = await browser.run(`({ value: ${field}.value, keys: window.__keys, focused: document.hasFocus() })`);
    if (value === text) return;
    const arrived = keys.map(({ key }) => key).join("");
    if (arrived !== value || last) throw new Error(`«${text}» was typed and the field has «${value}»; what reached the page: ${JSON.stringify(keys)}`);
    note(`the robot typed «${text}» and only «${arrived}» reached the page (which ${focused ? "had" : "did not have"} the focus); typed again`);
    await browser.clear(field);
  }
}

async function enter(username) {
  await seen("the sign-in form", LOGIN);
  await write(q('input[name="username"]'), username);
  await write(LOGIN, "made-up-password");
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
    await seen("the card with its page, which it shows when pdf.js is done", `${canvas}?.offsetHeight > 0`);
    await shot("the card");
    const fills = await browser.run(`window.__fills(${canvas})`);
    const drawn = (point) => fills.findLast((fill) => fill[point]);
    assert.deepEqual([drawn("square")?.color, drawn("paper")?.color], ["#000000", "#ffffff"], `pdf.js asked for a black square on white paper: ${JSON.stringify(fills)}`);

    const black = ({ square, paper }) => square?.[0] < 50 && square[3] === 255 && paper[0] > 200 && paper[3] === 255;
    const card = await browser.run(pixelsOf(canvas));
    if (black(card)) return;
    // Is it the card, or can this browser not do it with any canvas?
    await browser.run(looseCanvas);
    await shot("a canvas with nothing of ours");
    const loose = await browser.run(pixelsOf(q("#loose")));
    await browser.run(`${q("#loose")}.remove()`);
    assert.ok(card.unreadable && loose.unreadable, `the pixels of the card: ${JSON.stringify(card)}; of a canvas with nothing of ours: ${JSON.stringify(loose)}`);
    note(`the pixels of the PDF were NOT checked: here no canvas can be read, not even one with nothing of ours (${loose.unreadable}). What was checked is that pdf.js finished and what it asked to draw.`);
  },
  // As `wasm-bindgen` leaves it: a promise nobody catches.
  async "the core breaks: it is told, with a way to reload"() {
    await browser.run(`void Promise.reject(new WebAssembly.RuntimeError("made-up break"))`);
    await seen("the notice", `${anyOf("brokeTitle")}.some((text) => document.body.innerText.includes(text))`);
    await shot("core-broke");
    await browser.click(`[...document.querySelectorAll("[data-sonner-toast] button")].find((one) => ${anyOf("reload", "crash")}.includes(one.textContent.trim()))`);
    await seen("still inside after reloading", `${INSIDE} && !(${anyOf("brokeTitle")}.some((text) => document.body.innerText.includes(text)))`);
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
    assert.deepEqual(log.filter(({ kind, text }) => kind !== "warn" && !text.includes("made-up break")), []);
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
  // The one public page that needs the core: nobody inside is asked to let in
  // someone whose call is going to break.
  async "the door of a call tells it too"() {
    await browser.open(`${server.url}/app/join#made-up.invite`);
    await seen("the notice", `${q('[role="alert"]')} && ${old}`);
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
  save("state.json", JSON.stringify({ browser: browser.version, notes, ...(await control("state")) }, null, 2));
  await browser.close();
  server.close();
}
process.exit(failed ? 1 : 0);
