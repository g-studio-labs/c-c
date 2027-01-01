"""Channels and direct messages of the pretend backend (`fake_server.py`). Invented data only.

Organization `o1` has a general room, two channels and two directs; `s1` has
enough history to page through, with pictures, files, reactions, replies, a
system line, an agent's line and a withdrawn one.

Two private groups sit among the directs: `g1`, which Ana owns (she may take
others out) and `g2`, which Luis owns. `g1` has a picture and a file from before
Ana came in, which answer 404.

Organization `o2` has a channel (`s3`), a direct with Nora (`c3`), a group of its
own (`g3`) and its own people: only Bea is in both. A group with somebody from
outside its organization is refused.

`POST /control` also takes: `outOfGroup` ("g1"): Ana is taken out now; `backInGroup` ("g1"): Luis adds her again; `say` ({"space": "s1"} or {"dm": "c1"}, a group too, plus
`body`): someone else writes now; `failSends`: that many writes answer 500;
`loseSends`: that many writes are kept but the answer never arrives;
`holdSends`: seconds a write takes, those of `failSends` too.
"""

import json
import re
import struct
import time
import zlib
from datetime import datetime, timedelta, timezone

from fake_tasks import HARBOR_PEOPLE, PEOPLE, people_of

PAGE = 50
ME = {"ana": "u1", "bob": "u3"}
# The core only reads a mention of a real id: 36 characters.
LUIS = "7d1f4c2a-1111-4222-8333-000000000004"
EVERYBODY = {person["id"]: person for person in PEOPLE + HARBOR_PEOPLE}.values()
NAMES = {person["id"]: person.get("name") or person["username"] for person in EVERYBODY}
# Everybody the search offers, so that any of them can be in a group.
TEAM = [{"name": "", **person, "online": person["id"] == LUIS} for person in EVERYBODY]
GENERAL = {"id": "s0", "orgId": "o1", "name": "General", "color": "", "kind": "general", "folders": [], "lists": [], "people": []}


def ago(minutes):
    return (datetime.now(timezone.utc) - timedelta(minutes=minutes)).strftime("%Y-%m-%dT%H:%M:%S.%fZ")


def png(width, height, top, bottom):
    """A two tone picture, so there is something to look at without shipping a file."""
    rows = b"".join(b"\x00" + bytes(top if y < height // 2 else bottom) * width for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def pdf(title):
    """A one-page PDF a viewer can really open."""
    text = f"BT /F1 24 Tf 72 720 Td ({title.replace('(', '').replace(')', '')}) Tj ET".encode()
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(text), text),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    out, offsets = b"%PDF-1.4\n", []
    for n, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (n, body)
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1) + b"".join(b"%010d 00000 n \n" % o for o in offsets)
    return out + b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, xref)


NOBODY = "00000000-0000-0000-0000-000000000000"


def member(user_id, owner, minutes):
    person = next(p for p in TEAM if p["id"] == user_id)
    return {"userId": user_id, "username": person["username"], "name": person["name"], "addedById": LUIS, "joinedAt": ago(minutes), "owner": owner}


def groups():
    return {
        "g1": {"org": "o1", "name": "Lanzamiento de otoño", "members": [member("u1", True, 3000), member(LUIS, False, 3000), member("u5", False, 2000)]},
        "g2": {"org": "o1", "name": "Comida del viernes", "members": [member(LUIS, True, 900), member("u1", False, 900), member("u6", False, 900)]},
        "g3": {"org": "o2", "name": "Mudanza del estudio", "members": [member("u1", True, 700), member("u11", False, 700), member("u5", False, 700)]},
    }


def line(mid, author, minutes, action, people=(), **more):
    """What cac says in a group."""
    event = {"action": action, "people": [{"id": p, "name": NAMES[p]} for p in people], **more}
    return message(mid, author, minutes, "", kind="system", event=event)


FILES = {
    "a1": ("layout.png", "image/png", png(640, 360, (32, 120, 200), (230, 230, 235))),
    "a2": ("release-notes.pdf", "application/pdf", pdf("Release notes (invented)")),
}


def raw_path(where, attachment):
    base = f"/api/v1/task-spaces/{where}/chat" if where.startswith("s") else f"/api/v1/dm/{where}"
    return f"{base}/attachments/{attachment}/raw"


def message(mid, author, minutes, body, **more):
    at = ago(minutes)
    return {"id": mid, "authorUserId": author, "authorName": NAMES.get(author, ""), "body": body, "createdAt": at, "updatedAt": at, "reactions": [], "kind": "user", **more}


def history():
    product = [
        message(f"p{n}", (LUIS, "u5", "u1")[n % 3], 4000 - n * 20, f"Older note {n} about the launch plan.")
        for n in range(1, 71)
    ]
    product += [
        message("m1", LUIS, 1700, "Morning. The new sign-in screen is up for review."),
        message("m2", LUIS, 1699, "Two things still open:\n\n- the **empty state**\n- contrast on the dark theme\n\nSee [the task](/tasks?task=t14) before lunch."),
        message("m3", "u1", 1680, "I take the contrast. Luis, is the `outline` token final?", updatedAt=ago(1675)),
        message("m4", "u5", 200, f"This is how it looks on the small phone\n\n![layout.png]({raw_path('s1', 'a1')})",
                reactions=[{"emoji": "👍", "count": 2, "mine": False, "names": ["Luis Ortega", "Marco Díaz"]}, {"emoji": "🎉", "count": 1, "mine": True, "names": ["Ana Ruiz"]}]),
        message("m5", "u5", 198, f"[release-notes.pdf]({raw_path('s1', 'a2')})"),
        message("m6", "u1", 190, "Looks right. The button could use more air.", replyTo={"id": "m4", "authorName": "Bea Santos", "body": "This is how it looks on the small phone"}),
        message("m7", "u1", 180, "Recording of yesterday's call is ready.", kind="system"),
        message("m8", LUIS, 120, "Build 14 is on the testers' phones.", via="mcp", agent={"name": "release-bot"}),
        message("m9", "u6", 90, "", withdrawnAt=ago(80)),
        message("m10", LUIS, 30, "[@Ana Ruiz](cac:user/u1) can you check this before the demo?"),
        message("m11", "u5", 12, "```sh\n./gradlew :app:assembleDebug --no-daemon --stacktrace --info\n```"),
        message("m12", "u5", 4, "A very long address, to see it wrap: https://example.test/builds/2026/12/22/android/app-debug-universal-signed.apk"),
    ]
    return {
        "s0": [message("g1", "u6", 2900, "Welcome to the general room. Announcements go here.")],
        "s1": product,
        "s2": [message("o1m", LUIS, 60 * 26, "The certificate renews tonight."), message("o2m", "u1", 60 * 25, "Thanks, I will watch it.")],
        "c1": [
            message("d1", LUIS, 300, "Got a minute to look at the invite flow?"),
            message("d2", "u1", 290, "Yes, after the stand-up."),
            message("d3", LUIS, 9, "Sending you the screen in a moment."),
        ],
        "g1": [
            line("s1a", "u1", 3000, "created", name="Lanzamiento de otoño"),
            message("h1", LUIS, 2500, "The dates stay between us until Monday."),
            line("s1b", "u1", 2000, "added", ["u5"]),
            message("h2", "u5", 150, f"![portada.png]({raw_path('g1', 'gone')})\n\n[presupuesto.pdf]({raw_path('g1', 'gone2')})"),
            message("h3", "u1", 100, "I cannot open them, can you send them again?"),
            message("h4", LUIS, 20, "Uploading them now."),
        ],
        "g2": [
            line("s2a", LUIS, 900, "created", name="Comida"),
            line("s2b", LUIS, 899, "renamed", name="Comida del viernes", previousName="Comida"),
            message("h5", "u6", 400, "I can only after two."),
        ],
        "c2": [message("d4", "u1", 60 * 50, "Can you share the icon file?"), message("d5", "u5", 60 * 49, "Done, it is in the channel.")],
        "s3": [message("b1", "u12", 500, "The new palette is in the shared folder.")],
        "c3": [message("d6", "u11", 260, "Can you come to the harbor on Thursday?")],
        "g3": [line("s3a", "u1", 700, "created", name="Mudanza del estudio"), message("h6", "u11", 240, "The van is booked for the 20th.")],
    }


class Comms:
    def __init__(self):
        self.messages = history()
        self.groups = groups()
        self.unread = {"g1": 1, "g2": 0, "s1": 3, "s0": 0, "s2": 0, "c1": 1, "c2": 0, "s3": 0, "c3": 0, "g3": 0}
        self.other_read = {"c1": ago(200), "c2": ago(10), "c3": ago(10)}
        self.following = ["s0", "s1", "s2", "s3"]
        self.minted = 0
        self.fail_sends = 0
        self.lose_sends = 0
        self.hold_sends = 0

    # Reading

    def directs(self, user, with_groups=False):
        rows = []
        for conversation, other, org in (("c1", LUIS, "o1"), ("c2", "u5", "o1"), ("c3", "u11", "o2")):
            last = self.messages[conversation][-1]
            person = next(p for p in TEAM if p["id"] == other)
            rows.append({
                "conversationId": conversation, "orgId": org, "userId": other, "username": person["username"], "name": person["name"],
                "unread": self.unread[conversation], "lastMessageAt": last["createdAt"], "lastBody": last["body"], "lastAuthorId": last["authorUserId"],
                "otherReadAt": self.other_read[conversation], **({"lastSeenAt": ago(1)} if person.get("online") else {"lastSeenAt": ago(60 * 5)}),
            })
        if with_groups:
            rows += [self.group_row(gid) for gid in self.groups if self.in_group(gid, ME[user])]
        return sorted(rows, key=lambda row: row["lastMessageAt"], reverse=True) if user == "ana" else []

    def group_row(self, gid):
        said = [m for m in self.messages[gid] if m["kind"] == "user" and not m.get("withdrawnAt")]
        last = said[-1] if said else {"body": "", "authorUserId": "", "authorName": ""}
        return {
            "conversationId": gid, "orgId": self.groups[gid]["org"], "kind": "group", "name": self.groups[gid]["name"], "userId": "", "username": "",
            "memberCount": len(self.groups[gid]["members"]), "unread": self.unread.get(gid, 0), "lastMessageAt": self.messages[gid][-1]["createdAt"],
            "lastBody": last["body"], "lastAuthorId": last["authorUserId"], "lastAuthorName": last["authorName"],
        }

    def in_group(self, gid, user_id):
        return any(m["userId"] == user_id for m in self.groups.get(gid, {}).get("members", []))

    def group_info(self, gid):
        group = self.groups[gid]
        return {"conversationId": gid, "orgId": group["org"], "kind": "group", "name": group["name"], "createdAt": group["members"][0]["joinedAt"], "members": group["members"]}

    def get(self, handler, path, query, user):
        """Answers the request if it is one of these; `False` otherwise."""
        if path == "/api/v1/chat/unread":
            handler.ok([{"spaceId": s, "count": n} for s, n in self.unread.items() if s.startswith("s") and n and user == "ana"])
        elif path == "/api/v1/chat/latest":
            rows = []
            for space in ("s0", "s1", "s2", "s3"):
                said = [m for m in self.messages[space] if not m.get("withdrawnAt")]
                if said and user == "ana":
                    last = said[-1]
                    rows.append({"spaceId": space, "authorUserId": last["authorUserId"], "authorName": last["authorName"], "kind": last["kind"], "body": last["body"][:120], "createdAt": last["createdAt"]})
            handler.ok(rows)
        elif path == "/api/v1/chat/following":
            handler.ok(self.following)
        elif path == "/api/v1/dm/":
            handler.ok(self.directs(user, "groups" in query))
        elif found := re.fullmatch(r"/api/v1/dm/([\w-]+)/members", path):
            if found[1].startswith("c") and user == "ana":
                handler.refuse(400, "not-a-group", "A conversation of two")
            elif found[1] == NOBODY or not self.in_group(found[1], ME.get(user)):
                handler.refuse(404, "not-found", "No such conversation")
            else:
                handler.ok(self.group_info(found[1]))
        elif path == "/api/v1/task-spaces/s1/chat/agents" and user == "ana":
            handler.ok([{"id": "g1", "name": "release-bot", "ownerId": LUIS, "ownerName": "Luis Ortega"}])
        elif found := re.fullmatch(r"/api/v1/(?:task-spaces/(\w+)/chat|dm/(\w+)/messages)", path):
            where = found[1] or found[2]
            if where.startswith("g") and not self.in_group(where, ME.get(user)):
                handler.refuse(404, "not-found", "No such conversation")
                return True
            if user != "ana" or where not in self.messages:
                handler.refuse(403, "forbidden", "Not a member", user)
                return True
            rows = self.messages[where]
            if before := query.get("before", [None])[0]:
                rows = [m for m in rows if m["createdAt"] < before]
            key = "spaceId" if where.startswith("s") else "conversationId"
            handler.ok([{**m, key: where} for m in rows[-PAGE:]])
        elif found := re.fullmatch(r"/api/v1/(?:task-spaces/\w+/chat|dm/\w+)/attachments/(\w+)/raw", path):
            if found[1] not in FILES:
                handler.refuse(404, "not-found", "No such file")
                return True
            name, mime, data = FILES[found[1]]
            handler.raw(200, mime, data, name)
        else:
            return False
        return True

    # Writing

    @staticmethod
    def handles(path):
        return bool(re.match(r"/api/v1/(task-spaces/\w+/chat|dm/|chat/)", path))

    def write(self, handler, method, path, user, state):
        raw = handler.rfile.read(int(handler.headers.get("Content-Length") or 0))
        attachments = re.fullmatch(r"/api/v1/(?:task-spaces/(\w+)/chat|dm/(\w+))/attachments", path)
        body = {} if attachments or not raw else json.loads(raw)
        if method == "POST" and path == "/api/v1/dm/open":
            conversation = {LUIS: "c1", "u5": "c2", "u11": "c3"}.get(body.get("userId"))
            if not conversation:
                conversation = f"c{body.get('userId')}"
                self.messages.setdefault(conversation, [])
            return handler.ok({"id": conversation})
        if found := re.fullmatch(r"/api/v1/(?:task-spaces/(\w+)/chat|dm/(\w+))/read", path):
            self.unread[found[1] or found[2]] = 0
            return handler.ok({})
        if found := re.fullmatch(r"/api/v1/task-spaces/(\w+)/chat/follow", path):
            self.following = [s for s in self.following if s != found[1]] + ([found[1]] if method == "POST" else [])
            return handler.ok({})
        if self.hold_sends:
            time.sleep(self.hold_sends)
        if self.fail_sends:
            self.fail_sends -= 1
            return handler.refuse(500, "internal", "The fake is failing this write")
        if self.write_group(handler, method, path, user, body, state["push"]):
            return
        if (target := re.match(r"/api/v1/dm/(g\w+)/", path)) and not self.in_group(target[1], ME[user]):
            return handler.refuse(404, "not-found", "No such conversation")
        if attachments:
            where = attachments[1] or attachments[2]
            return handler.ok(self.keep_file(handler, where, raw))
        if found := re.fullmatch(r"/api/v1/(?:task-spaces/(\w+)/chat|dm/(\w+)/messages)(?:/(\w+)(/reactions)?)?", path):
            where, mid, reacting = found[1] or found[2], found[3], found[4]
            rows = self.messages.setdefault(where, [])
            if method == "POST" and not mid:
                self.minted += 1
                sent = message(f"n{self.minted}", ME[user], 0, body["body"])
                if reply := next((m for m in rows if m["id"] == body.get("replyToId")), None):
                    sent["replyTo"] = {"id": reply["id"], "authorName": reply["authorName"], "body": reply["body"][:120]}
                    # As the server does: a quote of an agent's line is signed by it.
                    if "agent" in reply:
                        sent["replyTo"]["agent"] = reply["agent"]
                rows.append(sent)
                state["push"](self.event(where, sent))
                if self.lose_sends:
                    self.lose_sends -= 1
                    handler.close_connection = True
                    return handler.say(0, "kept, answer lost")
                return handler.ok(sent)
            held = next((m for m in rows if m["id"] == mid), None)
            if not held:
                return handler.refuse(404, "not-found", "No such message")
            if reacting:
                self.react(held, body["emoji"], body["on"], NAMES[ME[user]])
            elif held["authorUserId"] != ME[user]:
                return handler.refuse(403, "not-yours", "Not yours")
            elif method == "PATCH":
                held["body"], held["updatedAt"] = body["body"], ago(0)
            elif method == "DELETE":
                held["body"], held["withdrawnAt"] = "", ago(0)
            state["push"](self.event(where, held, edited=True, reaction=bool(reacting)))
            return handler.ok(held)
        handler.refuse(404, "not-found", "Not served by the fake")

    def write_group(self, handler, method, path, user, body, push):
        """The routes that change who is in a group. `False` if it is not one."""
        me = ME[user]
        if method == "POST" and path == "/api/v1/dm/groups":
            if not {*body["userIds"]} <= {person["id"] for person in people_of(body["orgId"])}:
                handler.refuse(403, "not-colleagues", "You don't share an organization with that person")
                return True
            self.minted += 1
            gid = f"g{self.minted + 10}"
            self.groups[gid] = {"org": body["orgId"], "name": body["name"], "members": [member(me, True, 0)] + [member(p, False, 0) for p in body["userIds"]]}
            self.messages[gid] = []
            self.unread[gid] = 0
            self.say_in_group(gid, me, "created", push, name=body["name"])
            handler.ok(self.group_info(gid))
            return True
        found = re.fullmatch(r"/api/v1/dm/(g\w+)(?:/(members|leave))?(?:/([\w-]+))?", path)
        if not found or (method, found[2]) not in (("PATCH", None), ("POST", "members"), ("DELETE", "members"), ("POST", "leave")):
            return False
        gid, what, other = found.groups()
        if not self.in_group(gid, me):
            handler.refuse(404, "not-found", "No such conversation")
            return True
        group = self.groups[gid]
        if method == "PATCH":
            before, group["name"] = group["name"], body["name"]
            self.say_in_group(gid, me, "renamed", push, name=body["name"], previousName=before)
        elif what == "leave":
            self.say_in_group(gid, me, "left", push)
            self.take_out(gid, me, push)
            handler.ok(None)
            return True
        elif method == "POST":
            new = [p for p in body["userIds"] if not self.in_group(gid, p)]
            group["members"] += [member(p, False, 0) for p in new]
            self.say_in_group(gid, me, "added", push, new)
        elif not next(m for m in group["members"] if m["userId"] == me)["owner"]:
            handler.refuse(403, "not-the-group-owner", "Only the owner")
            return True
        elif not self.in_group(gid, other):
            handler.refuse(404, "member-not-found", "Not in the group")
            return True
        else:
            self.say_in_group(gid, me, "removed", push, [other])
            self.take_out(gid, other, push)
        handler.ok(self.group_info(gid))
        return True

    def say_in_group(self, gid, author, action, push, people=(), **more):
        self.minted += 1
        sent = line(f"e{self.minted}", author, 0, action, people, **more)
        self.messages[gid].append(sent)
        push(f"event: dm-group:changed\ndata: {json.dumps({'conversationId': gid, 'messageId': sent['id'], 'actorId': author, 'action': action})}\n\n")

    def take_out(self, gid, user_id, push):
        group = self.groups[gid]
        group["members"] = [m for m in group["members"] if m["userId"] != user_id]
        # The oldest one left owns it.
        if group["members"] and not any(m["owner"] for m in group["members"]):
            group["members"][0]["owner"] = True
        if user_id == "u1":
            push(f"event: dm-group:removed\ndata: {json.dumps({'conversationId': gid})}\n\n")

    def keep_file(self, handler, where, raw):
        boundary = handler.headers["Content-Type"].split("boundary=")[1].encode()
        part = raw.split(b"--" + boundary)[1]
        head, _, data = part.partition(b"\r\n\r\n")
        name = re.search(rb'filename="([^"]*)"', head)[1].decode()
        mime = (re.search(rb"Content-Type: ([^\r\n]+)", head) or [None, b"application/octet-stream"])[1].decode()
        self.minted += 1
        attachment = f"up{self.minted}"
        FILES[attachment] = (name, mime, data[:-2])
        return {"id": attachment, "createdAt": ago(0), "updatedAt": ago(0), "url": raw_path(where, attachment), "fileName": name, "contentType": mime, "bytes": len(data) - 2}

    @staticmethod
    def react(held, emoji, on, name):
        rows = {r["emoji"]: r for r in held["reactions"]}
        row = rows.get(emoji) or {"emoji": emoji, "count": 0, "mine": False, "names": []}
        if on and not row["mine"]:
            row.update(count=row["count"] + 1, mine=True, names=row["names"] + [name])
        elif not on and row["mine"]:
            row.update(count=row["count"] - 1, mine=False, names=[n for n in row["names"] if n != name])
        rows[emoji] = row
        held["reactions"] = [r for r in rows.values() if r["count"]]

    def event(self, where, sent, edited=False, reaction=False):
        kind = ("chat:" if where.startswith("s") else "dm-group:" if where.startswith("g") else "dm:") + ("reaction" if reaction else "message")
        key = "spaceId" if where.startswith("s") else "conversationId"
        data = {key: where, "messageId": sent["id"], "actorId": sent["authorUserId"], "authorName": sent["authorName"], "edited": edited}
        if where.startswith("s"):
            data |= {"preview": sent["body"][:120], "kind": sent["kind"], "spaceName": where, "mentions": None}
        return f"event: {kind}\ndata: {json.dumps(data)}\n\n"

    def control(self, body, push):
        self.fail_sends = body.get("failSends", self.fail_sends)
        self.lose_sends = body.get("loseSends", self.lose_sends)
        self.hold_sends = body.get("holdSends", self.hold_sends)
        if gid := body.get("outOfGroup"):
            self.take_out(gid, "u1", push)
        if gid := body.get("backInGroup"):
            self.groups[gid]["members"].append(member("u1", False, 0))
            self.say_in_group(gid, LUIS, "added", push, ["u1"])
        if say := body.get("say"):
            where = say.get("space") or say["dm"]
            self.minted += 1
            author = say.get("author") or (LUIS if where != "c2" else "u5")
            sent = message(f"x{self.minted}", author, 0, say.get("body", "Something new just arrived."))
            self.messages.setdefault(where, []).append(sent)
            self.unread[where] = self.unread.get(where, 0) + 1
            push(self.event(where, sent))
