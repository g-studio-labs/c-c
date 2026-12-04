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


def settle(job_dir, status, text, copy=None):
    """The record is a new directory of the runner's own in done/ or failed/; nothing is written into the session's
    directory (a result.txt it links elsewhere would overwrite what the runner can write), and that directory is removed."""
    target = os.path.join(QUEUE, "done" if status == "ok" else "failed")
    os.makedirs(target, mode=0o750, exist_ok=True)
    name = "%s-%s" % (time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()), os.path.basename(job_dir))
    where, n = os.path.join(target, name), 1
    while True:
        try:
            os.mkdir(where, 0o750)
            break
        except FileExistsError:
            n += 1
            where = os.path.join(target, "%s-%d" % (name, n))
    # Explicit modes: under the shared tree's default ACL the umask does not apply, the mode given here is the limit.
    try:
        for entry in (os.scandir(copy) if copy else []):
            if entry.is_symlink() or not entry.is_file(follow_symlinks=False):
                continue
            path = os.path.join(where, entry.name)
            fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o640)
            with os.fdopen(fd, "wb") as out, open(entry.path, "rb") as f:
                shutil.copyfileobj(f, out)
        fd = os.open(os.path.join(where, "result.txt"), os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o640)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(text)
    except OSError:
        pass
    discard(job_dir)
    return where


def discard(job_dir):
    """Moves the session's directory into the runner's private stage first, then removes it; when it cannot be removed
    the job loses its READY and the error surfaces."""
    gone = None
    try:
        base = STAGE or os.path.join(QUEUE, ".stage")
        os.makedirs(base, mode=0o700, exist_ok=True)
        gone = tempfile.mkdtemp(prefix="gone-", dir=base)
        os.rename(job_dir, os.path.join(gone, "job"))
    except OSError:
        try:
            shutil.rmtree(job_dir)
        except OSError:
            pass
    if gone:
        try:
            shutil.rmtree(gone, ignore_errors=True)
        except OSError:
            pass
    if os.path.lexists(job_dir):
        try:
            os.remove(os.path.join(job_dir, "READY"))
        except OSError:
            pass
        raise OSError("cannot remove %s" % job_dir)


def copy_tree(src, dst):
    """Regular files with one link to one name, opened without following links (the directory too, and each file by
    descriptor); a folder, link, pipe or device is refused."""
    try:
        dfd = os.open(src, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except OSError:
        raise Refused("cannot open the job directory without following links")
    try:
        os.makedirs(dst, mode=0o700, exist_ok=True)
        with os.scandir(dfd) as entries:
            for entry in entries:
                try:
                    fd = os.open(entry.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=dfd)
                except OSError:
                    raise Refused("cannot open %s without following links" % entry.name)
                with os.fdopen(fd, "rb") as f:
                    st = os.fstat(f.fileno())
                    if not stat.S_ISREG(st.st_mode):
                        raise Refused("only regular files are allowed in a package: %s" % entry.name)
                    if st.st_nlink > 1:
                        raise Refused("hardlinks are not allowed in a package: %s" % entry.name)
                    with open(os.path.join(dst, entry.name), "wb") as out:
                        shutil.copyfileobj(f, out)
    finally:
        os.close(dfd)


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
        try:
            return settle(job_dir, "refused", "REFUSED: %s\n" % err, copy), "refused"
        finally:
            if copy:
                shutil.rmtree(copy, ignore_errors=True)
    try:
        res = run(argv, capture_output=True, text=True, timeout=600)
        status = "ok" if res.returncode == 0 else "failed"
        return settle(job_dir, status, res.stdout + res.stderr, copy), status
    finally:
        shutil.rmtree(copy, ignore_errors=True)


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
