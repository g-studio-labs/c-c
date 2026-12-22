"""«Por atender» for the fake server: one open request of each kind and a closed one.

Invented data only. An answer closes its request, as the server does.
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


class Requests:
    def __init__(self):
        self.rows = [
            request(1, "approve_message", "The note to the testers about build 14", {"destination": "#Product", "draft": "Build 14 is ready. Please try **signing in** and tell us what you see."}, 12),
            request(2, "test", "Check the new sign-in screen on a small phone", {"steps": ["Open the app", "Turn the phone sideways"], "expected": "Nothing is cut off."}, 55),
            request(3, "decide", "Which empty state for the list", {"question": "What should an empty list say?", "options": [
                {"label": "Only a line", "consequence": "Ships today.", "recommended": True},
                {"label": "A drawing and a button", "consequence": "A day more, and somebody has to draw it.", "recommended": False}]}, 190),
            request(4, "run", "Clear the old test builds", {"where": "The build box", "command": "rm -r /work/builds/old-*", "expected": "Frees about 4 GB.", "undo": "They can be built again."}, 1500),
            request(5, "obtain", "An icon for the empty state", {"what": "A 24px outline icon", "from": "Design"}, 4000, of=LUIS),
            request(6, "test", "The dark theme of My work", {"steps": ["Switch to dark"], "expected": "Readable."}, 9000,
                    status="answered", answer={"works": True}, answeredBy=ANA, answeredAt=ago(8000)),
        ]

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
        return False

    def answer(self, handler, path, body):
        found = re.fullmatch(r"/api/v1/requests/(req-\d+)/answer", path)
        row = found and next((r for r in self.rows if r["code"] == found[1]), None)
        if not row:
            return False
        row.update(status="answered", answer=body, answeredBy=ANA, answeredAt=ago(0))
        handler.ok(dict(row, canAnswer=False))
        return True
