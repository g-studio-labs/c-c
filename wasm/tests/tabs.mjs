// Two real tabs on the built package (`pkg/`), driven through chromedriver
// with nothing but `fetch`. What one page cannot show: the lock between tabs
// and the `storage` event, which only sounds in the others.
import assert from "node:assert/strict";

const SERVER = process.env.CAC_FAKE_SERVER ?? "http://127.0.0.1:17725";
const DRIVER = process.env.CHROMEDRIVER_URL ?? "http://127.0.0.1:17726";

async function driver(method, path, body) {
  const reply = await fetch(`${DRIVER}${path}`, { method, body: body && JSON.stringify(body) });
  const { value } = await reply.json();
  if (!reply.ok) throw new Error(`${path}: ${value.error}: ${value.message}`);
  return value;
}

const args = ["--headless=new", "--no-sandbox", "--disable-dev-shm-usage"];
const { sessionId } = await driver("POST", "/session", { capabilities: { alwaysMatch: { browserName: "chrome", "goog:chromeOptions": { args } } } });
const at = `/session/${sessionId}`;

const go = (tab) => driver("POST", `${at}/window`, { handle: tab });
async function run(tab, script) {
  await go(tab);
  const wrapped = `const done = arguments[0]; (async () => { ${script} })().then((v) => done({ v }), (e) => done({ e: String(e?.stack ?? e) }));`;
  const { v, e } = await driver("POST", `${at}/execute/async`, { script: wrapped, args: [] });
  if (e) throw new Error(e);
  return v;
}
async function until(tab, condition) {
  await run(tab, `for (let i = 0; i < 200; i++) { if (${condition}) return; await new Promise((r) => setTimeout(r, 50)); } throw new Error(${JSON.stringify(`never: ${condition}`)} + JSON.stringify(window.heard));`);
}
async function open(tab) {
  await go(tab);
  await driver("POST", `${at}/url`, { url: `${SERVER}/static/tests/tabs.html` });
  await until(tab, "window.core");
}
const server = async (what) => (await fetch(`${SERVER}/tabs/_${what}`)).json();

try {
  const first = await driver("GET", `${at}/window`);
  await open(first);
  await run(first, `await core.login("ana", "made-up-password")`);
  const { handle: second } = await driver("POST", `${at}/window/new`, { type: "tab" });
  await open(second);
  assert.equal(await run(second, `return core.session().session.username`), "ana", "a new tab is already in");

  // Both ask at the same time with the token expired.
  await server("expire");
  const start = Date.now() + 1500;
  const ask = `window.asked = new Promise((r) => setTimeout(r, ${start} - Date.now())).then(() => core.request("GET", "/api/v1/tasks/", undefined, true))`;
  await run(first, ask);
  await run(second, ask);
  assert.equal((await run(first, `return (await window.asked).status`)), 200);
  assert.equal((await run(second, `return (await window.asked).status`)), 200);
  const { refreshes, reused, inside } = await server("stats");
  assert.deepEqual({ refreshes, reused, inside }, { refreshes: 1, reused: 0, inside: true });
  console.log("ok: two tabs that expire together refresh once");

  await run(second, `await core.logout()`);
  await until(first, `core.session().session === null && heard.at(-1).kind === "session"`);
  console.log("ok: leaving in one tab leaves in the other");

  await run(first, `await core.login("bob", "made-up-password")`);
  await until(second, `core.session().session?.username === "bob"`);
  assert.equal(await run(second, `return (await core.request("GET", "/api/v1/tasks/", undefined, true)).status`), 200);
  console.log("ok: coming in in one tab comes in in the other");

  // Carl comes in over Bob, whose work the other tab was showing.
  await run(second, `await core.loadOrgs(); await core.loadMyWork("o1")`);
  assert.equal(await run(second, `return core.myWork().tasks.length`), 2);
  await run(first, `await core.login("carl", "made-up-password")`);
  await until(second, `core.session().session?.username === "carl"`);
  assert.deepEqual(await run(second, `return [core.myWork().tasks.length, core.orgs().orgs.length]`), [0, 0]);
  console.log("ok: someone else in one tab leaves nothing of the one before in the other");

  // A core that broke halfway through renewing drops nothing by itself.
  await server("expire");
  await run(first, `window.renewing = core.request("GET", "/api/v1/tasks/", undefined, true); await 0`);
  const held = `(await navigator.locks.query()).held.filter(({ name }) => name === "cac-core:refresh").length`;
  assert.equal(await run(first, `for (let i = 0; i < 20 && !(${held}); i++) await new Promise((r) => setTimeout(r, 20)); const before = ${held}; giveBackTurn(); await new Promise((r) => setTimeout(r, 50)); return [before, ${held}].join()`), "1,0");
  await run(first, `await window.renewing`);
  console.log("ok: the turn of a broken tab goes back to the others");

  // A tab that holds the turn and never gives it back.
  await run(first, `navigator.locks.request("cac-core:refresh", () => new Promise(() => {})); await 0`);
  await server("expire");
  const waited = await run(second, `const from = Date.now(); const { status } = await core.request("GET", "/api/v1/tasks/", undefined, true); return { status, took: Date.now() - from }`);
  assert.equal(waited.status, 200);
  assert.ok(waited.took < 20000, `${waited.took} ms`);
  console.log("ok: a frozen tab does not stop the other from renewing");
} finally {
  await driver("DELETE", at);
}
