"""Calls for `fake_server.py`: passes for a disposable LiveKit, a call chat and a ring.

    docker run -d --network host livekit/livekit-server --dev --node-ip <this machine's LAN address>
    FAKE_LIVEKIT_URL=ws://10.0.2.2:7880 python3 -I mobile/scripts/fake_server.py

Without `FAKE_LIVEKIT_URL` joining answers like a server with no voice set up.
`FAKE_LIVEKIT_KEY` and `FAKE_LIVEKIT_SECRET` default to those of `--dev`.
`POST /control {"ring": true}` calls whoever is signed in (`{"ring": "s2"}`, from
another channel); `{"said": "text"}` writes in the call chat as someone else;
`{"pass_after": 8}` makes joining take that many seconds.
"""

import base64
import hashlib
import hmac
import json
import os
import time
from datetime import datetime, timedelta, timezone

MESSAGES = [{"id": "m1", "sessionId": "cs1", "authorUserId": "u9", "authorName": "Bob Lane", "body": "Can you hear me?", "createdAt": "2026-12-22T10:00:00Z", "reactions": []}]
PASS_AFTER = {"seconds": 0}
CALLERS = {"s1": ("Product", {"id": "u9", "name": "Bob Lane"}), "s2": ("Operations", {"id": "u8", "name": "Carla Ruiz"})}
MEETINGS = [{"id": "meet1", "orgId": "o1", "spaceId": "s1", "title": "Review with the client", "expiresAt": "2030-01-01T00:00:00Z", "link": "", "occupants": []}]


def token(identity, name, room):
    def part(value):
        return base64.urlsafe_b64encode(json.dumps(value).encode()).rstrip(b"=")

    claims = {"iss": os.environ.get("FAKE_LIVEKIT_KEY", "devkey"), "sub": identity, "name": name, "exp": int(time.time()) + 3600,
              "video": {"roomJoin": True, "room": room, "canPublish": True, "canSubscribe": True}}
    signed = part({"alg": "HS256", "typ": "JWT"}) + b"." + part(claims)
    secret = os.environ.get("FAKE_LIVEKIT_SECRET", "secret").encode()
    return (signed + b"." + base64.urlsafe_b64encode(hmac.new(secret, signed, hashlib.sha256).digest()).rstrip(b"=")).decode()


def post(handler, route, body, person):
    parts = route.strip("/").split("/")[2:]
    if parts[-2:] == ["voice", "token"] and parts[0] in ("task-spaces", "call-invites"):
        url = os.environ.get("FAKE_LIVEKIT_URL")
        if not url:
            handler.refuse(501, "voice-unconfigured", "No voice here")
            return True
        time.sleep(PASS_AFTER["seconds"])
        meeting = parts[0] == "call-invites"
        room = f"{'meet' if meeting else 'voice'}:{parts[1]}"
        data = {"url": url, "token": token(person["id"], person["name"], room), "room": room, "orgId": "o1", "sessionId": "cs1"}
        data |= {"inviteId": parts[1], "title": MEETINGS[0]["title"], "spaceId": "s1"} if meeting else {"spaceName": "Product" if parts[1] == "s1" else "Operations"}
        handler.ok(data)
        return True
    if parts[:1] == ["call-sessions"] and parts[-1] == "messages":
        said(body.get("body", ""), person["id"], person["name"])
        handler.ok({})
        return True
    if "ring" in parts:
        handler.ok({})
        return True
    return False


def get(handler, path, query):
    if path == "/api/v1/call-invites":
        handler.ok(MEETINGS if query.get("orgId") == ["o1"] else [])
    elif path == "/api/v1/chat/voice-presence":
        handler.ok({"s2": [{"identity": "u9", "name": "Bob Lane"}]} if query.get("orgId") == ["o1"] else {})
    elif path == "/api/v1/call-sessions/cs1/messages":
        handler.ok(MESSAGES)
    else:
        return False
    return True


def said(body, author="u9", name="Bob Lane"):
    MESSAGES.append({"id": f"m{len(MESSAGES) + 1}", "sessionId": "cs1", "authorUserId": author, "authorName": name, "body": body,
                     "createdAt": datetime.now(timezone.utc).isoformat(), "reactions": []})


def control(body, streams):
    events = []
    if "pass_after" in body:
        PASS_AFTER["seconds"] = body["pass_after"]
    if body.get("ring"):
        space = body["ring"] if body["ring"] in CALLERS else "s1"
        name, caller = CALLERS[space]
        expires = (datetime.now(timezone.utc) + timedelta(seconds=40)).isoformat()
        events.append(("voice.ring", {"ringId": f"r{time.time()}", "spaceId": space, "orgId": "o1", "spaceName": name, "from": caller, "expiresAt": expires}))
    if body.get("said"):
        said(body["said"])
        events.append(("call:message", {"sessionId": "cs1"}))
    for name, data in events:
        for stream in streams:
            stream.put(f"event: {name}\ndata: {json.dumps(data)}\n\n")
