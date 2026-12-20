#!/usr/bin/env python3
"""La línea base de los pedidos (command-and-control-605, fase 0).

Sólo lee. Trae los pedidos de la API con `cursor`, les supone una acción y una
superficie con una heurística (tipo, destino y palabras del resumen y el
cuerpo) y los clasifica con el mismo catálogo que el backend
(`backend/internal/core/domain/testdata/authority_seed.json`) y con la misma
regla: gana la peor dimensión, una regla fija no la baja otra más concreta, y
sin regla es clase 4.

La salida son conteos y códigos `req-…`: ni resúmenes ni cuerpos, que pueden
traer datos de clientes.

    CAC_URL=https://cac.guz-studio.dev CAC_TOKEN=… \\
      scripts/request_class_baseline.py --since 2026-11-15 --until 2026-11-29
"""

from __future__ import annotations

import argparse
import collections
import datetime as dt
import json
import os
import pathlib
import sys
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
CATALOG = ROOT / "backend/internal/core/domain/testdata/authority_seed.json"

ACT_ALONE, ACT_AND_TELL, ASK_OWNER, HUMAN = 1, 2, 3, 4


def load_catalog(path: pathlib.Path = CATALOG) -> list[dict]:
    return json.loads(path.read_text(encoding="utf-8"))["rules"]


def surface_matches(pattern: str, surface: str) -> bool:
    pattern, surface = pattern.strip().lower(), surface.strip().lower()
    if pattern == "*":
        return True
    if pattern.endswith("*"):
        return surface.startswith(pattern[:-1])
    return pattern == surface


def specificity(pattern: str) -> int:
    pattern = pattern.strip().lower()
    if not pattern.endswith("*"):
        return 1 << 20
    return len(pattern[:-1])


def classify(rules: list[dict], action: str, surface: str, task_floor: int = 0, min_class: int = 0) -> tuple[int, dict | None]:
    """El mismo cálculo que `domain.Classify`. Devuelve la clase y la regla."""
    action = action.strip().lower()
    best, locked_forbidden, locked_floor = None, None, 0
    for r in rules:
        if r["action"].lower() != action or not surface_matches(r["surface"], surface):
            continue
        if r.get("locked"):
            locked_floor = max(locked_floor, r["class"])
            if r.get("ownerKind") == "forbidden" and (
                locked_forbidden is None or specificity(r["surface"]) > specificity(locked_forbidden["surface"])
            ):
                locked_forbidden = r
        if best is None:
            best = r
            continue
        s, bs = specificity(r["surface"]), specificity(best["surface"])
        if s > bs or (
            s == bs
            and (
                r["class"] > best["class"]
                or (
                    r["class"] == best["class"]
                    and r.get("ownerKind") == "forbidden"
                    and best.get("ownerKind") != "forbidden"
                )
            )
        ):
            best = r
    if locked_forbidden is not None:
        return max(HUMAN, locked_floor, task_floor, min_class), locked_forbidden
    cls = best["class"] if best else HUMAN
    return max(cls, locked_floor, task_floor, min_class), best


# ─── La heurística ───────────────────────────────────────────────────────────


def _has(text: str, *words: str) -> bool:
    return any(w in text for w in words)


def guess_action(req: dict) -> tuple[str, str]:
    """Qué acción y sobre qué superficie parece un pedido de antes del mapa."""
    kind = req.get("kind", "")
    body = req.get("body") or {}
    text = " ".join(
        str(x) for x in [req.get("summary", ""), *(v for v in body.values() if isinstance(v, str))]
    ).lower()
    dest = f"{body.get('destination', '')} {body.get('destinationUrl', '')}".lower()
    tcg = _has(text + " " + dest, "tcg", "basecamp", "javier", "proteus", "boaty")

    if kind == "approve_message":
        if _has(dest + " " + text, "cliente final", "huésped", "guest", "final client"):
            return "message.client_final", "client:final"
        if _has(dest, "basecamp", "3.basecamp", "tcg") or tcg:
            return "message.tcg", "tcg:basecamp"
        if _has(dest, "client", "cliente") or _has(text, "al cliente", "to client", "to the client"):
            return "message.client", "client:channel"
        return "message.internal", "internal:team"
    if kind == "run":
        if _has(text, "touch id", "contraseña", "password", "sudo", "1password", "op read", "biométric", "login"):
            return "human.step", "internal:workstation"
        if _has(text, "deploy", "despleg", "desplieg", "release"):
            if _has(text + " " + dest, "client", "cliente"):
                return "prod.deploy", "client:repo"
            return "prod.deploy", "tcg:repo" if tcg else "dwit:cac"
        if _has(text, "insert", "update ", "delete", "migraci", "producción", "prod ", "psql"):
            undo = (body.get("undo") or "").strip()
            return ("prod.data_change" if undo else "prod.data_change.irreversible"), "internal:prod:db"
        return "sandbox.run", "internal:sandbox"
    if kind == "obtain":
        if _has(text, "secret", "token", "clave", "credencial", "password", "contraseña", "api key"):
            return "secret.obtain", "internal:secrets"
        if tcg:
            return "question.client", "tcg:basecamp"
        if _has(text + " " + dest, "client", "cliente"):
            return "question.client", "client:channel"
        return "human.step", "internal:workstation"
    if kind == "decide":
        if _has(text, "merge", "fusionar"):
            if tcg:
                return "merge", "tcg:repo"
            if _has(text + " " + dest, "client", "cliente"):
                return "merge", "client:repo"
            return "merge", "dwit:cac"
        if _has(text, "pago", "costo", "precio", "factura", "usd", "mxn"):
            return "money.spend", "internal:billing"
        client_side = _has(text + " " + dest, "client", "cliente")
        if _has(text, "stack"):
            return ("decision.stack", "tcg:basecamp" if tcg else ("client:channel" if client_side else "internal:app"))
        if _has(text, "arquitectura", "architecture"):
            return ("decision.architecture", "tcg:basecamp" if tcg else ("client:channel" if client_side else "internal:app"))
        if _has(text, "infraestructura", "infra ", "terraform", "kubernetes"):
            return ("decision.infra", "tcg:basecamp" if tcg else ("client:channel" if client_side else "internal:app"))
        if tcg:
            if _has(text, "alcance", "scope"):
                return "scope.change", "tcg:basecamp"
            return "question.client", "tcg:basecamp"
        if client_side:
            if _has(text, "alcance", "scope"):
                return "scope.change", "client:channel"
            return "question.client", "client:channel"
        return "decision.technical.uncertain", "internal:app"
    if kind == "test":
        return "human.step", "internal:workstation"
    return "unknown", "internal:app"


def classify_request(rules: list[dict], req: dict) -> tuple[str, str, int, str]:
    """Acción, superficie, clase y si iría a otra parte (la regla de Diego)."""
    action, surface = guess_action(req)
    cls, rule = classify(rules, action, surface)
    routed = ""
    # Una pregunta al cliente sin la marca de que cambia lo que ve o paga se
    # decide dentro. Los pedidos de antes no traían la marca.
    if action == "question.client" and cls == HUMAN and not (rule or {}).get("locked"):
        cls, routed = ASK_OWNER, "decide-internally"
    if rule and rule.get("ownerKind") == "forbidden":
        routed = "forbidden"
    return action, surface, cls, routed


# ─── La API ──────────────────────────────────────────────────────────────────


def fetch_all(get, status: str = "all") -> list[dict]:
    """Todos los pedidos del equipo, página a página, siguiendo `next`."""
    out, cursor, seen = [], "", set()
    while True:
        page = get({"scope": "team", "status": status, "cursor": cursor, "limit": "100"})
        out.extend(page.get("requests") or [])
        cursor = page.get("next") or ""
        if not cursor or cursor in seen:
            return out
        seen.add(cursor)


def http_getter(base: str, token: str):
    def get(params: dict) -> dict:
        url = base.rstrip("/") + "/api/v1/requests?" + urllib.parse.urlencode(params)
        req = urllib.request.Request(url, headers={"Authorization": "Bearer " + token})
        with urllib.request.urlopen(req, timeout=60) as resp:
            return json.load(resp)["data"]

    return get


def _when(req: dict) -> dt.datetime:
    return dt.datetime.fromisoformat(req["createdAt"].replace("Z", "+00:00"))


def in_window(reqs: list[dict], since: dt.date, until: dt.date) -> list[dict]:
    return [r for r in reqs if since <= _when(r).date() <= until]


# ─── El informe ──────────────────────────────────────────────────────────────


def baseline(rules: list[dict], reqs: list[dict]) -> dict:
    by_person = collections.defaultdict(lambda: collections.Counter())
    by_week = collections.defaultdict(lambda: collections.Counter())
    by_action = collections.Counter()
    codes = collections.defaultdict(list)
    for r in reqs:
        action, _surface, cls, routed = classify_request(rules, r)
        person = (r.get("requestedOf") or {}).get("name") or "?"
        y, w, _ = _when(r).isocalendar()
        week = f"{y}-W{w:02d}"
        for counter in (by_person[person], by_week[week]):
            counter[cls] += 1
            counter["total"] += 1
            if cls <= ACT_AND_TELL:
                counter["needless"] += 1
            if routed == "decide-internally":
                counter["inside"] += 1
        by_action[(action, cls)] += 1
        codes[cls].append(r.get("code", "?"))
    return {"person": by_person, "week": by_week, "action": by_action, "codes": codes, "total": len(reqs)}


def render(b: dict, since: dt.date, until: dt.date) -> str:
    lines = [f"Pedidos del {since.isoformat()} al {until.isoformat()}: {b['total']}.", ""]

    def table(title: str, rows: dict) -> None:
        lines.append(f"| {title} | total | c1 | c2 | c3 | c4 | no debían existir (c1+c2) | se deciden dentro |")
        lines.append("|---|---|---|---|---|---|---|---|")
        for key in sorted(rows):
            c = rows[key]
            lines.append(
                f"| {key} | {c['total']} | {c[1]} | {c[2]} | {c[3]} | {c[4]} | {c['needless']} | {c['inside']} |"
            )
        lines.append("")

    table("persona", b["person"])
    table("semana", b["week"])
    lines.append("| acción supuesta | clase | pedidos |")
    lines.append("|---|---|---|")
    for (action, cls), n in sorted(b["action"].items(), key=lambda kv: (-kv[1], kv[0])):
        lines.append(f"| `{action}` | {cls} | {n} |")
    lines.append("")
    for cls in sorted(b["codes"]):
        lines.append(f"- Clase {cls}: " + ", ".join(f"`{c}`" for c in sorted(b["codes"][cls])))
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--since", required=True, type=dt.date.fromisoformat)
    ap.add_argument("--until", required=True, type=dt.date.fromisoformat)
    args = ap.parse_args(argv)
    base, token = os.environ.get("CAC_URL", ""), os.environ.get("CAC_TOKEN", "")
    if not base or not token:
        print("CAC_URL and CAC_TOKEN are required", file=sys.stderr)
        return 2
    reqs = in_window(fetch_all(http_getter(base, token)), args.since, args.until)
    sys.stdout.write(render(baseline(load_catalog(), reqs), args.since, args.until))
    return 0


if __name__ == "__main__":
    sys.exit(main())
