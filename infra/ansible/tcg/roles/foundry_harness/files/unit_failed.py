#!/usr/bin/env python3
"""OnFailure= handler of the harness units: a unit that systemd stopped becomes a cac notice (Por atender).

Writes one row to SESSION_OUTBOX, which outbox.py turns into the notice. A unit that restarts on its own
(Restart=always: the listener, the router) stopped because it hit its start limit, and a short cac outage would then
leave it stopped for good, so it is started again in 30 min. A oneshot (the round) is not: its timer runs it again.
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


def systemctl(action, *args):
    if action == "show":
        return subprocess.run(["systemctl", "--user", "show", "-p", "Restart", "--value", args[0]], capture_output=True, text=True, timeout=10).stdout.strip()
    subprocess.run(["systemd-run", *args], check=True, capture_output=True, timeout=10)
    return ""


def main(argv, outbox=None, user=None, run=systemctl):
    unit = argv[1] if len(argv) > 1 else ""
    if not UNIT.fullmatch(unit) or ".." in unit:
        print("unit_failed: refusing unit name %r" % unit, file=sys.stderr)
        return 2
    outbox = outbox or os.environ.get("SESSION_OUTBOX", SHARED + "/outbox")
    try:
        retry = run("show", unit) == "always"
    except (OSError, subprocess.SubprocessError):
        retry = False
    row = {"kind": "unit-failed", "unit": unit, "user": user or os.environ.get("USER", "?"), "retry": retry,
           "at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
    os.makedirs(outbox, exist_ok=True)
    with open(os.path.join(outbox, "unit-failed-%d-%s.json" % (time.time_ns(), unit)), "w") as f:
        json.dump(row, f)
    if retry:
        try:
            run("run", "--user", "--on-active=" + RETRY, "--collect", "--unit=retry-" + unit[:-len(".service")], "/bin/sh", "-c",
                "systemctl --user reset-failed %s; systemctl --user start %s" % (unit, unit))
        except (OSError, subprocess.SubprocessError) as e:
            print("unit_failed: could not schedule the retry: %s" % e, file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
