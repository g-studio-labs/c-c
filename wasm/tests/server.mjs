// A made-up cac server for the browser tests. No dependencies, invented data.
//
// The first part of the path is the scenario (`/tabs/api/v1/...`): each test
// has its own session and its own counts. It is stricter than the real server
// on purpose: a refresh used twice ends the session at once, without the
// minute of grace, so that spending one twice cannot go unnoticed.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";

const PORT = Number(process.env.CAC_FAKE_PORT ?? 17725);
const ROOT = new URL("..", import.meta.url).pathname;
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm" };

const scenarios = new Map();

function scenario(name) {
  if (!scenarios.has(name)) {
    scenarios.set(name, { name, turn: 0, user: null, access: null, refresh: null, spent: new Set(), streams: new Set(), refreshes: 0, reused: 0, opened: 0, urls: [], hung: 0 });
  }
  return scenarios.get(name);
}

function issue(state, user) {
  if (state.refresh) state.spent.add(state.refresh);
  state.turn += 1;
  state.user = user;
  state.access = `access-${state.turn}`;
  state.refresh = `refresh-${state.turn}`;
  return { accessToken: state.access, refreshToken: state.refresh };
}

function close(state) {
  if (state.refresh) state.spent.add(state.refresh);
  state.user = state.access = state.refresh = null;
}

const task = (n, extra = {}) => ({
  id: `t${n}`, seq: n, title: `Task ${n}`, priority: "medium", status: "pending", statusName: "Open", statusKind: "open",
  listId: "l1", listName: "Tasks", spaceId: "s1", spaceName: "Space", updatedAt: "2026-12-21T10:00:00Z", ...extra,
});

async function api(state, req, res, path) {
  const answer = (status, body) => {
    res.writeHead(status, { "Content-Type": "application/json" });
    res.end(JSON.stringify(body));
  };
  // As Go does (`omitempty`): a list with nothing in it is not written.
  const ok = (data) => answer(200, { success: true, data: Array.isArray(data) && !data.length ? undefined : data });
  const refuse = (status, error) => answer(status, { success: false, error, message: error });
  let body = "";
  for await (const chunk of req) body += chunk;
  const bearer = (req.headers.authorization ?? "").replace("Bearer ", "");

  if (path === "/api/v1/auth/login") {
    const { username, password } = JSON.parse(body);
    if (password !== "made-up-password") return refuse(401, "invalid-credentials");
    const user = { id: `id-${username}`, username, superadmin: false, mustChangePassword: false };
    return ok({ ...issue(state, user), session: user });
  }
  if (path === "/api/v1/auth/refresh") {
    // Long enough for another tab to arrive meanwhile. Chrome holds the timers
    // of a tab in the background for up to a second.
    await new Promise((done) => setTimeout(done, state.name === "tabs" ? 2000 : 150));
    if (state.spent.has(bearer)) {
      state.reused += 1;
      close(state);
    }
    if (!state.refresh || bearer !== state.refresh) return refuse(401, "invalid-token");
    state.refreshes += 1;
    return ok(issue(state, state.user));
  }
  if (path === "/api/v1/auth/logout") {
    close(state);
    return ok({});
  }
  if (!state.access || bearer !== state.access) return refuse(401, "expired-token");
  if (path === "/api/v1/events") {
    if (state.name === "no-headers") {
      state.hung += 1;
      return;
    }
    state.opened += 1;
    state.streamCache = req.headers["cache-control"] ?? null;
    // Como el de verdad (`events.go`).
    res.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
    res.write(":hello\n\n");
    state.streams.add(res);
    res.on("close", () => state.streams.delete(res));
    return;
  }
  if (path === "/api/v1/hang") {
    state.hung += 1;
    return;
  }
  if (path === "/api/v1/auth/me") return ok(state.user);
  if (path === "/api/v1/organizations/") {
    const org = (id, name) => ({ id, name, slug: id, role: "admin", memberCount: 2, createdAt: "2026-01-01T00:00:00Z" });
    return ok([org("o1", "Made Up"), ...(state.name === "two-orgs" ? [org("o2", "Also Made Up")] : [])]);
  }
  if (path === "/api/v1/tasks/") return ok([task(1, { dueAt: "2026-12-30T00:00:00Z" }), task(2)]);
  if (path === "/api/v1/dm/") return ok([{ conversationId: "d1", orgId: "o1", userId: "u2", username: "luis", unread: state.name === "comms" ? state.directs = (state.directs ?? 0) + 1 : 0 }]);
  return ok(undefined);
}

function control(state, res, path, query) {
  if (path === "/_expire") state.access = `unknown-${state.turn}`;
  if (path === "/_emit") {
    // Cut in the middle of a letter, as the network does.
    const bytes = Buffer.from(`event: ${query.get("event")}\ndata: ${query.get("data")}\n\n`);
    const half = bytes.findIndex((byte) => byte > 127) + 1 || 5;
    for (const stream of state.streams) {
      stream.write(bytes.subarray(0, half));
      setTimeout(() => stream.write(bytes.subarray(half)), 30);
    }
  }
  const { refreshes, reused, opened, urls, hung, turn, streamCache } = state;
  res.writeHead(200, { "Content-Type": "application/json" });
  res.end(JSON.stringify({ refreshes, reused, opened, urls, hung, turn, streamCache, streams: state.streams.size, inside: state.user !== null }));
}

async function file(res, path) {
  const wanted = normalize(join(ROOT, path));
  if (!wanted.startsWith(ROOT)) return res.writeHead(404).end();
  try {
    const bytes = await readFile(wanted);
    res.writeHead(200, { "Content-Type": TYPES[extname(wanted)] ?? "application/octet-stream" }).end(bytes);
  } catch {
    res.writeHead(404).end();
  }
}

createServer((req, res) => {
  const url = new URL(req.url, "http://localhost");
  const [, first, ...rest] = url.pathname.split("/");
  const path = `/${rest.join("/")}`;
  if (first === "static") return void file(res, path);
  res.setHeader("Access-Control-Allow-Origin", "*");
  res.setHeader("Access-Control-Allow-Headers", "authorization, content-type");
  res.setHeader("Access-Control-Allow-Methods", "*");
  if (req.method === "OPTIONS") return void res.writeHead(204).end();
  const state = scenario(first);
  if (path.startsWith("/_")) return void control(state, res, path, url.searchParams);
  state.urls.push(req.url);
  api(state, req, res, path).catch((error) => {
    console.error(error);
    res.writeHead(500).end();
  });
}).listen(PORT, "127.0.0.1", () => console.log(`listening on ${PORT}`));
