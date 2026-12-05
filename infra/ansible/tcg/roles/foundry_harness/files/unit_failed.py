#!/usr/bin/env python3
"""OnFailure= handler of the harness units: a unit that stays down becomes a cac notice (Por atender).

Writes one row to SESSION_OUTBOX, which outbox.py turns into the notice. systemd triggers OnFailure= on every failed
exit of a Restart=always unit (the listener, the router), also the ones it restarts by itself, so for those only the
stop at the start limit counts. A short cac outage would leave such a unit stopped for good, so it is started again
in 30 min. A oneshot (the round) is told as one failed run: its timer runs it again. One notice per unit an hour.
"""
import json
import os
import re
import subprocess
import sys
import time

ROOT = os.environ.get("SESSION_ROOT") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SHARED = os.environ.get("SESSION_SHARED", ROOT + "/shared")
UNIT = re.compile(r"[A-Za-z0-9@_.:-]+\.service")
RETRY = "30min"
QUIET = 3600


def systemctl(action, *args):
    if action == "show":
        out = subprocess.run(["systemctl", "--user", "show", "-p", "Restart", "-p", "Result", args[0]], capture_output=True, text=True, timeout=10).stdout
        return dict(line.split("=", 1) for line in out.splitlines() if "=" in line)
    subprocess.run(["systemd-run", *args], check=True, capture_output=True, timeout=10)
    return {}


def told_lately(outbox, user, unit, now):
    """The stamp holds the time of the last notice, per user: the same unit name exists for every orchestrator, and
    one user can neither rewrite nor re-time another's file. A stamp that cannot be used means «not told»."""
    stamp = os.path.join(outbox, ".unit-failed-%s-%s" % (re.sub(r"[^A-Za-z0-9_.-]", "_", user), unit))
    try:
        with open(stamp) as f:
            if now - float(f.read()) < QUIET:
                return True
    except (OSError, ValueError):
        pass
    try:
        with open(stamp, "w") as f:
            f.write(repr(now))
    except OSError:
        pass
    return False


def main(argv, outbox=None, user=None, run=systemctl, now=None):
    unit = argv[1] if len(argv) > 1 else ""
    if not UNIT.fullmatch(unit) or ".." in unit:
        print("unit_failed: refusing unit name %r" % unit, file=sys.stderr)
        return 2
    outbox = outbox or os.environ.get("SESSION_OUTBOX", SHARED + "/outbox")
    now = time.time() if now is None else now
    try:
        state = run("show", unit)
    except (OSError, subprocess.SubprocessError):
        state = {}
    stopped = state.get("Restart") == "always"
    if stopped and state.get("Result") != "start-limit-hit":
        return 0
    retry = False
    if stopped:
        try:
            run("run", "--user", "--on-active=" + RETRY, "--collect", "--unit=retry-" + unit[:-len(".service")], "/bin/sh", "-c",
                "systemctl --user reset-failed %s; systemctl --user start %s" % (unit, unit))
            retry = True
        except (OSError, subprocess.SubprocessError) as e:
            print("unit_failed: could not schedule the retry: %s" % e, file=sys.stderr)
    os.makedirs(outbox, exist_ok=True)
    user = user or os.environ.get("USER", "?")
    if told_lately(outbox, user, unit, now):
        return 0
    row = {"kind": "unit-failed", "unit": unit, "user": user, "stopped": stopped, "retry": retry,
           "at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(now))}
    with open(os.path.join(outbox, "unit-failed-%d-%s.json" % (time.time_ns(), unit)), "w") as f:
        json.dump(row, f)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
