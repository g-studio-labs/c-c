#!/usr/bin/env python3
"""Basecamp publishing by structure: sessions never hold Basecamp credentials. A session leaves a package in the queue

    pending/<id>/job.json   {"url": "https://<account>.basecamp.com/...", "draft": "draft.md", "evidence": "evidence.md", "task": "<ref>"}
    pending/<id>/draft.md, evidence.md, READY

and this runner, as its own user (the only one that can read the Basecamp login), calls the publish script with the draft, the
evidence, the task and the time the thread was last read: `publish.sh <url> <draft> <evidence> <task> --seen <iso>`.
The script is the one place that lints the draft, requires the independent review and checks the mentions.
"""
import datetime
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time

QUEUE = os.environ.get("SESSION_PUBLISH_QUEUE", "")
SCRIPT = os.environ.get("SESSION_PUBLISH_SCRIPT", "")
STAGE = os.environ.get("SESSION_PUBLISH_STAGE", "")
URL = re.compile(r"^https://[a-z0-9-]+\.basecamp\.com/[A-Za-z0-9/_.#?=&%-]*$")
TASK = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*-[0-9]+$")
FILE_NAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.-]*$")
MAX_BYTES = 64 * 1024


class Refused(Exception):
    pass


def now_iso():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def command(copy, job, now=now_iso):
    if not SCRIPT or not os.path.isfile(SCRIPT):
        raise Refused("no publish script is installed on this host")
    url, task = job.get("url"), job.get("task")
    if not isinstance(url, str) or not URL.match(url):
        raise Refused("url must be a Basecamp thread link")
    if not isinstance(task, str) or not TASK.match(task):
        raise Refused("task must be a cac ref like proj-12")
    paths = []
    for key in ("draft", "evidence"):
        name = job.get(key)
        if not isinstance(name, str) or not FILE_NAME.match(name):
            raise Refused("%s must be a plain file name" % key)
        path = os.path.join(copy, name)
        if not os.path.isfile(path) or os.path.getsize(path) == 0:
            raise Refused("%s is missing or empty" % key)
        if os.path.getsize(path) > MAX_BYTES:
            raise Refused("%s is larger than %d bytes" % (key, MAX_BYTES))
        paths.append(path)
    return [SCRIPT, url, paths[0], paths[1], task, "--seen", now()]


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
    os.makedirs(dst, mode=0o700, exist_ok=True)
    with os.scandir(src) as entries:
        for entry in entries:
            if entry.is_symlink() or entry.is_dir(follow_symlinks=False):
                raise Refused("only plain files are allowed in a package: %s" % entry.name)
            try:
                fd = os.open(entry.path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            except OSError:
                raise Refused("cannot open %s without following links" % entry.name)
            with os.fdopen(fd, "rb") as f:
                if not stat.S_ISREG(os.fstat(f.fileno()).st_mode):
                    raise Refused("only regular files are allowed in a package: %s" % entry.name)
                with open(os.path.join(dst, entry.name), "wb") as out:
                    shutil.copyfileobj(f, out)


def process(job_dir, run=subprocess.run, now=now_iso):
    copy = None
    try:
        base = STAGE or os.path.join(QUEUE, ".stage")
        os.makedirs(base, mode=0o700, exist_ok=True)
        copy = tempfile.mkdtemp(prefix="job-", dir=base)
        copy_tree(job_dir, copy)
        with open(os.path.join(copy, "job.json"), encoding="utf-8") as f:
            job = json.load(f)
        if not isinstance(job, dict):
            raise Refused("job.json is not an object")
        argv = command(copy, job, now)
    except (Refused, ValueError, OSError) as err:
        if copy:
            shutil.rmtree(copy, ignore_errors=True)
        return settle(job_dir, "refused", "REFUSED: %s\n" % err), "refused"
    try:
        res = run(argv, capture_output=True, text=True, timeout=600)
    finally:
        shutil.rmtree(copy, ignore_errors=True)
    return settle(job_dir, "ok" if res.returncode == 0 else "failed", res.stdout + res.stderr), "ok" if res.returncode == 0 else "failed"


def main():
    if not QUEUE:
        print("SESSION_PUBLISH_QUEUE must be set", file=sys.stderr)
        return 2
    pending = os.path.join(QUEUE, "pending")
    os.makedirs(pending, exist_ok=True)
    for name in sorted(os.listdir(pending)):
        job_dir = os.path.join(pending, name)
        if os.path.islink(job_dir):
            os.unlink(job_dir)
        elif os.path.isdir(job_dir) and os.path.exists(os.path.join(job_dir, "READY")):
            try:
                where, status = process(job_dir)
            except Exception as err:
                where, status = "unsettled", "error: %s" % type(err).__name__
                try:
                    os.remove(os.path.join(job_dir, "READY"))
                except OSError:
                    pass
            print("%s %s -> %s" % (name, status, where))
    return 0


if __name__ == "__main__":
    sys.exit(main())
