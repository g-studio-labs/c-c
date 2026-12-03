#!/usr/bin/env python3
"""Runs the packages sessions leave in the apply queue, as fleet-apply.

A session writes pending/<id>/ (job.json plus the package) and creates READY last.
This service is the only process that reaches prod-apply.sh and prod-deploy-fn.sh,
and so the only one that sees the full-access key. A job it cannot validate is
moved to failed/ without running anything.

job.json  {"kind": "sql", "ref": "<project ref>", "task": "<cac ref>", "mode": "apply|restore"}
          {"kind": "fn", "ref": ..., "task": ..., "function": "<slug>", "source": "<subdir>", "mode": "deploy|dry-run|restore"}
"""
import json
import os
import re
import shutil
import subprocess
import sys
import time

QUEUE = os.environ.get("FLEET_APPLY_QUEUE", "/srv/fleet/shared/apply-queue")
SCRIPTS = os.environ.get("FLEET_APPLY_SCRIPTS", "/opt/fleet-apply")
MODES = {"sql": {"apply", "restore"}, "fn": {"deploy", "dry-run", "restore"}}


class Refused(Exception):
    pass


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


def process(job_dir, run=subprocess.run):
    try:
        with open(os.path.join(job_dir, "job.json")) as f:
            job = json.load(f)
        argv = command(job_dir, job)
    except (Refused, ValueError, OSError) as err:
        return settle(job_dir, "refused", "REFUSED: %s\n" % err), "refused"
    res = run(argv, capture_output=True, text=True, timeout=1800)
    return settle(job_dir, "ok" if res.returncode == 0 else "failed", res.stdout + res.stderr), "ok" if res.returncode == 0 else "failed"


def main():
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
