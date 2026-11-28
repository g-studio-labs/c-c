#!/usr/bin/env python3
"""Avisa en cac cuando un disco de este servidor pasa del umbral.

Lo corre un timer de systemd cada pocos minutos (rol `disk_alert`). El aviso
llega a la campana (y al teléfono) de quien es dueño del token. El token sólo
tiene el scope `notify:me`, que es la única escritura que le deja hacer; leer,
como todo token personal, puede leer lo que su dueño ve. Se repite cada
`DISK_ALERT_REPEAT_HOURS` mientras siga lleno, y vuelve a avisar si baja y
vuelve a subir.

El 28-nov-2026 el disco de gstd se llenó sin que nadie se enterara hasta que
el kubelet desalojó cac-service (command-and-control-580). El umbral (80 %)
queda por debajo del de desalojo del kubelet (~84 % en gstd): el aviso llega
con cac todavía arriba para recibirlo.

  disk_alert.py            # mira y avisa si toca
  disk_alert.py --check    # dice cómo está y si el aviso se puede mandar; no avisa

Con varias organizaciones, el aviso necesita `CAC_ORG_ID` (si no, cac contesta
409 y no llega nada). `--check` se lo pregunta a cac con un ensayo
(`dryRun`), así que lo que dice es lo que haría el aviso de verdad.
"""

import json
import os
import urllib.error
import socket
import sys
import time
import urllib.request

GIB = 1 << 30


def usage(path):
    """(% ocupado, GiB libres, GiB en total), como lo cuenta `df`: lo
    reservado para root no está libre."""
    st = os.statvfs(path)
    total = st.f_blocks * st.f_frsize
    free = st.f_bavail * st.f_frsize
    used = total - st.f_bfree * st.f_frsize
    percent = used * 100 // max(used + free, 1)
    return percent, free / GIB, total / GIB


def state_file(state_dir, path):
    return os.path.join(state_dir, "root" if path == "/" else path.strip("/").replace("/", "_"))


def due(state_dir, path, percent, threshold, repeat_hours, now):
    """¿Toca avisar de `path`? Apunta el aviso o lo borra si ya bajó."""
    marker = state_file(state_dir, path)
    if percent < threshold:
        if os.path.exists(marker):
            os.unlink(marker)
        return False
    try:
        last = os.stat(marker).st_mtime
    except FileNotFoundError:
        last = None
    if last is not None and now - last < repeat_hours * 3600:
        return False
    return True


def mark(state_dir, path, now):
    marker = state_file(state_dir, path)
    with open(marker, "w", encoding="utf-8"):
        pass
    os.utime(marker, (now, now))


def notice(host, path, percent, free, total):
    title = f"El disco de {host} está al {percent} % ({path})"
    body = (
        f"Quedan {free:.0f} GiB libres de {total:.0f}. Por encima del ~85 % el kubelet "
        "empieza a desalojar pods, también cac-service. Qué crece: "
        f"`sudo du -xh --max-depth=2 {path} | sort -h | tail`."
    )
    return title, body


def api(base, token, method, route, body=None):
    """(estado, cuerpo JSON); un 4xx o 5xx también vuelve, no se lanza."""
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base.rstrip("/") + route, data=data, method=method)
    req.add_header("Authorization", f"Bearer {token}")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=20) as res:
            status, raw = res.status, res.read()
    except urllib.error.HTTPError as err:
        status, raw = err.code, err.read()
    try:
        return status, json.loads(raw or b"{}")
    except ValueError:
        return status, {}


def payload(title, body, org, dry_run=False):
    out = {"title": title, "body": body}
    if org:
        out["orgId"] = org
    if dry_run:
        out["dryRun"] = True
    return out


def can_send(base, token, org, host):
    """(se puede, qué decir). Pregunta a cac con un ensayo del aviso."""
    if not token:
        return False, "falta el token (CAC_TOKEN)"
    try:
        status, answer = api(
            base, token, "POST", "/api/v1/notifications/self",
            payload(f"Prueba del aviso de disco de {host}", "", org, dry_run=True),
        )
    except Exception as err:  # noqa: BLE001
        return False, f"cac no contestó: {err}"
    data = answer.get("data")
    if status == 200:
        landed = (data or {}).get("orgId", "")
        if (data or {}).get("sent"):
            # Un backend sin `dryRun` lo manda de verdad: llegó una prueba.
            return True, f"se puede mandar (llegó un aviso de prueba; cae en {landed})"
        return True, f"se puede mandar (cae en la organización {landed})"
    if status == 409:
        orgs = ", ".join(f"{o.get('name') or '?'} = {o.get('id')}" for o in (data or []))
        return False, f"el dueño del token está en varias organizaciones: falta CAC_ORG_ID (disk_alert_org_id): {orgs}"
    if status == 403 and answer.get("error") == "not-a-member":
        return False, f"el dueño del token no está en la organización {org} (CAC_ORG_ID)"
    if status in (401, 403):
        return False, f"cac no acepta el token para avisar ({status} {answer.get('error', '')}): ¿tiene el scope notify:me?"
    return False, f"cac contestó {status} {answer.get('error', '')}"


def main(argv):
    env = os.environ
    base = env.get("CAC_URL", "https://cac.guz-studio.dev")
    token = env.get("CAC_TOKEN", "")
    org = env.get("CAC_ORG_ID", "")
    threshold = int(env.get("DISK_ALERT_PERCENT", "80"))
    repeat = float(env.get("DISK_ALERT_REPEAT_HOURS", "6"))
    paths = env.get("DISK_ALERT_PATHS", "/").split()
    state_dir = env.get("STATE_DIRECTORY", "/var/lib/cac-disk-alert")
    host = socket.gethostname()
    now = time.time()

    if "--check" in argv:
        for path in paths:
            percent, free, total = usage(path)
            print(f"{path}: {percent} % ({free:.0f} GiB libres de {total:.0f}); avisa desde el {threshold} %")
        ok, said = can_send(base, token, org, host)
        print(("aviso: " if ok else "aviso: NO ") + said)
        return 0 if ok else 1

    failed = False
    for path in paths:
        percent, free, total = usage(path)
        if not due(state_dir, path, percent, threshold, repeat, now):
            continue
        title, body = notice(host, path, percent, free, total)
        print(title, flush=True)
        try:
            status, answer = api(base, token, "POST", "/api/v1/notifications/self", payload(title, body, org))
        except Exception as err:  # noqa: BLE001 — se reintenta en la siguiente pasada
            status, answer = 0, {"error": str(err)}
        if status == 200:
            mark(state_dir, path, now)
        else:
            print(f"no pude avisar en cac: {status} {answer.get('error', '')}", file=sys.stderr)
            failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
