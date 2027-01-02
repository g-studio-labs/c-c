"""The open task of `fake_server.py`: invented data, kept in memory.

What the control endpoint adds here:

    curl -X POST localhost:8787/control -d '{"comment": "t12"}'   # someone else comments, live
    curl -X POST localhost:8787/control -d '{"delete": "t14"}'    # someone else deletes it
    curl -X POST localhost:8787/control -d '{"reset": true}'      # every task as it started
    curl -X POST localhost:8787/control -d '{"clientList": "l1"}' # that list is a client's (before signing in)
    curl -X POST localhost:8787/control -d '{"clientSpace": "s1"}' # the whole space is (lists inherit it)
    curl -X POST localhost:8787/control -d '{"rewrite": "t12"}'   # someone else saves its description
    curl -X POST localhost:8787/control -d '{"retitle": "t12"}'   # someone else renames it

Ids are uuids, as the real ones; `t12` above is short for `fake_id(12)`.
    curl -X POST localhost:8787/control -d '{"tasks": "failing"}' # 500 on the detail; "ok" undoes it
    curl -X POST localhost:8787/control -d '{"writes": "failing"}' # 500 on every change
    curl -X POST localhost:8787/control -d '{"people": "failing"}' # 500 on who is in the organization; "empty": nobody else
"""

import json
import re
import struct
import time
import zlib
from datetime import datetime, timedelta, timezone
from urllib.parse import parse_qs

STATE = {"tasks": "ok", "writes": "ok", "people": "ok", "changed": {}, "deleted": set(), "files": {}, "minted": 0}

def fake_id(seq):
    return f"00000000-0000-4000-8000-{int(seq):012d}"


def full(written):
    """`t12` is how the control commands and these scripts name a task."""
    return fake_id(written[1:]) if re.fullmatch(r"t\d+", written or "") else written


PEOPLE = [
    {"id": "u1", "username": "ana", "name": "Ana Ruiz"},
    {"id": "u4", "username": "lucia", "name": "Lucía Ortega"},
    # The same ids as in `fake_comms.py`, which makes groups with whoever is picked here.
    {"id": "7d1f4c2a-1111-4222-8333-000000000004", "username": "luis", "name": "Luis Ortega"},
    {"id": "u5", "username": "bea", "name": "Bea Santos"},
    {"id": "u6", "username": "marco", "name": "Marco Díaz"},
    {"id": "u10", "username": "jorge"},
]
# `o2`: Ana and Bea are in both organizations, the others only in this one.
HARBOR_PEOPLE = [PEOPLE[0], PEOPLE[3], {"id": "u11", "username": "nora", "name": "Nora Vidal"}, {"id": "u12", "username": "hugo", "name": "Hugo Prieto"}]


def people_of(org):
    return HARBOR_PEOPLE if org == "o2" else PEOPLE


TAGS = [
    {"id": "g1", "orgId": "o1", "name": "mobile", "color": "#8B5CF6"},
    {"id": "g2", "orgId": "o1", "name": "onboarding", "color": "#20D9E8"},
]
COLUMNS = [("pending", "Open", "open"), ("in_progress", "In progress", "active"), ("resolved", "Done", "done"), ("closed", "Closed", "done")]

DESCRIPTION = """The test group cannot get in on a **small phone**: the button hides behind the keyboard.

## What to do

1. Keep the button above the keyboard.
2. Say why it failed, [as the web does](https://example.test/guide).
   - wrong password
   - no network

- [x] Draw the screen
- [ ] Try it on a real phone

### Notes

> The invite expires in a week.

```kotlin
Modifier.imePadding()
```

| Phone | Width | Works |
|---|---|---|
| Small | 360 dp | no |
| Large | 412 dp | yes |

![How it looks today](/api/v1/tasks/00000000-0000-4000-8000-000000000012/attachments/a1/raw)

A very long address that has to wrap: https://example.test/a/very/long/path/that/does/not/fit/in/one/line/of/a/phone
"""


def stamp(hours_ago=0):
    return (datetime.now(timezone.utc) - timedelta(hours=hours_ago)).strftime("%Y-%m-%dT%H:%M:%SZ")


def png(width=640, height=360):
    """A picture drawn here: two bands of colour."""
    rows = b"".join(b"\x00" + bytes((40, 30, 60) if y < height // 4 else (139, 92, 246) if (y // 40) % 2 else (32, 200, 216)) * width for y in range(height))
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


PDF = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Kids[]/Count 0>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n"


def column(status):
    name, kind = next((n, k) for s, n, k in COLUMNS if s == status)
    return {"id": f"s-{status}", "listId": "l1", "name": name, "kind": kind, "status": status, "color": "#7D8BA3"}


def attachment(task_id, file_id, name, kind, data, comment_id=None):
    STATE["files"][file_id] = (name, kind, data)
    return {
        "id": file_id, "itemId": task_id, "url": f"/api/v1/tasks/{task_id}/attachments/{file_id}/raw", "fileName": name,
        "contentType": kind, "bytes": len(data), "createdAt": stamp(30), "updatedAt": stamp(30),
        **({"commentId": comment_id} if comment_id else {}),
    }


def comment(cid, user, body, hours, **more):
    person = next((p for p in PEOPLE if p["id"] == user), {"name": "", "username": ""})
    return {
        "id": cid, "authorUserId": user, "authorName": person.get("name") or person["username"], "visibility": "public",
        "kind": "user", "body": body, "attachments": [], "createdAt": stamp(hours), "updatedAt": stamp(hours), **more,
    }


def card(seq, title, status, priority="medium"):
    return {"id": fake_id(seq), "seq": seq, "title": title, "priority": priority, "statusId": f"s-{status}", "updatedAt": stamp(1), "createdAt": stamp(50)}


def rich(task_id):
    shot = attachment(task_id, "a1", "sign-in-small-phone.png", "image/png", png())
    plan = attachment(task_id, "a2", "test-plan.pdf", "application/pdf", PDF)
    return {
        "attachments": [shot, plan],
        "tags": TAGS,
        "assignees": [PEOPLE[0], PEOPLE[1]],
        "subtasks": [card(61, "Measure the keyboard on three phones", "resolved"), card(62, "Move the button above it", "pending"), card(63, "Write what the error says in each case, also when there is no network at all", "pending")],
        "blockedBy": [
            {"id": fake_id(14), "ref": "demo-14", "title": "Write the empty state for the task list", "status": "in_progress", "open": True},
            {"id": fake_id(9), "ref": "demo-9", "title": "Choose the icon", "status": "resolved", "open": False},
        ],
        "comments": [
            comment("c0", "u1", "status: pending → in_progress", 70, kind="system"),
            comment("c1", "u4", "I could reproduce it on a 360 dp phone.\nThe keyboard covers **half** of the button.", 26),
            comment("c2", "u1", "Thanks, [@lucia](cac:user/11111111-1111-4111-8111-111111111111). I am on it.", 3),
            comment("c3", "u1", "Checked `SignIn.kt`: the padding is applied twice.", 2, via="mcp", visibility="internal", agent={"of": "Ana Ruiz", "role": "builder"}),
        ],
        "description": DESCRIPTION,
        "handoff": "**Done:** the screen. **Next:** try it on a real phone before Friday.",
    }


def base(task_id, row):
    client = row["seq"] == 40
    task = {
        "id": task_id, "orgId": "o3" if row["seq"] == 51 else "o1", "listId": "l1", "spaceId": row.get("spaceId", "s1"), "projectId": "p1" if client else "",
        "seq": row["seq"], "title": row["title"], "status": row["status"], "priority": row["priority"], "visibility": "public" if client else "internal",
        "createdAt": stamp(90), "updatedAt": stamp(1), "description": "", **({"dueAt": row["dueAt"]} if row.get("dueAt") else {}),
    }
    detail = {
        "task": task, "ref": row.get("folio") or f"demo-{row['seq']}", "listName": row.get("listName", "Backlog"), "spaceName": row.get("spaceName", "Product"),
        "tags": [], "assignees": [PEOPLE[0]], "comments": [], "attachments": [], "subtasks": [], "blockedBy": [], "decisions": [],
    }
    if row["seq"] in (12, 40):
        extra = rich(task_id)
        task["description"] = extra.pop("description")
        task["handoff"] = extra.pop("handoff")
        task["handoffAt"] = stamp(5)
        detail.update(extra, handoffBy="Ana Ruiz")
    if row.get("parentTitle"):
        detail["parent"] = card(row["parentSeq"], row["parentTitle"], "in_progress")
        task["parentId"] = detail["parent"]["id"]
    return detail


def find(task_id, rows):
    if task_id in STATE["deleted"]:
        return None
    if task_id not in STATE["changed"]:
        row = next((r for r in rows if r["id"] == task_id), None)
        subtask = next((seq for seq in (61, 62, 63) if fake_id(seq) == task_id), None)
        if row is None and subtask:
            sub = card(subtask, "A subtask of the sign-in screen", "pending")
            row = {**sub, "status": "pending", "parentSeq": 12, "parentTitle": "Ship the sign-in screen to the test group"}
        if row is None:
            return None
        STATE["changed"][task_id] = base(task_id, row)
    detail = STATE["changed"][task_id]
    detail["status"] = column(detail["task"]["status"])
    return detail


def changed(detail):
    detail["task"]["updatedAt"] = stamp()
    return detail


def create(handler):
    raw = handler.rfile.read(int(handler.headers.get("Content-Length") or 0))
    body = json.loads(raw)
    if STATE["writes"] == "failing":
        return handler.refuse(500, "internal", "The fake is failing")
    if STATE["writes"] == "slow":
        time.sleep(3)
    STATE["minted"] += 1
    seq = 70 + STATE["minted"]
    detail = base(fake_id(seq), {"seq": seq, "title": body["title"], "status": "pending", "priority": body.get("priority", "normal"), "dueAt": body.get("dueAt")})
    detail["task"]["description"] = body.get("description", "")
    detail["assignees"] = [p for p in PEOPLE if p["id"] in body.get("assigneeIds", [])]
    STATE["changed"][fake_id(seq)] = detail
    handler.ok(detail["task"], f"created {json.dumps(body, sort_keys=True)}")


def control(body, push):
    if body.get("reset"):
        STATE.update(tasks="ok", writes="ok", people="ok", minted=0)
        for kept in ("changed", "deleted", "files"):
            STATE[kept].clear()
    body = {key: full(value) if key in ("comment", "delete", "rewrite", "retitle") else value for key, value in body.items()}
    if body.get("retitle") in STATE["changed"]:
        STATE["changed"][body["retitle"]]["task"]["title"] = "Retitled by someone else"
        push("task:update", body["retitle"])
    if body.get("rewrite") in STATE["changed"]:
        STATE["changed"][body["rewrite"]]["task"]["description"] = "Someone else rewrote this while you were writing."
        push("task:update", body["rewrite"])
    for key in ("tasks", "writes", "people"):
        if key in body:
            STATE[key] = body[key]
    if body.get("comment") in STATE["changed"]:
        STATE["minted"] += 1
        STATE["changed"][body["comment"]]["comments"].append(comment(f"live{STATE['minted']}", "u6", "I just saw this from another phone.", 0))
        push("task:update", body["comment"])
    if body.get("delete"):
        STATE["deleted"].add(body["delete"])
        push("task:delete", body["delete"])


def multipart_file(headers, raw):
    boundary = headers.get("Content-Type", "").split("boundary=")[-1].encode()
    for part in raw.split(b"--" + boundary):
        head, _, data = part.partition(b"\r\n\r\n")
        name = re.search(rb'filename="([^"]*)"', head)
        if name:
            return name.group(1).decode("utf-8", "replace"), data.removesuffix(b"\r\n")
    return "file", b""


def serve(handler, method, url, user, rows):
    """True if the request was one of these."""
    path = url.path
    if method == "GET" and path == "/api/v1/users/search":
        if STATE["people"] == "failing":
            handler.refuse(500, "internal", "The fake is failing")
        else:
            handler.ok([] if STATE["people"] == "empty" else people_of(parse_qs(url.query).get("orgId", ["o1"])[0]))
        return True
    if method == "GET" and path == "/api/v1/task-tags/":
        handler.ok(TAGS)
        return True
    if method == "GET" and re.fullmatch(r"/api/v1/organizations/\w+/agents", path):
        handler.ok([])
        return True
    if method == "GET" and re.fullmatch(r"/api/v1/task-lists/\w+/statuses", path):
        handler.ok([column(s) for s, _, _ in COLUMNS])
        return True
    if method == "POST" and re.fullmatch(r"/api/v1/task-lists/[\w-]+/tasks", path):
        create(handler)
        return True
    found = re.fullmatch(r"/api/v1/tasks/(by-ref/)?([\w-]+)(/.*)?", path)
    if not found:
        return False
    by_ref, task_id, rest = found.groups()
    if by_ref and "-" in task_id:
        task_id = fake_id(task_id.rsplit("-", 1)[-1])
    detail = find(task_id, rows)
    if detail is None:
        handler.refuse(404, "not-found", "No such task")
        return True
    raw = handler.rfile.read(int(handler.headers.get("Content-Length") or 0))
    if method == "GET":
        served = re.fullmatch(r"/attachments/([\w-]+)/raw", rest or "")
        if served:
            name, kind, data = STATE["files"][served.group(1)]
            handler.send_response(200)
            handler.send_header("Content-Type", kind)
            handler.send_header("Content-Length", str(len(data)))
            handler.end_headers()
            handler.wfile.write(data)
            handler.say(200)
        elif STATE["tasks"] == "failing":
            handler.refuse(500, "internal", "The fake is failing")
        else:
            handler.ok(detail)
        return True
    if STATE["writes"] == "failing":
        handler.refuse(500, "internal", "The fake is failing")
        return True
    if STATE["writes"] == "slow":
        time.sleep(3)
    # Refused late: whoever wrote has had time to leave the screen.
    if STATE["writes"] == "slow-failing":
        time.sleep(4)
        handler.refuse(500, "internal", "The fake is failing")
        return True
    task = detail["task"]
    if rest and rest.startswith("/attachments"):
        if method == "POST":
            name, data = multipart_file(handler.headers, raw)
            STATE["minted"] += 1
            kind = "image/png" if data.startswith(b"\x89PNG") else "image/jpeg" if data.startswith(b"\xff\xd8") else "application/octet-stream"
            added = attachment(task_id, f"up{STATE['minted']}", name, kind, data)
            detail["attachments"].append(added)
            handler.ok(added, f"{len(data)} bytes")
        else:
            gone = rest.split("/")[-1]
            detail["attachments"] = [a for a in detail["attachments"] if a["id"] != gone]
            handler.ok({})
        return True
    body = json.loads(raw) if raw else {}
    if rest == "/move":
        task["status"] = body["statusId"].removeprefix("s-")
        changed(detail)
        for other in STATE["changed"].values():
            for sub in other["subtasks"]:
                if sub["id"] == task_id:
                    sub["statusId"] = body["statusId"]
        handler.ok({}, f"to {task['status']}")
    elif rest == "/comments":
        STATE["minted"] += 1
        detail["comments"].append(comment(f"n{STATE['minted']}", next(p["id"] for p in PEOPLE if p["username"] == user), body["body"], 0, visibility=body.get("visibility", "public")))
        handler.ok(changed(detail))
    elif rest and rest.startswith("/comments/"):
        target = rest.split("/")[-1]
        if method == "DELETE":
            detail["comments"] = [c for c in detail["comments"] if c["id"] != target]
        else:
            for c in detail["comments"]:
                if c["id"] == target:
                    c.update(body=body["body"], updatedAt=stamp())
        handler.ok({})
    elif method == "PATCH" and not rest:
        for key in ("title", "description", "priority", "dueAt"):
            if key in body:
                task[key] = body[key]
        if body.get("clearDueAt"):
            task.pop("dueAt", None)
        if "assigneeIds" in body:
            detail["assignees"] = [p for p in PEOPLE if p["id"] in body["assigneeIds"]]
        handler.ok(changed(detail), f"patched {','.join(body)}")
    else:
        handler.refuse(404, "not-found", "Not served by the fake")
    return True
