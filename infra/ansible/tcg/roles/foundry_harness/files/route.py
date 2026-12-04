#!/usr/bin/env python3
"""The one consumer of cac events on this host: routes each event to the owner of its front.

Reads the JSON lines of `cac-mcp listen follow --consumer <prefix>-router` from stdin. The owner table is
<root>/shared/reparto.yml:

    default: attention
    routes:
      <space or project id, name, or basecamp group, lowercase>: <prefix>-<user>

An event is claimed by its id (mkdir is atomic), so a redelivery is skipped. A claimed event goes to its owner's
inbox (shared/inbox/<owner>.jsonl); one nobody owns, and every cac:gap, goes to shared/inbox/attention.jsonl,
which the outbox flush turns into a «Por atender» notice. The event is acknowledged only after it is placed.

The ack runs the harness's own cac-mcp by its path: the unit's PATH does not carry <opt>/bin, and a bare name
crashed on the first real event and restarted 814 times on the same unacked event (04-12). Without that binary
nothing is claimed.
"""
import json
import os
import subprocess
import sys

ROOT = os.environ.get("SESSION_ROOT") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SHARED = os.environ.get("SESSION_SHARED", ROOT + "/shared")
CONSUMER = os.environ.get("SESSION_ROUTER_CONSUMER", os.path.basename(ROOT) + "-router")
CAC_MCP = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "bin", "cac-mcp")


def load_table(text):
    table = {"default": "attention", "routes": {}}
    section = None
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].rstrip()
        if not line.strip():
            continue
        key, _, value = line.strip().partition(":")
        key, value = key.strip().strip("'\"").lower(), value.strip().strip("'\"")
        if not raw.startswith((" ", "\t")):
            section = key if not value else None
            if value:
                table[key] = value
        elif section == "routes" and value:
            table["routes"][key] = value
    return table


def keys_of(event):
    data = event.get("data") or {}
    project = data.get("project") or {}
    found = [project.get("id"), project.get("name"), project.get("spaceId"), data.get("spaceId"), event.get("project"), data.get("group")]
    return [str(k).lower() for k in found if k]


def owner_of(event, table):
    if event.get("type") == "cac:gap":
        return "attention"
    for key in keys_of(event):
        if key in table["routes"]:
            return table["routes"][key]
    return table["default"]


def place(event, table, shared=None):
    shared = shared or SHARED
    event_id = str(event.get("id") or event.get("seq"))
    if "/" in event_id or event_id.startswith("."):
        raise ValueError("unsafe event id")
    owner = owner_of(event, table)
    if "/" in owner or owner.startswith("."):
        raise ValueError("unsafe owner")
    claims = os.path.join(shared, "claims")
    os.makedirs(claims, exist_ok=True)
    try:
        os.mkdir(os.path.join(claims, event_id))
    except FileExistsError:
        return "duplicate", None
    with open(os.path.join(claims, event_id, "owner"), "w") as f:
        f.write(owner + "\n")
    inbox = os.path.join(shared, "inbox")
    os.makedirs(inbox, exist_ok=True)
    with open(os.path.join(inbox, owner + ".jsonl"), "a") as f:
        f.write(json.dumps(event, ensure_ascii=False) + "\n")
    return "placed", owner


def main(stdin=sys.stdin, ack=None):
    if ack is None and not os.access(CAC_MCP, os.X_OK):
        print("route: %s is missing or not executable; no event is claimed" % CAC_MCP, file=sys.stderr)
        return 3
    with open(os.path.join(SHARED, "reparto.yml")) as f:
        table = load_table(f.read())
    ack = ack or (lambda seq: subprocess.run([CAC_MCP, "listen", "ack", "--consumer", CONSUMER, str(seq)], check=True))
    for line in stdin:
        line = line.strip()
        if not line:
            continue
        event = json.loads(line)
        place(event, table)
        if event.get("seq") is not None:
            ack(event["seq"])
    return 0


if __name__ == "__main__":
    sys.exit(main())
