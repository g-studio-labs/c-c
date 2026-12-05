#!/usr/bin/env python3
"""Turns what the sessions cannot decide into a cac notice (Por atender), then forgets it.

Reads SESSION_OUTBOX/*.json (a permission prompt denied by guard.py) and shared/inbox/attention.jsonl (events nobody
owns, cac:gap) and posts each to POST /api/v1/notifications/self with CAC_NOTIFY_TOKEN. A file is deleted, and the
attention line counted, only after cac accepted the notice, so a cac outage loses nothing.

It also publishes the apply user's records (shared/prod-apply/results/*.json, one per production job, written by
apply_queue.py): a comment on the job's cac task and a notice, each retried on its own until cac accepts it. Which
ones went out is kept in shared/inbox/results.published.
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
    if row.get("kind") == "unit-failed":
        unit = row.get("unit", "?")
        look = "Para ver por qué: `journalctl --user -u %s` como ese usuario." % unit
        if not row.get("stopped"):
            return ("Falló una corrida de una unidad del servidor: %s" % unit,
                    "Una corrida terminó con error (usuario %s); su timer la lanza otra vez. %s" % (row.get("user", "?"), look))
        retry = " Se vuelve a intentar sola en 30 min." if row.get("retry") else ""
        return ("Una unidad del servidor se detuvo: %s" % unit,
                "systemd la paró tras fallar varias veces seguidas (usuario %s).%s %s "
                "Para arrancarla ya: `systemctl --user reset-failed %s && systemctl --user start %s`." % (row.get("user", "?"), retry, look, unit, unit))
    data = row.get("data") or {}
    return ("Un aviso de cac no tiene dueño en el reparto: %s" % row.get("type", "evento"),
            "Evento %s (%s). Añade su frente a reparto.yml o atiéndelo." % (row.get("id", "?"), json.dumps(data)[:200]))


STATUS = {"ok": "aplicado", "failed": "falló", "refused": "rechazado antes de correr"}
ENSAYO = {"dynamic": "ensayo completo en una base desechable", "static-only": "solo revisión estática (el paquete no trae migraciones para ensayar)",
          "restore": "restauración", "restore-auto": "restauración de las filas respaldadas por el corredor", "not-sql": "función Edge"}


def result_comment(rec):
    """The cac comment for one production job, in Spanish, with how to undo it."""
    what = "función `%s`" % rec.get("function") if rec.get("kind") == "fn" else "base de datos del proyecto `%s`" % rec.get("ref", "?")
    stamp = rec.get("auto_backup") or ""
    lines = ["**Cambio en producción** · %s %s: **%s**" % (rec.get("kind", "?"), rec.get("mode", "?"), STATUS.get(rec.get("status"), rec.get("status", "?"))),
             "- Dónde: %s" % what,
             "- Cuándo: %s (UTC)" % rec.get("at", "?"),
             "- Cómo se revisó: %s" % ENSAYO.get(rec.get("ensayo"), rec.get("ensayo") or "sin ensayo"),
             "- Trabajo en la cola: `%s`" % rec.get("job", "?")]
    if rec.get("kind") == "sql" and rec.get("mode") == "apply":
        lines.append("- Respaldo automático del corredor: tablas `dwit_backup.auto_%s_*`" % stamp if stamp else "- Respaldo automático del corredor: ninguno")
        lines.append("- Cómo se deshace: un trabajo `restore` (esquema y funciones, con el `restore.sql` del paquete)" +
                     (" y uno `restore-auto` con sello `%s` (devuelve las filas respaldadas; guarda antes las que reemplaza)." % stamp if stamp else "."))
    elif rec.get("kind") == "fn":
        lines.append("- Cómo se deshace: un trabajo de la misma función con modo `restore` (la versión anterior queda en `prod-apply/backups`).")
    if rec.get("reason"):
        lines.append("- Motivo: %s" % rec["reason"])
    return "\n".join(lines)


def result_notice(rec):
    return ("Producción · %s: %s %s %s" % (rec.get("task") or "sin tarea", rec.get("kind", "?"), rec.get("mode", "?"), STATUS.get(rec.get("status"), "?")),
            result_comment(rec))


def post_comment(base, token, task, body):
    """The comment endpoint is a template so it can follow cac's API: CAC_COMMENT_PATH with {task}."""
    path = os.environ.get("CAC_COMMENT_PATH", "/api/v1/tasks/{task}/comments").format(task=task)
    req = urllib.request.Request(base.rstrip("/") + path, data=json.dumps({"body": body, "visibility": "internal"}).encode(), method="POST",
                                 headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=20) as res:
            return 200 <= res.status < 300
    except (urllib.error.URLError, OSError):
        return False


def publish_results(results, published, comment, notice_to_cac):
    """Comment and notice for every record not yet out; each is marked only after cac accepted it. Returns how many
    pieces went out."""
    if not os.path.isdir(results):
        return 0
    done = {}
    if os.path.exists(published):
        try:
            with open(published) as f:
                done = json.load(f)
        except ValueError:
            done = {}
    sent = 0
    for name in sorted(os.listdir(results)):
        if not name.endswith(".json"):
            continue
        try:
            with open(os.path.join(results, name)) as f:
                rec = json.load(f)
        except ValueError:
            continue
        mark = done.setdefault(name, {})
        for piece, send in (("comment", lambda: bool(rec.get("task")) and comment(rec["task"], result_comment(rec))),
                            ("notice", lambda: notice_to_cac(*result_notice(rec)))):
            if mark.get(piece):
                continue
            if not send():
                if piece == "comment" and not rec.get("task"):
                    continue
                break
            mark[piece] = True
            sent += 1
            os.makedirs(os.path.dirname(published), exist_ok=True)
            with open(published, "w") as f:
                json.dump(done, f)
    return sent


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
        for name in sorted(n for n in os.listdir(outbox) if n.endswith(".json")):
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
    send = lambda title, body: post(base, token, title, body, org)  # noqa: E731
    flush(os.environ.get("SESSION_OUTBOX", SHARED + "/outbox"), SHARED, send)
    publish_results(os.environ.get("SESSION_APPLY_RESULTS", SHARED + "/prod-apply/results"), SHARED + "/inbox/results.published",
                    lambda task, body: post_comment(base, os.environ.get("CAC_TOKEN") or token, task, body), send)
    return 0


if __name__ == "__main__":
    sys.exit(main())
