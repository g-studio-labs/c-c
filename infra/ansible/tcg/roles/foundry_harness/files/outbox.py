#!/usr/bin/env python3
"""Turns what the sessions cannot decide into a cac notice (Por atender), then forgets it.

Reads SESSION_OUTBOX/*.json (a permission prompt denied by guard.py) and shared/inbox/attention.jsonl (events nobody
owns, cac:gap) and posts each to POST /api/v1/notifications/self with CAC_NOTIFY_TOKEN. A file is deleted, and the
attention line counted, only after cac accepted the notice, so a cac outage loses nothing.
"""
import json
import os
import sys
import urllib.error
import urllib.request

ROOT = os.environ.get("SESSION_ROOT") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SHARED = os.environ.get("SESSION_SHARED", ROOT + "/shared")


def notice(row):
    if row.get("kind") == "permission-prompt":
        tool = row.get("tool", "?")
        return ("Una sesión de %s pidió permiso para %s y no se le dio" % (row.get("user", "?"), tool),
                "Nadie contesta avisos de permiso en el servidor, así que se negó. Pedido: `%s`. Si hace falta, ajusta el perfil del rol." % row.get("detail", ""))
    data = row.get("data") or {}
    return ("Un aviso de cac no tiene dueño en el reparto: %s" % row.get("type", "evento"),
            "Evento %s (%s). Añade su frente a reparto.yml o atiéndelo." % (row.get("id", "?"), json.dumps(data)[:200]))


def post(base, token, title, body, org=""):
    payload = {"title": title, "body": body}
    if org:
        payload["orgId"] = org
    req = urllib.request.Request(base.rstrip("/") + "/api/v1/notifications/self", data=json.dumps(payload).encode(), method="POST",
                                 headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=20) as res:
            return 200 <= res.status < 300
    except (urllib.error.URLError, OSError):
        return False


def flush(outbox, shared, send):
    sent = 0
    if os.path.isdir(outbox):
        for name in sorted(os.listdir(outbox)):
            path = os.path.join(outbox, name)
            with open(path) as f:
                row = json.load(f)
            if not send(*notice(row)):
                return sent
            os.remove(path)
            sent += 1
    attention = os.path.join(shared, "inbox", "attention.jsonl")
    marker = attention + ".sent"
    if os.path.exists(attention):
        done = 0
        if os.path.exists(marker):
            with open(marker) as f:
                done = int(f.read() or 0)
        with open(attention) as f:
            lines = f.read().splitlines()
        for line in lines[done:]:
            if not send(*notice(json.loads(line))):
                break
            done += 1
            sent += 1
            with open(marker, "w") as f:
                f.write(str(done))
    return sent


def main():
    token = os.environ.get("CAC_NOTIFY_TOKEN", "")
    if not token:
        print("CAC_NOTIFY_TOKEN missing", file=sys.stderr)
        return 1
    base, org = os.environ.get("CAC_URL", "https://cac.guz-studio.dev"), os.environ.get("CAC_ORG_ID", "")
    flush(os.environ.get("SESSION_OUTBOX", SHARED + "/outbox"), SHARED,
          lambda title, body: post(base, token, title, body, org))
    return 0


if __name__ == "__main__":
    sys.exit(main())
