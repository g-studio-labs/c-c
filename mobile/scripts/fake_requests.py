"""«Por atender» for the fake server: one open request of each kind and a closed one.

Invented data only. An answer closes its request, as the server does, and a
second one gets 409.

`POST /control` also takes: `redoDraft` (the agent rewrites req-1),
`loseAnswer` (the next answer is kept and its reply lost) and `newRequest`
(one more arrives).
"""

import re
import time

ANA = {"id": "u1", "name": "Ana Ruiz"}
LUIS = {"id": "7d1f4c2a-1111-4222-8333-000000000004", "name": "Luis Ortega"}


def ago(minutes):
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() - 60 * minutes))


def request(n, kind, summary, body, minutes, of=ANA, **more):
    return {
        "id": f"r{n}", "code": f"req-{n}", "orgId": "o1", "kind": kind, "summary": summary, "body": body, "version": 1,
        "task": {"id": "t14", "ref": "demo-14", "title": "Write the empty state for the task list"},
        "status": "open", "requestedOf": of, "requestedBy": LUIS, "via": "mcp", "createdAt": ago(minutes), **more,
    }


WHY = {
    "why": "The testers are waiting to know whether build 14 is the one to try, and the last note went out without saying what changed. " * 2,
    "checked": "The build installed on a small phone and on a tablet, signing in worked on both, and nobody has written to the channel about this build yet. " * 2,
    "ifYes": "The note is posted in #Product as written.",
    "ifNo": "Nothing is posted and the testers keep using build 13.",
    "whyNotAgent": "It is a message to people outside the team.",
    "links": ["https://example.test/builds/14"],
}


class Requests:
    def __init__(self):
        self.rows = [
            request(1, "approve_message", "The note to the testers about build 14", {"destination": "#Product", "draft": "Build 14 is ready. Please try **signing in** and tell us what you see: [the steps](https://example.test/steps)."}, 12, context=WHY),
            request(2, "test", "Check the new sign-in screen on a small phone", {"steps": ["Open the app", "Turn the phone sideways"], "expected": "Nothing is cut off."}, 55),
            request(3, "decide", "Which empty state for the list", {"question": "What should an empty list say?", "options": [
                {"label": "Only a line", "consequence": "Ships today.", "recommended": True},
                {"label": "A drawing and a button", "consequence": "A day more, and somebody has to draw it.", "recommended": False}]}, 190),
            request(4, "run", "Clear the old test builds", {"where": "The build box", "command": "rm -r /work/builds/old-*", "expected": "Frees about 4 GB.", "undo": "They can be built again."}, 1500),
            request(5, "obtain", "An icon for the empty state", {"what": "A 24px outline icon", "from": "Design"}, 4000, of=LUIS),
            request(6, "test", "The dark theme of My work", {"steps": ["Switch to dark"], "expected": "Readable."}, 9000,
                    status="answered", answer={"works": True}, answeredBy=ANA, answeredAt=ago(8000)),
        ]
        self.lose = False

    def control(self, body, push):
        def changed(kind, row):
            push(f'event: request:{kind}\ndata: {{"code": "{row["code"]}"}}\n\n')

        if body.get("redoDraft"):
            row = self.rows[0]
            row["version"] += 1
            row["body"] = dict(row["body"], draft="Build 15 replaces 14. Please try signing in again.")
            changed("updated", row)
        if "loseAnswer" in body:
            self.lose = body["loseAnswer"]
        if body.get("newRequest"):
            self.rows.insert(0, request(7, "obtain", "A second icon", {"what": "An icon for errors", "from": "Design"}, 0))
            changed("created", self.rows[0])

    def get(self, handler, path, query, user):
        if path == "/api/v1/requests":
            status = query.get("status", ["open"])[0]
            scope = query.get("scope", ["mine"])[0]
            me = ANA["id"] if user == "ana" else None
            rows = [dict(r, canAnswer=r["status"] == "open" and r["requestedOf"]["id"] == me) for r in self.rows if user == "ana"]
            rows = [r for r in rows if (r["status"] == "open") == (status == "open") and (scope == "team" or r["requestedOf"]["id"] == me)]
            # As the server: a page only when it is asked for by size.
            handler.ok({"requests": rows, "next": ""} if "limit" in query else rows)
            return True
        found = re.fullmatch(r"/api/v1/requests/(req-\d+)", path)
        row = found and next((r for r in self.rows if r["code"] == found[1]), None)
        if row:
            handler.ok(dict(row, canAnswer=False))
            return True
        return False

    def answer(self, handler, path, body):
        found = re.fullmatch(r"/api/v1/requests/(req-\d+)/answer", path)
        row = found and next((r for r in self.rows if r["code"] == found[1]), None)
        if not row:
            return False
        lost, self.lose = self.lose, False
        if row["status"] == "open":
            row.update(status="answered", answer=body, answeredBy=ANA, answeredAt=ago(0))
            if not lost:
                handler.ok(dict(row, canAnswer=False))
                return True
        handler.refuse(409, "request-not-open", "The request is no longer open")
        return True
