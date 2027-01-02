// The built web app, served as production serves it, plus a made-up backend on
// the same origin. No dependencies and invented data: it also runs on a clean
// Mac of the CI.
//
// The headers are not copied here: they are read from `web/nginx.conf` and
// `web/security-headers.conf`, and `parity.sh` compares the answers with the
// ones of the real nginx. The one thing added is a script that reports what
// goes wrong in the page (`/app/__recorder.js`): Safari's driver gives no
// console.
//
//   node server.mjs <dist-web> [port]
import { createServer } from "node:http";
import { existsSync, readFileSync, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const WEB = fileURLToPath(new URL("../web/", import.meta.url));

// Only what nginx says for what the build leaves: it does not know `.mjs`, and
// with `nosniff` a script of no known type does not run.
const TYPES = {
  ".html": "text/html", ".js": "application/javascript", ".css": "text/css",
  ".wasm": "application/wasm", ".svg": "image/svg+xml", ".png": "image/png", ".ico": "image/x-icon",
  ".woff2": "font/woff2", ".json": "application/json", ".webmanifest": "application/manifest+json",
};

function addHeaders(text) {
  return [...text.matchAll(/^\s*add_header\s+(\S+)\s+"([^"]*)"/gm)].map(([, name, value]) => [name, value]);
}
const SECURITY = addHeaders(readFileSync(join(WEB, "security-headers.conf"), "utf8"));
const NGINX = readFileSync(join(WEB, "nginx.conf"), "utf8");
function locationHeaders(location) {
  const from = NGINX.indexOf(`location ${location} {`);
  if (from < 0) throw new Error(`nginx.conf has no location ${location}`);
  return addHeaders(NGINX.slice(from, NGINX.indexOf("\n  }", from)));
}
const ASSETS = locationHeaders("/app/assets/");
const INDEX = locationHeaders("= /app/index.html");
const WORKER = locationHeaders("= /app/sw.js");

const RECORDER = `(() => {
  const tell = (kind, text) => navigator.sendBeacon("/__log", JSON.stringify({ kind, text: String(text).slice(0, 2000), at: location.pathname }));
  for (const level of ["error", "warn"]) {
    const real = console[level];
    console[level] = (...all) => { tell(level, all.map((one) => one?.stack ? one + " " + one.stack : String(one)).join(" ")); real.apply(console, all); };
  }
  addEventListener("error", (e) => tell("uncaught", e.message ? e.message + " " + (e.error?.stack ?? "") : "did not load: " + (e.target?.src ?? e.target?.href)), true);
  addEventListener("unhandledrejection", (e) => tell("uncaught", e.reason + " " + (e.reason?.stack ?? "")));
  addEventListener("securitypolicyviolation", (e) => tell("csp", e.violatedDirective + " " + e.blockedURI));
})();`;

const NGINX_PAGE = "text/html";

/** One page with a black square on it. */
const PDF = (() => {
  const ink = "0 0 0 rg 20 20 100 100 re f";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>",
    `<< /Length ${ink.length} >>\nstream\n${ink}\nendstream`,
  ];
  let text = "%PDF-1.4\n";
  const starts = objects.map((object, i) => {
    const start = text.length;
    text += `${i + 1} 0 obj\n${object}\nendobj\n`;
    return start;
  });
  const table = text.length;
  text += `xref\n0 5\n0000000000 65535 f \n${starts.map((n) => `${String(n).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n${table}\n%%EOF\n`;
  return Buffer.from(text);
})();
const PDF_PATH = "/api/v1/dm/c-1/attachments/a-1/raw";

const PASSWORD = "made-up-password";
const PEOPLE = {
  ana: { id: "u-ana", username: "ana", name: "Ana Invented" },
  bob: { id: "u-bob", username: "bob", name: "Bob Invented" },
};

/** Everything the backend knows. Starts again with `/__control/reset`. */
function fresh() {
  return { turn: 0, who: null, access: null, refresh: null, logins: 0, refreshes: 0, reused: 0, streams: new Set(), coreOff: false, coreAnswers: [], log: [], sent: [] };
}

const at = (minute) => `2027-01-01T10:${String(minute).padStart(2, "0")}:00Z`;

export function startServer(dist, port = 0) {
  let state = fresh();

  function issue(username) {
    state.turn += 1;
    state.who = username;
    state.access = `access-${state.turn}`;
    state.refresh = `refresh-${state.turn}`;
    return { accessToken: state.access, refreshToken: state.refresh };
  }
  function leave() {
    state.who = state.access = state.refresh = null;
    for (const stream of state.streams) stream.end();
  }
  const other = () => (state.who === "ana" ? PEOPLE.bob : PEOPLE.ana);
  const thread = () => [
    { id: "m-1", conversationId: "c-1", authorUserId: PEOPLE.bob.id, authorName: PEOPLE.bob.name, body: "A first made-up message", createdAt: at(1), updatedAt: at(1), reactions: [] },
    ...state.sent,
  ];

  async function api(req, res, url) {
    const answer = (status, body) => res.writeHead(status, { "Content-Type": "application/json" }).end(JSON.stringify(body));
    // As Go does (`omitempty`): a list with nothing in it is not written.
    const ok = (data) => answer(200, { success: true, data: Array.isArray(data) && !data.length ? undefined : data });
    const refuse = (status, error) => answer(status, { success: false, error, message: error });
    let body = "";
    for await (const chunk of req) body += chunk;
    const bearer = (req.headers.authorization ?? "").replace("Bearer ", "");
    const path = url.pathname.replace("/api/v1", "");

    if (path === "/auth/login") {
      const { username, password } = JSON.parse(body);
      if (password !== PASSWORD || !PEOPLE[username]) return refuse(401, "invalid-credentials");
      state.logins += 1;
      return ok({ ...issue(username), session: { ...PEOPLE[username], superadmin: false, mustChangePassword: false } });
    }
    if (path === "/auth/refresh") {
      // Stricter than the real one: no minute of grace for one used twice.
      if (!state.refresh || bearer !== state.refresh) {
        state.reused += 1;
        return refuse(401, "invalid-token");
      }
      state.refreshes += 1;
      return ok({ ...issue(state.who), session: { ...PEOPLE[state.who], superadmin: false, mustChangePassword: false } });
    }
    if (path === "/auth/logout") {
      leave();
      return ok({});
    }
    // An attachment is asked with a ticket in the address, as the real one.
    if (url.pathname === PDF_PATH) {
      if (url.searchParams.get("token") !== "made-up-ticket") return refuse(401, "invalid-token");
      return void res.writeHead(200, { "Content-Type": "application/pdf", "Content-Length": PDF.length }).end(PDF);
    }
    if (!state.access || bearer !== state.access) return refuse(401, "expired-token");

    if (path === "/events") {
      res.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
      res.write(":hello\n\n");
      state.streams.add(res);
      res.on("close", () => state.streams.delete(res));
      return;
    }
    if (path === "/auth/me") return ok({ ...PEOPLE[state.who], superadmin: false, mustChangePassword: false });
    if (path === "/auth/url-ticket") return ok({ ticket: "made-up-ticket", expiresAt: new Date(Date.now() + 30 * 60_000).toISOString() });
    if (path === "/organizations/") return ok([{ id: "o-1", name: "Made Up Org", slug: "made-up", role: "member", memberCount: 2, createdAt: at(0) }]);
    if (path === "/tasks/") {
      return ok([{
        id: `t-${state.who}`, seq: 1, title: `Made-up task of ${state.who}`, priority: "medium", status: "pending", statusName: "Open", statusKind: "open",
        listId: "l-1", listName: "Tasks", spaceId: "s-1", spaceName: "Space", orgId: "o-1", updatedAt: at(0), dueAt: "2027-01-20T00:00:00Z",
      }]);
    }
    if (path === "/dm/") {
      // Bob's side of it is another one, so that Ana's words have no excuse.
      if (state.who !== "ana") return ok([]);
      const last = thread().at(-1);
      return ok([{ conversationId: "c-1", orgId: "o-1", userId: other().id, username: other().username, name: other().name, unread: 0, lastMessageAt: last.createdAt, lastBody: last.body, lastAuthorId: last.authorUserId }]);
    }
    if (path === "/dm/c-1/messages") return state.who === "ana" ? ok(thread()) : refuse(403, "forbidden");
    return ok(req.method === "GET" ? undefined : {});
  }

  function control(res, url) {
    const what = url.pathname.replace("/__control/", "");
    if (what === "reset") {
      leave();
      state = fresh();
    }
    if (what === "core-off") state.coreOff = true;
    if (what === "core-on") state.coreOff = false;
    if (what === "expire") state.access = "nobody-has-this-one";
    if (what === "message") {
      const n = state.sent.length + 2;
      state.sent.push({ id: `m-${n}`, conversationId: "c-1", authorUserId: PEOPLE.bob.id, authorName: PEOPLE.bob.name, body: url.searchParams.get("text"), createdAt: at(n), updatedAt: at(n), reactions: [] });
      const data = { conversationId: "c-1", messageId: `m-${n}`, orgId: "o-1", actorId: PEOPLE.bob.id, authorName: PEOPLE.bob.name, preview: url.searchParams.get("text") };
      const bytes = Buffer.from(`event: dm:message\ndata: ${JSON.stringify(data)}\n\n`);
      // Cut inside a letter, as the network does.
      const half = bytes.findIndex((byte) => byte > 127) + 1 || 5;
      for (const stream of state.streams) {
        stream.write(bytes.subarray(0, half));
        setTimeout(() => stream.write(bytes.subarray(half)), 30);
      }
    }
    const { who, logins, refreshes, reused, coreAnswers, log } = state;
    res.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify({ who, logins, refreshes, reused, coreAnswers, log, streams: state.streams.size }));
  }

  function page(req, res, url) {
    let path = decodeURIComponent(url.pathname);
    if (!path.startsWith("/app/")) {
      return void res.writeHead(302, { ...Object.fromEntries(SECURITY), "Content-Type": NGINX_PAGE, Location: `/app${url.pathname}${url.search}` }).end();
    }
    const asset = path.startsWith("/app/assets/");
    let file = normalize(join(dist, path.slice("/app/".length)));
    const there = file.startsWith(normalize(dist)) && existsSync(file) && statSync(file).isFile();
    const headers = new Map(SECURITY);
    if (!there && asset) return void res.writeHead(404, { ...Object.fromEntries(headers), "Content-Type": NGINX_PAGE }).end();
    if (!there) {
      file = join(dist, "index.html");
      path = "/app/index.html";
    }
    for (const [name, value] of asset ? ASSETS : path === "/app/index.html" ? INDEX : path === "/app/sw.js" ? WORKER : []) headers.set(name, value);
    headers.set("Content-Type", TYPES[extname(file)] ?? "application/octet-stream");
    const core = /cac_web_bg-.*\.wasm$/.test(file);
    if (core && state.coreOff) return void req.socket.destroy();
    let bytes;
    if (asset) {
      if (existsSync(`${file}.gz`)) headers.set("Vary", "Accept-Encoding");
      if (existsSync(`${file}.gz`) && /\bgzip\b/.test(req.headers["accept-encoding"] ?? "")) {
        bytes = readFileSync(`${file}.gz`);
        headers.set("Content-Encoding", "gzip");
      }
    }
    bytes ??= readFileSync(file);
    if (core) state.coreAnswers.push({ encoding: headers.get("Content-Encoding") ?? null, bytes: bytes.length });
    if (path === "/app/index.html" && !req.headers["x-plain"]) bytes = Buffer.from(bytes.toString().replace("<head>", '<head><script src="/app/__recorder.js"></script>'));
    headers.set("Content-Length", bytes.length);
    res.writeHead(200, Object.fromEntries(headers)).end(bytes);
  }

  const server = createServer((req, res) => {
    const url = new URL(req.url, "http://localhost");
    if (url.pathname.startsWith("/__control/")) return control(res, url);
    if (url.pathname === "/__log") {
      let body = "";
      req.on("data", (chunk) => (body += chunk)).on("end", () => {
        state.log.push(JSON.parse(body));
        res.writeHead(204).end();
      });
      return;
    }
    if (url.pathname === "/app/__recorder.js") return void res.writeHead(200, { "Content-Type": "application/javascript" }).end(RECORDER);
    if (url.pathname.startsWith("/api/")) {
      return void api(req, res, url).catch((error) => {
        console.error(error);
        res.writeHead(500).end();
      });
    }
    page(req, res, url);
  });
  return new Promise((done) => server.listen(port, "127.0.0.1", () => done({ url: `http://localhost:${server.address().port}`, close: () => { server.closeAllConnections(); server.close(); } })));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { url } = await startServer(process.argv[2], Number(process.argv[3] ?? 0));
  console.log(url);
}
