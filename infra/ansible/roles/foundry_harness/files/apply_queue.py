#!/usr/bin/env python3
"""Runs the packages sessions leave in the apply queue, as the apply user.

A session writes pending/<id>/ (job.json plus the package) and creates READY last.
This service is the only process that reaches prod-apply.sh and prod-deploy-fn.sh,
and so the only one that sees the full-access key. A job it cannot validate is
moved to failed/ without running anything. The package is copied to a private
staging directory first, so what is validated is what runs.

job.json  {"kind": "sql", "ref": "<project ref>", "task": "<cac ref>", "mode": "apply|restore"}
          {"kind": "fn", "ref": ..., "task": ..., "function": "<slug>", "source": "<subdir>", "mode": "deploy|dry-run|restore"}

An sql apply package carries dry-run.sql (or ensayo.sql), apply.sql, restore.sql and verify.sql. apply.sql is
one transaction (BEGIN ... COMMIT) that first saves into dwit_backup.* the rows it can lose and the previous
definition of every function, view, policy and trigger it replaces or drops, and never drops, truncates or
empties a live table.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

QUEUE = os.environ.get("SESSION_APPLY_QUEUE", "")
SCRIPTS = os.environ.get("SESSION_APPLY_SCRIPTS", "")
STAGE = os.environ.get("SESSION_APPLY_STAGE", "")
MODES = {"sql": {"apply", "restore"}, "fn": {"deploy", "dry-run", "restore"}}
REHEARSALS = ("dry-run.sql", "ensayo.sql")

BACKUP_WRITE = re.compile(r"(?:\bcreate\s+(?:unlogged\s+)?table(?:\s+if\s+not\s+exists)?|\binsert\s+into|\binto)\s+dwit_backup\.\w+", re.I)
CHANGE = re.compile(r"^\s*(?:update|delete|drop|alter|truncate|create\s+or\s+replace)\b", re.I)
DEFINITIONS = [
    ("function", re.compile(r"^\s*(?:create\s+or\s+replace\s+function|drop\s+function|alter\s+function)\b", re.I), "pg_get_functiondef"),
    ("view", re.compile(r"^\s*(?:create\s+or\s+replace\s+(?:\w+\s+)*view|drop\s+(?:materialized\s+)?view|alter\s+(?:materialized\s+)?view)\b", re.I), "pg_get_viewdef"),
    ("policy", re.compile(r"^\s*(?:drop\s+policy|alter\s+policy)\b", re.I), "pg_policies"),
    ("trigger", re.compile(r"^\s*(?:drop\s+trigger|create\s+or\s+replace\s+trigger|alter\s+trigger)\b", re.I), "pg_get_triggerdef"),
]
DROP_TARGET = re.compile(r"^\s*drop\s+(?:table|schema)\s+(?:if\s+exists\s+)?(.+?)(?:\s+(?:cascade|restrict))?\s*$", re.I | re.S)
TRUNCATE_TARGET = re.compile(r"^\s*truncate\s+(?:table\s+)?(?:only\s+)?(.+?)(?:\s+(?:restart|continue)\s+identity)?(?:\s+(?:cascade|restrict))?\s*$", re.I | re.S)
DELETE_ALL = re.compile(r"^\s*delete\s+from\s+(?:only\s+)?([\w.\"]+)(?:\s+(?:as\s+)?\w+)?\s*$", re.I)


class Refused(Exception):
    pass


def sql_statements(text):
    """Statements of a script without comments or string literals; ';' inside $$ bodies does not split."""
    out, buf, i, n = [], [], 0, len(text)
    while i < n:
        two = text[i:i + 2]
        if two == "--":
            j = text.find("\n", i)
            i = n if j < 0 else j
        elif two == "/*":
            j = text.find("*/", i + 2)
            i = n if j < 0 else j + 2
        elif text[i] == "'":
            j = i + 1
            while j < n:
                if text[j] == "'" and text[j + 1:j + 2] == "'":
                    j += 2
                elif text[j] == "'":
                    break
                else:
                    j += 1
            buf.append("''")
            i = j + 1
        elif text[i] == "$":
            m = re.match(r"\$(\w*)\$", text[i:])
            if m:
                tag = m.group(0)
                j = text.find(tag, i + len(tag))
                j = n if j < 0 else j + len(tag)
                buf.append(text[i:j])
                i = j
            else:
                buf.append("$")
                i += 1
        elif text[i] == ";":
            out.append("".join(buf).strip())
            buf = []
            i += 1
        else:
            buf.append(text[i])
            i += 1
    if "".join(buf).strip():
        out.append("".join(buf).strip())
    return [s for s in out if s]


def live(target):
    return not target.strip().strip('"').lower().startswith("dwit_backup.")


def targets(raw):
    return [t.strip() for t in raw.split(",") if t.strip()]


def check_apply_sql(text):
    """Reasons apply.sql breaks the production protocol (empty when it is fine)."""
    statements = sql_statements(text)
    reasons = []
    if not statements or not re.match(r"(?:begin|start\s+transaction)\b", statements[0], re.I) or not re.match(r"(?:commit|end)\b", statements[-1], re.I):
        reasons.append("not-one-transaction: apply.sql must start with BEGIN and end with COMMIT")
    for s in statements:
        m = DROP_TARGET.match(s) or TRUNCATE_TARGET.match(s)
        if m and any(live(t) for t in targets(m.group(1))):
            reasons.append("drops-live-table: %s" % s[:80].replace("\n", " "))
        m = DELETE_ALL.match(s)
        if m and live(m.group(1)):
            reasons.append("empties-live-table: %s" % s[:80].replace("\n", " "))
    backups = [i for i, s in enumerate(statements) if BACKUP_WRITE.search(s)]
    first_change = next((i for i, s in enumerate(statements) if CHANGE.match(s) and "dwit_backup." not in s.lower()), None)
    if not backups:
        reasons.append("no-row-backup: apply.sql saves nothing into dwit_backup.*")
    elif first_change is not None and min(backups) > first_change:
        reasons.append("backup-after-change: the first backup comes after the first change")
    for kind, pattern, marker in DEFINITIONS:
        if any(pattern.match(s) for s in statements):
            saved = [i for i in backups if marker in statements[i].lower()]
            if not saved:
                reasons.append("no-definition-backup: apply.sql replaces or drops a %s without saving %s into dwit_backup.*" % (kind, marker))
            elif first_change is not None and min(saved) > first_change:
                reasons.append("backup-after-change: the %s definition is saved after the first change" % kind)
    return reasons


def nonempty(path):
    return os.path.isfile(path) and not os.path.islink(path) and os.path.getsize(path) > 0


def check_sql_package(job_dir, mode):
    if mode == "restore":
        needed = ["restore.sql", "verify.sql"]
    else:
        needed = ["apply.sql", "restore.sql", "verify.sql"]
    for name in needed:
        if not nonempty(os.path.join(job_dir, name)):
            raise Refused("missing-%s: %s is missing or empty" % (name.split(".")[0], name))
    if mode == "restore":
        return
    if not any(nonempty(os.path.join(job_dir, name)) for name in REHEARSALS):
        raise Refused("missing-dry-run: the package needs dry-run.sql (or ensayo.sql)")
    with open(os.path.join(job_dir, "apply.sql"), encoding="utf-8") as f:
        reasons = check_apply_sql(f.read())
    if reasons:
        raise Refused("; ".join(reasons))


def inside(root, rel):
    path = os.path.realpath(os.path.join(root, rel))
    if os.path.commonpath([os.path.realpath(root), path]) != os.path.realpath(root):
        raise Refused("path leaves the job directory: %s" % rel)
    return path


def command(job_dir, job):
    kind = job.get("kind")
    if kind not in MODES:
        raise Refused("unknown kind")
    mode = job.get("mode") or ("apply" if kind == "sql" else "deploy")
    if mode not in MODES[kind]:
        raise Refused("unknown mode for %s: %s" % (kind, mode))
    if not re.fullmatch(r"[a-z]{20}", str(job.get("ref", ""))):
        raise Refused("ref is not a project ref")
    if not re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*-\d+", str(job.get("task", ""))):
        raise Refused("task is not a cac ref")
    if kind == "sql":
        check_sql_package(job_dir, mode)
        argv = [os.path.join(SCRIPTS, "prod-apply.sh"), job["ref"], job_dir, job["task"]]
        return argv + ([] if mode == "apply" else ["restore"])
    if not re.fullmatch(r"[a-z0-9_-]+", str(job.get("function", ""))):
        raise Refused("function is not a slug")
    source = inside(job_dir, str(job.get("source", "")))
    if not os.path.isdir(source):
        raise Refused("source is not a directory")
    return [os.path.join(SCRIPTS, "prod-deploy-fn.sh"), job["ref"], job["function"], source, job["task"], mode]


def settle(job_dir, status, text):
    with open(os.path.join(job_dir, "result.txt"), "w") as f:
        f.write(text)
    target = os.path.join(QUEUE, "done" if status == "ok" else "failed")
    os.makedirs(target, exist_ok=True)
    name = "%s-%s" % (time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()), os.path.basename(job_dir))
    shutil.move(job_dir, os.path.join(target, name))
    return os.path.join(target, name)


def stage(job_dir):
    """A private copy of the package: nothing a session changes after this point reaches the scripts."""
    for root, dirs, files in os.walk(job_dir):
        for name in dirs + files:
            if os.path.islink(os.path.join(root, name)):
                raise Refused("symlinks are not allowed in a package: %s" % os.path.relpath(os.path.join(root, name), job_dir))
    base = STAGE or os.path.join(QUEUE, ".stage")
    os.makedirs(base, mode=0o700, exist_ok=True)
    copy = tempfile.mkdtemp(prefix="job-", dir=base)
    shutil.copytree(job_dir, copy, dirs_exist_ok=True)
    return copy


def process(job_dir, run=subprocess.run):
    copy = None
    try:
        with open(os.path.join(job_dir, "job.json")) as f:
            job = json.load(f)
        if not isinstance(job, dict):
            raise Refused("job.json is not an object")
        copy = stage(job_dir)
        argv = command(copy, job)
    except (Refused, ValueError, OSError) as err:
        if copy:
            shutil.rmtree(copy, ignore_errors=True)
        return settle(job_dir, "refused", "REFUSED: %s\n" % err), "refused"
    try:
        res = run(argv, capture_output=True, text=True, timeout=1800)
    finally:
        shutil.rmtree(copy, ignore_errors=True)
    status = "ok" if res.returncode == 0 else "failed"
    return settle(job_dir, status, res.stdout + res.stderr), status


def main():
    if not QUEUE or not SCRIPTS:
        print("SESSION_APPLY_QUEUE and SESSION_APPLY_SCRIPTS must be set", file=sys.stderr)
        return 2
    pending = os.path.join(QUEUE, "pending")
    os.makedirs(pending, exist_ok=True)
    for name in sorted(os.listdir(pending)):
        job_dir = os.path.join(pending, name)
        if os.path.isdir(job_dir) and not os.path.islink(job_dir) and os.path.exists(os.path.join(job_dir, "READY")):
            where, status = process(job_dir)
            print("%s %s -> %s" % (name, status, where))
    return 0


if __name__ == "__main__":
    sys.exit(main())
