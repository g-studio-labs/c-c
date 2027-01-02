"""Invented personal notes for `fake_server.py`: a small tree that remembers
what is written while the server runs."""

WHEN = "2026-12-18T16:30:00Z"

NOTES = {
    "n1": {"title": "Holiday sale", "favorite": True, "body": "## What to prepare\n\n- [x] Poster sizes\n- [ ] Ask the printer for the last day\n\nThe budget is in [the other page](/notes/n3)."},
    "n2": {"parentId": "n1", "title": "Questions for the printer, with a title long enough to need two lines on a phone", "body": "Paper weight?"},
    "n3": {"title": "Budget", "body": "Paper and ink."},
    "n4": {"title": "", "body": ""},
}


def note(note_id):
    one = NOTES[note_id]
    return {"id": note_id, "title": one["title"], "body": one["body"], "bodyHash": f"h{len(one['body'])}", "favorite": one.get("favorite", False), "updatedAt": WHEN, **({"parentId": one["parentId"]} if one.get("parentId") else {})}


def tree():
    return [
        {"id": key, "position": at, "title": one["title"], "hasBody": bool(one["body"]), "favorite": one.get("favorite", False), **({"parentId": one["parentId"]} if one.get("parentId") else {})}
        for at, (key, one) in enumerate(NOTES.items())
    ]


TRASH = {}


def handle(handler, method, path, query, body, mode):
    """Answers `/api/v1/notes/…`; `False` if it is not one of these."""
    if not path.startswith("/api/v1/notes/"):
        return False
    key = path.removeprefix("/api/v1/notes/").strip("/")
    if key == "trash" and method == "GET":
        handler.ok([{"id": i, "title": n["title"], "deletedAt": WHEN, "subpages": 0} for i, n in TRASH.items()])
    elif key == "trash" and method == "DELETE":
        TRASH.clear()
        handler.ok({})
    elif key.startswith("trash/"):
        one = key.removeprefix("trash/").removesuffix("/restore")
        gone = TRASH.pop(one, None)
        if gone and method == "POST":
            NOTES[one] = gone
        handler.ok({})
    elif method == "GET" and not key:
        handler.ok([] if mode == "empty" else tree())
    elif method == "GET" and key == "search":
        wanted = query.get("q", [""])[0].lower()
        handler.ok([{"id": i, "title": n["title"], "excerpt": n["body"][:80]} for i, n in NOTES.items() if wanted in (n["title"] + n["body"]).lower()])
    elif method == "POST" and not key:
        new = f"n{len(NOTES) + 1}"
        NOTES[new] = {"title": body.get("title", ""), "body": "", **({"parentId": body["parentId"]} if body.get("parentId") else {})}
        handler.ok(note(new))
    elif key not in NOTES:
        handler.refuse(404, "not-found", "No such note")
    elif method == "GET":
        links = [{"id": i, "title": n["title"]} for i, n in NOTES.items() if f"/notes/{key})" in n["body"]]
        handler.ok({"note": note(key), "backlinks": links or None, "attachments": None})
    elif method == "PATCH" and mode == "conflict" and "body" in body:
        new = f"n{len(NOTES) + 1}"
        NOTES[new] = {"parentId": key, "title": NOTES[key]["title"] + " (conflict)", "body": body["body"]}
        handler.ok({"note": note(key), "conflict": {"id": new, "title": NOTES[new]["title"], "position": 9}})
    elif method == "PATCH":
        NOTES[key].update({name: value for name, value in body.items() if name in ("title", "body", "favorite")})
        handler.ok({"note": note(key)})
    elif method == "DELETE":
        for gone in [key] + [i for i, n in NOTES.items() if n.get("parentId") == key]:
            one = NOTES.pop(gone, None)
            if one:
                TRASH[gone] = one
        handler.ok({})
    else:
        return False
    return True
