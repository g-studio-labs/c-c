#!/usr/bin/env python3
"""Avisa en cac cuando un disco de este servidor pasa del umbral.

Lo corre un timer de systemd cada pocos minutos (rol `disk_alert`). El aviso
llega a la campana (y al teléfono) de quien es dueño del token, que sólo
tiene el scope `notify:me`: no puede hacer nada más en cac. Se repite cada
`DISK_ALERT_REPEAT_HOURS` mientras siga lleno, y vuelve a avisar si baja y
vuelve a subir.

El 28-nov-2026 el disco de gstd se llenó sin que nadie se enterara hasta que
el kubelet desalojó cac-service (command-and-control-580). El umbral (80 %)
queda por debajo del de desalojo del kubelet (~84 % en gstd): el aviso llega
con cac todavía arriba para recibirlo.

  disk_alert.py            # mira y avisa si toca
  disk_alert.py --check    # sólo dice cómo está y si el token entra; no avisa
"""

import json
import os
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
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base.rstrip("/") + route, data=data, method=method)
    req.add_header("Authorization", f"Bearer {token}")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(req, timeout=20) as res:
        return res.status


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
        try:
            ok = bool(token) and api(base, token, "GET", "/api/v1/auth/me") == 200
        except Exception as err:  # noqa: BLE001
            print(f"cac contestó: {err}")
            ok = False
        print("token: " + ("entra" if ok else "NO entra"))
        return 0 if ok else 1

    failed = False
    for path in paths:
        percent, free, total = usage(path)
        if not due(state_dir, path, percent, threshold, repeat, now):
            continue
        title, body = notice(host, path, percent, free, total)
        print(title, flush=True)
        payload = {"title": title, "body": body}
        if org:
            payload["orgId"] = org
        try:
            api(base, token, "POST", "/api/v1/notifications/self", payload)
            mark(state_dir, path, now)
        except Exception as err:  # noqa: BLE001 — se reintenta en la siguiente pasada
            print(f"no pude avisar en cac: {err}", file=sys.stderr)
            failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
