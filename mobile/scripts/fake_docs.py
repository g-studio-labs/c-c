"""Invented documents for `fake_server.py`: a space with a cover page, its four
tabs, nested pages, decisions and a picture."""

import struct
import zlib

WHEN = "2026-12-18T16:30:00Z"

OVERVIEW = """## What this is

The **demo product**: a small shop where people order printed posters. Read the [runbook](/tasks?doc=space:s1&tab=runbook) before touching production, and see [how we ship](/tasks?doc=space:s1&page=p1).

## Who does what

| Area | Person | Backup | Where it lives | Last checked |
|---|---|---|---|---|
| Checkout and payments | Ana Ruiz | Bob Lane | `services/checkout` | 12 Dec |
| Print queue | Carla Mox | Ana Ruiz | `workers/print` | 3 Nov |
| Support mail | Dan Vey | Carla Mox | shared inbox | never |

### Environments

- **Staging** restarts every night.
- Production is deployed by hand:
  1. Tag the release.
  2. Press *Deploy*.
- [x] Alerts wired
- [ ] Load test before the holidays

> If the print queue stops, do not restart the whole host.

![The order flow](/api/v1/docs/d1/attachments/a1/raw)

## Links that leave

The public status page is at https://status.example.test and the old one [no longer exists](/tasks?doc=list:gone).
"""

RUNBOOK = """## Deploy

```sh
git tag v$(date +%Y.%m.%d) && git push --tags   # the pipeline takes it from here, do not run it twice
./scripts/check.sh --production
```

## Roll back

Deploy the previous tag. The database is not rolled back: migrations only add.

## When the queue is stuck

1. Look at the worker log.
2. Retry the stuck job from the admin page.

""" + "".join(f"## Case {n}\n\nWhat to do when case {n} happens: look, write it down, then act.\n\n" for n in range(1, 9))

PAGES = [
    {"id": "p1", "rank": "1", "title": "How we ship", "hasBody": True, "updatedAt": WHEN, "subpages": 1},
    {"id": "p2", "parentId": "p1", "rank": "1", "title": "Release checklist for the week of the holiday sale", "hasBody": True, "updatedAt": WHEN},
    {"id": "p3", "rank": "2", "title": "Meeting notes", "hasBody": False, "updatedAt": WHEN},
]

BODIES = {
    "p1": "## Branches\n\nWork on a branch, open a pull request, merge when green. The list is in the [release checklist](/tasks?doc=space:s1&page=p2).\n\n## Freeze\n\nNothing ships on Friday afternoon.",
    "p2": "- [x] Tag\n- [ ] Announce\n- [ ] Watch the graphs for an hour",
    "p3": "",
}

DECISIONS = [
    {"id": "dec2", "title": "Payments go through one provider", "body": "Two providers doubled the support work.", "tag": "payments", "authorName": "Ana Ruiz", "decidedAt": "2026-12-10T15:00:00Z", "origin": "task", "originTaskId": "00000000-0000-4000-8000-000000000012", "originTitle": "Ship the sign-in screen", "supersedesId": "dec1", "links": []},
    {"id": "dec1", "title": "Offer two payment providers", "body": "So that one outage does not stop sales.", "authorName": "Bob Lane", "decidedAt": "2026-10-02T15:00:00Z", "origin": "message", "originTitle": "product", "via": "mcp", "supersededById": "dec2", "links": []},
]


def png(width=480, height=200):
    """A picture with three blocks, so that it is clear it was painted."""
    colours = [(62, 99, 221), (44, 160, 130), (235, 160, 60)]
    row = b"\x00" + b"".join(bytes(colours[x * 3 // width]) for x in range(width))
    raw = row * height

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def marks(org):
    if org != "o1":
        return {}
    return {
        "space:s1": {"written": True, "maintainerId": "u1", "maintainerName": "Ana Ruiz", "reviewedAt": "2026-12-01T12:00:00Z", "pages": 3},
        "list:l2": {"written": True, "stale": True, "reviewedAt": "2026-07-01T12:00:00Z"},
    }


def sections(body, prefix):
    found, fenced = [], False
    for line in body.split("\n"):
        if line.startswith("```"):
            fenced = not fenced
        level = len(line) - len(line.lstrip("#"))
        if not fenced and 1 <= level <= 6 and line[level:].startswith(" "):
            found.append({"id": f"{prefix}-{len(found)}", "heading": line[level:].strip(), "level": level, "index": len(found)})
    return found


def tab(key, body):
    return {"key": key, "body": body, "bodyHash": f"h-{key}", "updatedAt": WHEN, "updatedByName": "Ana Ruiz", "sections": sections(body, key)}


# What has been saved, so that reading it again shows it.
SAVED = {}


def document(node):
    if node != "s1":
        return {"doc": None, "tabs": [], "decisions": []}
    info = {
        "id": "d1", "updatedAt": WHEN, "maintainerId": "u1", "maintainerName": "Ana Ruiz",
        "reviewedAt": "2026-12-01T12:00:00Z", "reviewedByName": "Ana Ruiz", "pinnedLine": "Deploys: Tuesdays and Thursdays", "stale": False,
    }
    tabs = [tab(key, SAVED.get(key, body)) for key, body in (("overview", OVERVIEW), ("runbook", RUNBOOK), ("links", ""))]
    return {"doc": info, "tabs": tabs, "decisions": DECISIONS}


def page(page_id):
    item = next((p for p in PAGES if p["id"] == page_id), None)
    if not item:
        return None
    body = BODIES[page_id]
    parent = next((p for p in PAGES if p["id"] == item.get("parentId")), None)
    return {
        "page": {"id": page_id, "title": item["title"], "body": body, "bodyHash": f"h-{page_id}", "updatedAt": WHEN, "updatedByName": "Bob Lane", "sections": sections(body, page_id), **({"parentId": item["parentId"]} if parent else {})},
        "breadcrumb": [{"id": parent["id"], "title": parent["title"]}] if parent else [],
        "children": [p for p in PAGES if p.get("parentId") == page_id],
        "referencedFrom": [{"kind": "tab", "title": "Product", "where": "overview", "link": "/tasks?doc=space:s1&tab=overview"}] if page_id == "p1" else [],
    }


def put(handler, path, body, mode):
    """Saves a tab of `s1`. In `conflict` mode someone else saved first."""
    parts = path.removeprefix("/api/v1/docs/").strip("/").split("/")
    if parts[:3] != ["space", "s1", "tabs"]:
        return False
    key = parts[-1]
    if mode == "conflict" and body.get("baseHash") != "h-theirs":
        answer = document("s1")
        answer["tabs"] = [dict(tab(key, "## What this is\n\nBob rewrote this a minute ago."), bodyHash="h-theirs", updatedByName="Bob Lane")]
        handler.answer(409, {"success": False, "error": "doc-conflict", "message": "Changed", "data": answer})
    else:
        SAVED[key] = body.get("body", "")
        handler.ok(document("s1"))
    return True


def said(seq, name, **more):
    return {"id": f"m{seq}", "seq": seq, "kind": "message", "author": {"name": name, "external": False}, "createdAt": WHEN, **more}


POINTS = [
    {"id": "1", "kind": "aprobar", "text": "We ship on Friday", "status": "open", "pending": True, "consensus": {"state": "disagreement", "votes": [{"name": "Pat", "verdict": "approve"}, {"name": "Bob Lane", "verdict": "reject"}]}, "messages": [said(1, "Pat", verdict="approve", body="Friday works, but **not** before noon.", author={"name": "Pat", "external": True}, attachments=[{"fileName": "stalls.png", "contentType": "image/png", "bytes": 4096}]), said(2, "Bob Lane", verdict="reject", author={"name": "Bob Lane", "external": True, "viaAgent": True})]},
    {"id": "2", "kind": "dato", "text": "How many stalls are booked?", "status": "applied", "appliedSha": "a1b2c3d", "consensus": {"state": "none"}, "messages": [{"id": "m3", "seq": 3, "kind": "status", "status": "applied", "author": {"name": "Ana Ruiz"}, "createdAt": WHEN}]},
]
GENERAL = []


def patch(handler, path, body):
    """Marks a point of `p1`."""
    point = next((p for p in POINTS if path == f"/api/v1/docs/space/s1/pages/p1/points/{p['id']}"), None)
    if not point:
        return False
    # The app sends the fields it does not set as null; the server answers them as empty text.
    point["status"] = body.get("status") or point["status"]
    point["pending"] = False
    point["appliedSha"], point["statusNote"] = body.get("sha") or "", body.get("note") or ""
    handler.ok(point)
    return True


def post(handler, path, body):
    """Creates a page of `s1`, or a reply under `p1`."""
    base = "/api/v1/docs/space/s1/pages/p1/points/"
    if path.startswith(base) and path.endswith("/messages"):
        key = path.removeprefix(base).removesuffix("/messages")
        message = said(10 + len(GENERAL) + sum(len(p["messages"]) for p in POINTS), "Ana Ruiz", body=body.get("body", ""))
        next((p["messages"] for p in POINTS if p["id"] == key), GENERAL).append(message)
        handler.ok(message)
        return True
    if path != "/api/v1/docs/space/s1/pages":
        return False
    page_id = f"p{len(PAGES) + 1}"
    PAGES.append({"id": page_id, "rank": "9", "title": body.get("title") or "", "hasBody": bool(body.get("body")), "updatedAt": WHEN, **({"parentId": body["parentId"]} if body.get("parentId") else {})})
    BODIES[page_id] = body.get("body", "")
    handler.ok(page(page_id)["page"])
    return True


def get(handler, path, query, mode):
    """Answers a GET under `/api/v1/docs/`; `False` if it is not one of these."""
    if path == "/api/v1/doc-point-messages/m1/attachments/0":
        data = png()
        handler.send_response(200)
        handler.send_header("Content-Type", "image/png")
        handler.send_header("Content-Length", str(len(data)))
        handler.end_headers()
        handler.wfile.write(data)
        handler.say(200)
        return True
    if not path.startswith("/api/v1/docs/"):
        return False
    parts = path.removeprefix("/api/v1/docs/").strip("/").split("/")
    if parts == [""]:
        handler.ok({} if mode == "empty" else marks(query.get("orgId", [""])[0]))
    elif parts[1:] == ["attachments", "a1", "raw"]:
        data = png()
        handler.send_response(200)
        handler.send_header("Content-Type", "image/png")
        handler.send_header("Content-Length", str(len(data)))
        handler.end_headers()
        handler.wfile.write(data)
        handler.say(200)
    elif len(parts) == 2:
        handler.ok({"doc": None, "tabs": [], "decisions": []} if mode == "empty" else document(parts[1]))
    elif parts[2:] == ["pages", "p1", "points"]:
        handler.ok({"points": POINTS, "general": GENERAL, "cursor": 9})
    elif len(parts) == 5 and parts[4] == "points":
        handler.ok({"points": [], "general": [], "cursor": 0})
    elif parts[2:] == ["pages"]:
        handler.ok(PAGES if parts[1] == "s1" and mode != "empty" else [])
    elif len(parts) == 4 and parts[2] == "pages" and page(parts[3]):
        handler.ok(page(parts[3]))
    else:
        handler.refuse(404, "not-found", "Not served by the fake")
    return True
