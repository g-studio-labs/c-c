#!/usr/bin/env python3
"""Decides before Claude is invoked whether an orchestrator round has anything to do.

  round_gate.py check    exit 0: run the round; exit 10: skip it (one line says why)
  round_gate.py record <exit-code>   after the round: store what it saw and whether it launched anything

A round is skipped only when every input is the same as when the previous round started AND that round launched no
session AND it ended well AND it is younger than the ceiling. Anything unreadable runs the round: a gate that guesses
would hide real work. State lives under the account home (<state>/round), never in /tmp.

Inputs: the account's inbox and attention files (size, mtime), the deployed hooks (size, mtime), the open pull requests
of the routed repos (one `gh pr list` each), the running session units, and the in-progress and ready tasks of the
routed repos' cac spaces. The tasks are read again after the round, because the round rewrites its own handoffs.
Launches are recorded by <prefix>-spawn in launches.log.

Environment: SESSION_ROOT, SESSION_SHARED, SESSION_ROUND_REPOS (comma list of owner/name), SESSION_ROUND_OWNER (inbox
name, default the host user), SESSION_ROUND_STATE (state dir), SESSION_ROUND_CEILING (seconds, default 21600), CAC_URL
and CAC_TOKEN (tasks), GH_TOKEN (gh).
"""
import getpass
import hashlib
import json
import os
import subprocess
import sys
import time
import urllib.parse
import urllib.request

SKIP = 10
CEILING = 6 * 3600
ROOT = os.environ.get("SESSION_ROOT") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PREFIX = os.path.basename(ROOT)


class Unreadable(Exception):
    pass


def state_dir(env=os.environ):
    return env.get("SESSION_ROUND_STATE") or os.path.join(os.path.expanduser("~"), ".local", "state", PREFIX, "round")


def stat_of(path):
    try:
        st = os.stat(path)
    except FileNotFoundError:
        return None
    return [st.st_size, st.st_mtime_ns]


def inbox_part(env):
    shared = env.get("SESSION_SHARED") or os.path.join(ROOT, "shared")
    owner = env.get("SESSION_ROUND_OWNER") or getpass.getuser()
    return {name: stat_of(os.path.join(shared, "inbox", name + ".jsonl")) for name in (owner, "attention")}


def hooks_part(env):
    hooks = os.path.join(env.get("SESSION_ROOT") or ROOT, "opt", "hooks")
    try:
        names = sorted(os.listdir(hooks))
    except OSError as e:
        raise Unreadable("hooks: %s" % e)
    return {n: stat_of(os.path.join(hooks, n)) for n in names}


def units_part(run, prefix):
    res = run(["systemctl", "--user", "list-units", "--all", "--plain", "--no-legend", "--type=service",
               prefix + "-builder-*", prefix + "-reviewer-*"], capture_output=True, text=True)
    if res.returncode != 0:
        raise Unreadable("systemctl: %s" % res.stderr.strip()[:200])
    units = []
    for line in res.stdout.splitlines():
        cols = line.split()
        if cols and cols[0].startswith((prefix + "-builder-", prefix + "-reviewer-")):
            units.append(cols[:4])
    return sorted(units)


def prs_part(run, repos):
    prs = {}
    for repo in repos:
        res = run(["gh", "pr", "list", "-R", repo, "--state", "open", "--limit", "200", "--json",
                   "number,updatedAt,isDraft,reviewDecision,headRefOid"], capture_output=True, text=True)
        if res.returncode != 0:
            raise Unreadable("gh pr list %s: %s" % (repo, res.stderr.strip()[:200]))
        try:
            listed = json.loads(res.stdout)
        except ValueError as e:
            raise Unreadable("gh pr list %s: %s" % (repo, e))
        prs[repo] = sorted(listed, key=lambda p: p.get("number", 0))
    return prs


def tasks_part(opener, repos, env):
    base, token = (env.get("CAC_URL") or "").rstrip("/"), env.get("CAC_TOKEN", "")
    if not base or not token:
        raise Unreadable("tasks: CAC_URL or CAC_TOKEN missing")
    tasks = {}
    for repo in repos:
        url = "%s/api/v1/context?repo=%s&only=inProgress,ready" % (base, urllib.parse.quote(repo, safe=""))
        req = urllib.request.Request(url, headers={"Authorization": "Bearer " + token})
        try:
            with opener(req, timeout=20) as res:
                data = json.loads(res.read().decode())
        except (OSError, ValueError) as e:
            raise Unreadable("tasks %s: %s" % (repo, e))
        keep = {}
        for kind in ("inProgress", "ready"):
            items = data.get(kind) or []
            keep[kind] = sorted(([str(t.get("ref") or t.get("id")), t.get("updatedAt"), t.get("status")] for t in items), key=str)
        tasks[repo] = keep
    return tasks


def collect(env=os.environ, run=subprocess.run, opener=urllib.request.urlopen):
    repos = [r.strip() for r in (env.get("SESSION_ROUND_REPOS") or "").split(",") if r.strip()]
    parts = {"inbox": inbox_part(env), "hooks": hooks_part(env), "units": units_part(run, os.path.basename((env.get("SESSION_ROOT") or ROOT).rstrip("/")))}
    if repos:
        parts["prs"] = prs_part(run, repos)
        parts["tasks"] = tasks_part(opener, repos, env)
    return parts


def digest(parts):
    return hashlib.sha256(json.dumps(parts, sort_keys=True).encode()).hexdigest()[:12]


def load(path):
    try:
        with open(path) as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def save(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = path + ".tmp"
    with open(tmp, "w") as f:
        json.dump(data, f)
    os.replace(tmp, path)


def decide(prev, parts, now, ceiling):
    """(skip, reason): the reason says why the round runs, or why it is skipped."""
    if not prev:
        return False, "no previous round on record"
    if prev.get("rc") != 0:
        return False, "the previous round failed (exit %s)" % prev.get("rc")
    if prev.get("launched"):
        return False, "the previous round launched %d session(s)" % prev["launched"]
    age = now - prev.get("started", 0)
    if age >= ceiling:
        return False, "the last real round was %dh ago (ceiling %dh)" % (age // 3600, ceiling // 3600)
    changed = sorted(k for k in set(parts) | set(prev.get("parts", {})) if parts.get(k) != prev.get("parts", {}).get(k))
    if changed:
        return False, "changed since the previous round: " + ", ".join(changed)
    return True, "nothing changed since the previous round (%s, %d min ago) and it launched nothing" % (digest(parts), age // 60)


def check(env=os.environ, run=subprocess.run, opener=urllib.request.urlopen, now=time.time, out=sys.stdout):
    d = state_dir(env)
    started = int(now())
    try:
        parts = collect(env, run, opener)
    except Unreadable as e:
        print("round runs: cannot read the inputs (%s)" % e, file=out)
        return 0
    ceiling = int(env.get("SESSION_ROUND_CEILING") or CEILING)
    skip, reason = decide(load(os.path.join(d, "state.json")), parts, started, ceiling)
    if skip:
        print("round skipped: " + reason, file=out)
        return SKIP
    print("round runs: " + reason, file=out)
    save(os.path.join(d, "pending.json"), {"started": started, "parts": parts})
    return 0


def launches_since(path, started):
    try:
        with open(path) as f:
            return sum(1 for line in f if line.split(" ", 1)[0].isdigit() and int(line.split(" ", 1)[0]) >= started)
    except OSError:
        return 0


def record(rc, env=os.environ, run=subprocess.run, opener=urllib.request.urlopen):
    d = state_dir(env)
    pending = load(os.path.join(d, "pending.json"))
    if not pending:
        return 0
    parts = dict(pending["parts"])
    if "tasks" in parts:
        try:
            parts["tasks"] = tasks_part(opener, [r.strip() for r in env["SESSION_ROUND_REPOS"].split(",") if r.strip()], env)
        except Unreadable:
            parts.pop("tasks")
    launched = launches_since(os.path.join(d, "launches.log"), pending["started"])
    save(os.path.join(d, "state.json"), {"started": pending["started"], "parts": parts, "rc": rc, "launched": launched})
    os.remove(os.path.join(d, "pending.json"))
    return 0


def main(argv):
    if len(argv) >= 2 and argv[1] == "check":
        return check()
    if len(argv) >= 3 and argv[1] == "record" and argv[2].lstrip("-").isdigit():
        return record(int(argv[2]))
    print("usage: round_gate.py check | record <exit-code>", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
