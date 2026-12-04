"""Runs the packages sessions leave in the apply queue, as the apply user.

A session writes pending/<id>/ (job.json plus the package) and creates READY last.
This service is the only process that reaches prod-apply.sh and prod-deploy-fn.sh,
and so the only one that sees the full-access key. A job it cannot validate is
moved to failed/ without running anything. The package is copied to a private
staging directory first (no symlink, no special file), so what is validated is
what runs.

job.json  {"kind": "sql", "ref": "<project ref>", "task": "<cac ref>", "mode": "apply|restore", "migrations": "<subdir, optional>"}
          {"kind": "fn", "ref": ..., "task": ..., "function": "<slug>", "source": "<subdir>", "mode": "deploy|dry-run|restore"}

An sql apply package carries dry-run.sql (or ensayo.sql), apply.sql, restore.sql and verify.sql. apply.sql holds no
transaction control (the runner wraps the file in one), saves into dwit_backup.* the rows it can lose and the
previous definition of every function, view, policy and trigger it replaces or drops, and never drops, truncates or
empties a live table: sqlcheck.py decides that on the parse tree. When the package brings the repo's migrations
(supabase/migrations, or job["migrations"]), ensayo.py also rehearses dry-run.sql, apply.sql twice and verify.sql on a
disposable Postgres; without them the log line says ensayo=static-only.

Threat model: a well-meaning model's mistakes, not an adversary. The barrier is the apply user and its credentials.
"""

import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time

import ensayo
import sqlcheck

QUEUE = os.environ.get("SESSION_APPLY_QUEUE", "")
SCRIPTS = os.environ.get("SESSION_APPLY_SCRIPTS", "")
STAGE = os.environ.get("SESSION_APPLY_STAGE", "")
MODES = {"sql": {"apply", "restore"}, "fn": {"deploy", "dry-run", "restore"}}
REHEARSALS = ("dry-run.sql", "ensayo.sql")


class Refused(Exception):
    pass


def nonempty(path):
    try:
        st = os.lstat(path)
    except OSError:
        return False
    return stat.S_ISREG(st.st_mode) and st.st_size > 0


def migrations_of(job_dir, job):
    rel = job.get("migrations")
    if rel:
        path = inside(job_dir, str(rel))
        if not os.path.isdir(path):
            raise Refused("migrations is not a directory")
        return path
    default = os.path.join(job_dir, "supabase", "migrations")
    return default if os.path.isdir(default) else None


def check_sql_package(job_dir, job, mode):
    """Refuses a package that breaks the protocol. Returns how it was rehearsed: static-only, dynamic or restore."""
    if mode == "restore":
        needed = ["restore.sql", "verify.sql"]
    else:
        needed = ["apply.sql", "restore.sql", "verify.sql"]
    for name in needed:
        if not nonempty(os.path.join(job_dir, name)):
            raise Refused("missing-%s: %s is missing or empty" % (name.split(".")[0], name))
    if mode == "restore":
        return "restore"
    if not any(nonempty(os.path.join(job_dir, name)) for name in REHEARSALS):
        raise Refused("missing-dry-run: the package needs dry-run.sql (or ensayo.sql)")
    try:
        with open(os.path.join(job_dir, "apply.sql"), encoding="utf-8") as f:
            reasons = sqlcheck.check_apply_sql(f.read())
    except UnicodeDecodeError:
        raise Refused("parse-error: apply.sql is not UTF-8")
    except Exception as err:
        raise Refused("check-error: the static check could not run (%s: %s)" % (type(err).__name__, str(err)[:120]))
    if reasons:
        raise Refused("; ".join(reasons))
    try:
        result = ensayo.rehearse(job_dir, migrations_of(job_dir, job), base=STAGE or None)
    except ensayo.EnsayoError as err:
        raise Refused("ensayo-error: %s" % err)
    if result["reasons"]:
        raise Refused("; ".join(result["reasons"]))
    return result["mode"]


def inside(root, rel):
    path = os.path.realpath(os.path.join(root, rel))
    if os.path.commonpath([os.path.realpath(root), path]) != os.path.realpath(root):
        raise Refused("path leaves the job directory: %s" % rel)
    return path


def command(job_dir, job):
    """argv for the script, and how the package was rehearsed."""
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
        rehearsed = check_sql_package(job_dir, job, mode)
        argv = [os.path.join(SCRIPTS, "prod-apply.sh"), job["ref"], job_dir, job["task"]]
        return argv + ([] if mode == "apply" else ["restore"]), rehearsed
    if not re.fullmatch(r"[a-z0-9_-]+", str(job.get("function", ""))):
        raise Refused("function is not a slug")
    source = inside(job_dir, str(job.get("source", "")))
    if not os.path.isdir(source):
        raise Refused("source is not a directory")
    return [os.path.join(SCRIPTS, "prod-deploy-fn.sh"), job["ref"], job["function"], source, job["task"], mode], "not-sql"


def settle(job_dir, status, text):
    try:
        with open(os.path.join(job_dir, "result.txt"), "w") as f:
            f.write(text)
    except OSError:
        pass
    target = os.path.join(QUEUE, "done" if status == "ok" else "failed")
    os.makedirs(target, exist_ok=True)
    name = "%s-%s" % (time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()), os.path.basename(job_dir))
    shutil.move(job_dir, os.path.join(target, name))
    return os.path.join(target, name)


def copy_tree(src, dst):
    """Regular files and directories only, opened without following links: a link, a pipe or a device is refused."""
    os.makedirs(dst, mode=0o700, exist_ok=True)
    with os.scandir(src) as entries:
        for entry in entries:
            target = os.path.join(dst, entry.name)
            if entry.is_symlink():
                raise Refused("symlinks are not allowed in a package: %s" % entry.name)
            if entry.is_dir(follow_symlinks=False):
                copy_tree(entry.path, target)
                continue
            try:
                fd = os.open(entry.path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            except OSError:
                raise Refused("cannot open %s without following links" % entry.name)
            with os.fdopen(fd, "rb") as f:
                if not stat.S_ISREG(os.fstat(f.fileno()).st_mode):
                    raise Refused("only regular files are allowed in a package: %s" % entry.name)
                with open(target, "wb") as out:
                    shutil.copyfileobj(f, out)


def stage(job_dir):
    base = STAGE or os.path.join(QUEUE, ".stage")
    os.makedirs(base, mode=0o700, exist_ok=True)
    copy = tempfile.mkdtemp(prefix="job-", dir=base)
    try:
        copy_tree(job_dir, copy)
    except Exception:
        shutil.rmtree(copy, ignore_errors=True)
        raise
    return copy


def process(job_dir, run=subprocess.run):
    copy = None
    try:
        with open(os.path.join(job_dir, "job.json"), encoding="utf-8") as f:
            job = json.load(f)
        if not isinstance(job, dict):
            raise Refused("job.json is not an object")
        copy = stage(job_dir)
        argv, rehearsed = command(copy, job)
    except (Refused, ValueError, OSError) as err:
        if copy:
            shutil.rmtree(copy, ignore_errors=True)
        return settle(job_dir, "refused", "REFUSED: %s\n" % err), "refused"
    try:
        res = run(argv, capture_output=True, text=True, timeout=1800, env=dict(os.environ, PROD_APPLY_ENSAYO=rehearsed))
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
        if os.path.islink(job_dir):
            os.unlink(job_dir)
            print("%s was a symlink: removed" % name)
        elif os.path.isdir(job_dir) and os.path.exists(os.path.join(job_dir, "READY")):
            try:
                where, status = process(job_dir)
            except Exception as err:
                # A job that cannot even be settled must not keep the path unit firing for everybody.
                where, status = "unsettled", "error: %s" % type(err).__name__
                try:
                    os.remove(os.path.join(job_dir, "READY"))
                except OSError:
                    pass
            print("%s %s -> %s" % (name, status, where))
    return 0


if __name__ == "__main__":
    sys.exit(main())
