#!/usr/bin/env python3
"""A pretend cac backend for trying the phone apps by hand. Invented data only.

    python3 -I mobile/scripts/fake_server.py [port] [long]   # 8787 by default; `long`: see fake_today.py

Sign in as `ana` or `bob`, who share nothing, with `password-1`; `newbie` still
has a password someone else set. Refresh tokens rotate like the real ones: reusing a spent one signs the
person out and prints REUSED, which means the app lost a token.

    curl -X POST localhost:8787/control -d '{"mode": "failing"}'

`mode`: `ok`, `empty`, `slow` (`delay` seconds per list, 3 by default),
`failing` (500) or `orgs-failing` (only the organizations).
`expire`: the current access token stops working. `push`: a `task:update`.
"""

import re
import json
import os
import queue
import sys
from pathlib import Path
import threading
import time
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse
from pathlib import Path

# `-I` leaves this folder out of the path.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import fake_calls  # noqa: E402

# `-I` leaves this folder off the path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fake_comms import GENERAL, Comms  # noqa: E402
import fake_docs  # noqa: E402
import fake_notes  # noqa: E402
import fake_inbox
import fake_org  # noqa: E402
import fake_requests  # noqa: E402
import fake_tasks  # noqa: E402
import fake_today  # noqa: E402

LOCK = threading.Lock()
COMMS = Comms()
REQUESTS = fake_requests.Requests()
INBOX = fake_inbox.Inbox()
PEOPLE = {
    "ana": {"id": "u1", "username": "ana", "name": "Ana Ruiz", "email": "ana@example.test"},
    "bob": {"id": "u3", "username": "bob", "name": "Bob Lane", "email": "bob@example.test"},
    "newbie": {"id": "u2", "username": "newbie", "mustChangePassword": True},
}
PREFS = {"dms": True, "mentions": True, "comments": True, "reports": True, "messages": True}
STATE = {"client_list": "", "client_space": "", "mode": "ok", "delay": 3, "long": False, "brief": "ok", "minted": 0, "access": {}, "refresh": {}, "streams": []}
ORGS = [
    {"id": "o1", "name": "Demo Org", "slug": "demo", "role": "admin", "memberCount": 5, "createdAt": "2026-06-09T12:00:00Z", "timezone": "America/Mexico_City"},
    {"id": "o2", "name": "Harbor Studio", "slug": "harbor", "role": "member", "memberCount": 5, "createdAt": "2026-06-09T12:00:00Z"},
]
BOBS = [{"id": "o3", "name": "Bob Workshop", "slug": "bob", "role": "admin", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z"}]
SPACES = {
    "o1": [("s1", "Product", "l1", "Backlog"), ("s2", "Operations", "l2", "This week")],
    "o2": [("s3", "Brand", "l3", "Launch")],
    "o3": [("s4", "Workshop", "l4", "Orders")],
}


def day(offset):
    """A due date the way the backend keeps it: that day at midnight UTC."""
    today = datetime.now(timezone(timedelta(hours=-6))).date()
    return f"{today + timedelta(days=offset)}T00:00:00Z"


def task(seq, org, space, title, priority="medium", due=None, status="in_progress", **more):
    space_id, space_name, list_id, list_name = SPACES[org][space]
    names = {"pending": ("Open", "open"), "in_progress": ("In progress", "active"), "resolved": ("Done", "done")}
    return {
        "id": fake_tasks.fake_id(seq), "seq": seq, "title": title, "priority": priority, "status": status,
        "statusName": names[status][0], "statusKind": names[status][1], "listId": list_id, "listName": list_name,
        "spaceId": space_id, "spaceName": space_name, "updatedAt": "2026-12-20T10:00:00Z",
        **({"dueAt": day(due)} if due is not None else {}), **more,
    }


def tasks(query):
    org = query.get("orgId", ["o1"])[0]
    if STATE["long"] and org == "o1" and "watcher" not in query and "creator" not in query and query.get("origin") != ["clients"]:
        return fake_today.tasks(task)
    if org == "o3":
        return [task(51, "o3", 0, "Order oak for the shelf of Bob", "high", 3)]
    if org == "o2":
        return [task(31, "o2", 0, "Pick the typeface for the launch page", "low", 12)]
    mine = [
        task(12, "o1", 0, "Ship the sign-in screen to the test group", "urgent", -1, assignee="ana", tags=fake_tasks.TAGS[:2]),
        task(14, "o1", 0, "Write the empty state for the task list", "high", 0, assignee="lucia", tags=fake_tasks.TAGS[:1]),
        task(17, "o1", 0, "Check the contrast of the dark theme", "medium", 1, parentSeq=14, parentTitle="Write the empty state"),
        task(21, "o1", 1, "Renew the certificate of the staging host", "high", -9),
        task(23, "o1", 1, "Agree the maintenance window with support, and write down who answers the phone that night", "low", 20),
        task(24, "o1", 1, "Tidy up the old runbooks", "none"),
    ]
    if "watcher" in query:
        return []
    if "creator" in query:
        mine = mine[:2]
    elif query.get("origin") == ["clients"]:
        mine = [task(40, "o1", 0, "The export button does nothing on a tablet", "high", 2, folio="DEMO-7")]
    if query.get("status") == ["all"]:
        mine.append(task(9, "o1", 0, "Choose the icon", "low", -14, status="resolved"))
    return mine


def tree(org):
    return [space for space in all_spaces(org) if space["id"] not in STATE.get("goneSpaces", [])]


def all_spaces(org):
    return ([GENERAL] if org == "o1" else []) + [
        {"id": s, "orgId": org, "name": name, "color": "", "folders": [], "lists": [{"id": l, "name": lname, "openCount": 3, "taskCount": 5, **({"projectId": "p1"} if l == STATE["client_list"] else {})}], "people": [], **({"projectId": "p1"} if s == STATE["client_space"] else {})}
        for s, name, l, lname in SPACES.get(org, [])
    ]


def mint(user):
    STATE["minted"] += 1
    n = STATE["minted"]
    STATE["access"] = {t: u for t, u in STATE["access"].items() if u != user} | {f"access-{n}": user}
    STATE["refresh"][f"refresh-{n}"] = {"user": user, "spent": False}
    return {"accessToken": f"access-{n}", "refreshToken": f"refresh-{n}", "expiresIn": 900}


def sign_out(user):
    STATE["access"] = {t: u for t, u in STATE["access"].items() if u != user}
    STATE["refresh"] = {t: r for t, r in STATE["refresh"].items() if r["user"] != user}


def push(frame):
    for stream in list(STATE["streams"]):
        stream.put(frame)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def say(self, status, note=""):
        print(f"{time.strftime('%H:%M:%S')} {self.command} {self.path} {status} {note}".rstrip(), flush=True)

    def answer(self, status, body, note=""):
        raw = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)
        self.say(status, note)

    def raw(self, status, mime, data, name):
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Disposition", f'inline; filename="{name}"')
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
        self.say(status)

    def ok(self, data, note=""):
        self.answer(200, {"success": True, "data": data}, note)

    def refuse(self, status, code, message, note=""):
        self.answer(status, {"success": False, "error": code, "message": message}, note)

    def bearer(self):
        return (self.headers.get("Authorization") or "").removeprefix("Bearer ")

    def body(self):
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        return json.loads(raw) if raw else {}

    def task_route(self, method):
        """The open task and what hangs from it; see `fake_tasks.py`."""
        url = urlparse(self.path)
        with LOCK:
            user = STATE["access"].get(self.bearer())
        if not user:
            self.refuse(401, "expired-token", "Token expired")
            return True
        rows = tasks({"status": ["all"]}) + tasks({"origin": ["clients"]}) + tasks({"orgId": ["o2"]}) if user != "bob" else tasks({"orgId": ["o3"]})
        return fake_tasks.serve(self, method, url, user, rows)

    def note_route(self, method):
        """`False` if the path is not one of the notes; without a session it answers 401."""
        url = urlparse(self.path)
        if not url.path.startswith("/api/v1/notes/"):
            return False
        body = self.body() if method in ("POST", "PATCH") else {}
        with LOCK:
            user, mode = STATE["access"].get(self.bearer()), STATE["mode"]
        if not user:
            self.refuse(401, "expired-token", "Token expired")
        elif not fake_notes.handle(self, method, url.path, parse_qs(url.query), body, mode):
            self.refuse(404, "not-found", "Not served by the fake")
        return True

    def write_comms(self, method, route):
        with LOCK:
            user = STATE["access"].get(self.bearer())
        if not user:
            self.rfile.read(int(self.headers.get("Content-Length") or 0))
            return self.refuse(401, "expired-token", "Token expired")
        COMMS.write(self, method, route, user, {"push": push})

    def change(self, method):
        route = urlparse(self.path).path
        if Comms.handles(route):
            return self.write_comms(method, route)
        if not self.task_route(method):
            self.refuse(404, "not-found", "Not served by the fake")

    def account(self, route, body):
        """The profile, the language and what notifies of whoever is signed in."""
        with LOCK:
            user = STATE["access"].get(self.bearer())
            if user and route.endswith("preferences"):
                PREFS.update(body)
            elif user:
                PEOPLE[user].update({name: body[name] for name in ("name", "email", "locale") if name in body})
        if not user:
            return self.refuse(401, "expired-token", "Token expired")
        return self.ok(PREFS if route.endswith("preferences") else PEOPLE[user])

    def organization(self, method, route):
        body = self.body()
        with LOCK:
            user, mode = STATE["access"].get(self.bearer()), STATE["mode"]
        if not user:
            return self.refuse(401, "expired-token", "Token expired")
        if mode == "failing":
            return self.refuse(500, "internal", "The fake is failing")
        return fake_org.change(self, method, route, body)

    def do_PATCH(self):
        if self.note_route("PATCH"):
            return
        route = urlparse(self.path).path
        if route in ("/api/v1/auth/me", "/api/v1/auth/locale", "/api/v1/notifications/preferences"):
            return self.account(route, self.body())
        if route.startswith("/api/v1/docs/"):
            body = self.body()
            with LOCK:
                user = STATE["access"].get(self.bearer())
            if not user:
                return self.refuse(401, "expired-token", "Token expired")
            if not fake_docs.patch(self, route, body):
                self.refuse(404, "not-found", "Not served by the fake")
            return
        if fake_org.handles(route):
            return self.organization("PATCH", route)
        self.change("PATCH")

    def do_DELETE(self):
        if self.note_route("DELETE"):
            return
        route = urlparse(self.path).path
        if fake_org.handles(route):
            return self.organization("DELETE", route)
        self.change("DELETE")

    def do_PUT(self):
        route, body = urlparse(self.path).path, self.body()
        with LOCK:
            user, mode = STATE["access"].get(self.bearer()), STATE["mode"]
        if not user:
            return self.refuse(401, "expired-token", "Token expired")
        if not fake_docs.put(self, route, body, mode):
            self.refuse(404, "not-found", "Not served by the fake")

    def do_POST(self):
        if self.note_route("POST"):
            return
        route = urlparse(self.path).path
        if Comms.handles(route):
            return self.write_comms("POST", route)
        if route.startswith(("/api/v1/tasks/", "/api/v1/task-lists/")) and self.task_route("POST"):
            return
        if fake_org.handles(route):
            return self.organization("POST", route)
        body = self.body()
        if route.startswith("/api/v1/requests/"):
            with LOCK:
                user = STATE["access"].get(self.bearer())
            if not user:
                return self.refuse(401, "expired-token", "Token expired")
            if REQUESTS.answer(self, route, body):
                return
        if route.startswith("/api/v1/notifications/"):
            with LOCK:
                user = STATE["access"].get(self.bearer())
            if not user:
                return self.refuse(401, "expired-token", "Token expired")
            if INBOX.post(self, route, body):
                return
        if route.startswith("/api/v1/docs/"):
            with LOCK:
                user = STATE["access"].get(self.bearer())
            if not user:
                return self.refuse(401, "expired-token", "Token expired")
            if fake_docs.post(self, route, body):
                return
        if route == "/control":
            return self.control(body)
        if route == "/api/v1/auth/login":
            person = PEOPLE.get(body.get("username"))
            if not person or body.get("password") != "password-1":
                return self.refuse(401, "invalid-credentials", "Wrong username or password")
            with LOCK:
                pair = mint(person["username"])
            return self.ok({**pair, "session": person}, f"client={body.get('client')}")
        if route in ("/api/v1/auth/refresh", "/api/v1/auth/logout"):
            with LOCK:
                held = STATE["refresh"].get(self.bearer())
                if held and route.endswith("logout"):
                    sign_out(held["user"])
                    return self.ok({}, "signed out")
                if not held or held["spent"]:
                    if held:
                        sign_out(held["user"])
                    return self.refuse(401, "unauthorized", "Session revoked", "REUSED" if held else "")
                held["spent"] = True
                pair = mint(held["user"])
            return self.ok(pair, "rotated")
        caller = STATE["access"].get(self.bearer())
        if caller and route == "/api/v1/auth/change-password":
            if body.get("currentPassword") != "password-1":
                return self.refuse(400, "wrong-password", "That is not your current password")
            with LOCK:
                PEOPLE[caller].pop("mustChangePassword", None)
                pair = mint(caller)
            return self.ok(pair, "changed")
        if caller and fake_calls.post(self, route, body, PEOPLE[caller]):
            return
        self.refuse(404, "not-found", "Not served by the fake")

    def control(self, body):
        with LOCK:
            fake_calls.control(body, STATE["streams"])
            STATE["mode"] = body.get("mode", STATE["mode"])
            STATE["client_list"] = body.get("clientList", STATE["client_list"])
            STATE["client_space"] = body.get("clientSpace", STATE["client_space"])
            STATE["delay"] = body.get("delay", STATE["delay"])
            STATE["brief"] = body.get("brief", STATE["brief"])
            STATE["goneSpaces"] = body.get("goneSpaces", STATE.get("goneSpaces", []))
            if body.get("expire"):
                STATE["access"] = {}
            if body.get("push"):
                for stream in STATE["streams"]:
                    stream.put(f'event: task:update\ndata: {{"taskId": "{fake_tasks.fake_id(12)}"}}\n\n')

            def push_task(event, task_id):
                for stream in STATE["streams"]:
                    stream.put(f'event: {event}\ndata: {{"taskId": "{task_id}"}}\n\n')

            fake_tasks.control(body, push_task)
        COMMS.control(body, push)
        REQUESTS.control(body, push)
        self.ok({"mode": STATE["mode"], "streams": len(STATE["streams"])})

    def do_GET(self):
        if self.note_route("GET"):
            return
        url = urlparse(self.path)
        with LOCK:
            user, mode = STATE["access"].get(self.bearer()), STATE["mode"]
        if not user:
            return self.refuse(401, "expired-token", "Token expired")
        if url.path == "/api/v1/events":
            return self.stream()
        if mode == "failing":
            return self.refuse(500, "internal", "The fake is failing")
        if mode == "slow":
            time.sleep(STATE["delay"])
        query = parse_qs(url.query)
        if fake_calls.get(self, url.path, query):
            return
        if fake_org.get(self, url.path):
            return
        if url.path != "/api/v1/tasks/" and self.task_route("GET"):
            return
        if url.path == "/api/v1/auth/tokens":
            return self.ok([
                {"id": "t1", "name": "Claude Code", "preview": "cac_ab12", "scopes": ["tasks:write", "docs:write"], "createdAt": "2026-10-02T12:00:00Z", "lastUsedAt": "2026-12-20T12:00:00Z"},
                {"id": "t2", "name": "Reading only", "preview": "cac_cd34", "scopes": [], "createdAt": "2026-11-05T12:00:00Z"},
            ])
        if url.path == "/api/v1/notifications/preferences":
            return self.ok(PREFS)
        if url.path == "/api/v1/me/brief":
            if STATE["brief"] == "failing":
                return self.refuse(500, "internal", "The fake is failing")
            return self.ok(fake_today.brief(tasks({"orgId": ["o1"]}), STATE["brief"]) if STATE["long"] and user != "bob" else None)
        if url.path == "/api/v1/auth/me":
            return self.ok(PEOPLE[user])
        if url.path == "/api/v1/organizations/":
            if mode == "orgs-failing":
                return self.refuse(500, "internal", "The fake is failing", user)
            return self.ok(BOBS if user == "bob" else ORGS, user)
        if re.fullmatch(r"/api/v1/organizations/[\w-]+/members", url.path):
            return self.ok([{"userId": p["id"], "username": p["username"], "name": p.get("name"), "role": "member"} for p in fake_tasks.PEOPLE])
        if url.path == "/api/v1/task-spaces/":
            return self.ok(tree(query.get("orgId", [""])[0]))
        if url.path == "/api/v1/tasks/":
            org = query.get("orgId", ["o1"])[0]
            if org not in [o["id"] for o in (BOBS if user == "bob" else ORGS)]:
                return self.refuse(403, "forbidden", "Not a member", user)
            return self.ok([] if mode == "empty" else tasks(query), user)
        if mode == "empty" and url.path in ("/api/v1/dm/", "/api/v1/chat/latest"):
            return self.ok([])
        if INBOX.get(self, url.path, query, mode):
            return
        if url.path.startswith("/api/v1/requests"):
            if mode == "empty":
                return self.ok({"requests": [], "next": ""} if "limit" in query else [])
            if REQUESTS.get(self, url.path, query, user):
                return
        if COMMS.get(self, url.path, query, user):
            return
        if fake_docs.get(self, url.path, query, mode):
            return
        self.ok([])

    def stream(self):
        mailbox = queue.Queue()
        with LOCK:
            STATE["streams"].append(mailbox)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.say(200, "stream open")
        try:
            while True:
                try:
                    frame = mailbox.get(timeout=5)
                except queue.Empty:
                    frame = "event: ping\ndata: {}\n\n"
                self.wfile.write(frame.encode())
                self.wfile.flush()
        except OSError:
            self.say(200, "stream closed")
        finally:
            with LOCK:
                STATE["streams"].remove(mailbox)


class Server(ThreadingHTTPServer):
    # The core opens a dozen connections at once. With Python's queue of 5,
    # lists fail at random on a Mac.
    request_queue_size = 128


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8787
    if sys.argv[2:] == ["long"]:
        STATE["long"] = True
        SPACES["o1"] = fake_today.SPACES
    # The emulator reaches this machine's loopback as 10.0.2.2.
    Server(("127.0.0.1", port), Handler).serve_forever()
