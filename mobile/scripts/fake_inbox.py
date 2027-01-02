"""The bell for the fake server. Invented data only."""

from fake_requests import ago


def notice(n, kind, title, body, link, minutes, **more):
    return {"id": f"n{n}", "orgId": "o1", "kind": kind, "title": title, "body": body, "link": link, "createdAt": ago(minutes), **more}


class Inbox:
    def __init__(self):
        room = {"groupKey": "space:s1", "groupLabel": "#Product"}
        self.items = [
            notice(1, "chat:mention", "Luis Ortega in #Product", "@Ana Ruiz can you check this before the demo?", "/chat?space=s1", 3, **room),
            notice(2, "chat:message", "Bea Santos in #Product", "A very long address, to see it wrap on a phone screen without pushing anything out.", "/chat?space=s1", 9, **room),
            notice(10, "dm:message", "Luis Ortega wrote to you", "", "/dm?c=g1", 20, groupKey="dm:g1", groupLabel="Lanzamiento de otoño"),
            notice(3, "task:assigned", "Ana, a task is yours", "Write the empty state for the task list", "/tasks?task=t14", 40),
            notice(4, "agent:notice", "Release bot needs you", "Which empty state for the list", "/requests?open=req-3", 90, via="mcp"),
            notice(5, "backup:failed", "A backup failed", "staging-db did not finish last night.", "/servers/demo", 600),
            notice(7, "basecamp:mention", "Carla Mora mentioned you in Basecamp", "**Done** on our side, the four steps are in [the thread](https://3.basecamp.com/1/buckets/2/todos/3).", "https://3.basecamp.com/1/buckets/2/todos/3", 480),
            notice(8, "chat:message", "Bea Santos in #Design", "Old one", "/chat?space=s2", 1600, readAt=ago(1500), groupKey="space:s2", groupLabel="#Design"),
            notice(9, "chat:message", "Bea Santos in #Design", "**Today's note** is missing one", "/chat?space=s2", 1550, readAt=ago(1500), groupKey="space:s2", groupLabel="#Design"),
            notice(6, "task:comment", "Luis commented", "Looks good to me.", "/tasks?task=t14", 1500, readAt=ago(1400)),
        ]

    def unread(self):
        return sum(1 for item in self.items if not item.get("readAt"))

    def get(self, handler, path, query, mode):
        if path != "/api/v1/notifications/":
            return False
        items = [] if mode == "empty" else self.items
        groups = [{"key": "space:s1", "label": "#Product", "total": 7, "unread": sum(1 for i in items if i.get("groupKey") == "space:s1" and not i.get("readAt"))}] if items else []
        handler.ok({"items": items, "unread": 0 if mode == "empty" else self.unread(), "groups": groups})
        return True

    def post(self, handler, path, body):
        if path not in ("/api/v1/notifications/read", "/api/v1/notifications/read-all"):
            return False
        for item in self.items:
            if path.endswith("read-all") or item["id"] in body.get("ids", []) or (body.get("group") and item.get("groupKey") == body["group"]):
                item.setdefault("readAt", ago(0))
        handler.ok(None)
        return True
