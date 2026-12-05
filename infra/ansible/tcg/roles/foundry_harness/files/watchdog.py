#!/usr/bin/env python3
"""Runs a session command and, if it dies on Claude's usage limit, writes the cac handoff and schedules the resume.

  watchdog.py -- <command...>

Environment: SESSION_TASK (cac task id or ref the run works on), CAC_URL and CAC_TOKEN (tasks:manage) to write the
handoff, SESSION_RESUME_SLACK (seconds added to the reset time, default 120). The resume re-runs the same command with a
user timer; the command is expected to pick the work up from the task's handoff.
"""
import datetime
import json
import os
import re
import subprocess
import sys
import time
import urllib.request
import zoneinfo

LIMIT = re.compile(r"usage limit|limit reached|limit will reset|resets? (?:at )?\d", re.I)
EPOCH = re.compile(r"limit reached\|(\d{9,11})", re.I)
CLOCK = re.compile(r"resets?\s+(?:at\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)?\s*(?:\(\s*([A-Za-z][\w+\-]*(?:/[\w+\-]+)*)\s*\)|\b(UTC|GMT)\b)?", re.I)
ALREADY = re.compile(r"already loaded|has a fragment file", re.I)
RESUME_UNIT = re.compile(r"^resume-(\d+)\.timer\b")


def reset_epoch(text, now):
    """Epoch seconds when the limit lifts, or None if the output is not a usage-limit stop."""
    if not LIMIT.search(text):
        return None
    m = EPOCH.search(text)
    if m:
        return int(m.group(1))
    m = CLOCK.search(text)
    if not m:
        return now + 3600
    hour, minute, meridiem = int(m.group(1)), int(m.group(2) or 0), (m.group(3) or "").lower()
    if meridiem == "pm" and hour < 12:
        hour += 12
    if meridiem == "am" and hour == 12:
        hour = 0
    zone = datetime.timezone.utc
    name = m.group(4) or m.group(5)
    if name and name.upper() not in ("UTC", "GMT"):
        try:
            zone = zoneinfo.ZoneInfo(name)
        except (zoneinfo.ZoneInfoNotFoundError, ValueError):
            return now + 3600  # an hour we cannot place is retried in an hour, never read as UTC
    base = datetime.datetime.fromtimestamp(now, zone)
    target = base.replace(hour=hour % 24, minute=minute, second=0, microsecond=0)
    if target.timestamp() <= now:
        target += datetime.timedelta(days=1)
    return int(target.timestamp())


def handoff_text(command, at, tail):
    when = datetime.datetime.fromtimestamp(at, datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    return ("**Stopped on the Claude usage limit.** The run `%s` ended mid-work; it resumes by itself at %s.\n"
            "Next: read the task's last comment and continue where the diff leaves off.\nLast output: %s" % (" ".join(command)[:200], when, tail[-300:].strip()))


def write_handoff(task, text, env=os.environ, opener=urllib.request.urlopen):
    base, token = env.get("CAC_URL", "https://cac.guz-studio.dev").rstrip("/"), env.get("CAC_TOKEN", "")
    if not task or not token:
        return False
    body = json.dumps({"handoff": text, "agent": {"role": "watchdog"}}).encode()
    req = urllib.request.Request("%s/api/v1/tasks/%s" % (base, task), data=body, method="PATCH",
                                 headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
    with opener(req, timeout=20) as res:
        return 200 <= res.status < 300


def schedule(command, at, slack):
    when = datetime.datetime.fromtimestamp(at + slack, datetime.timezone.utc).strftime("%Y-%m-%d %H:%M:%S UTC")
    unit = "resume-%d" % (at + slack)
    return ["systemd-run", "--user", "--unit", unit, "--on-calendar", when, "--timer-property=AccuracySec=1s", "--collect", "--"] + command


def pending_resume(command, now, run=subprocess.run):
    """Epoch of a resume timer still waiting for exactly this command, or None."""
    listing = run(["systemctl", "--user", "list-units", "--type=timer", "--all", "--plain", "--no-legend", "resume-*.timer"],
                  capture_output=True, text=True)
    if listing.returncode != 0:
        return None
    wanted = "argv[]=" + " ".join(command) + " ;"
    for line in listing.stdout.splitlines():
        m = RESUME_UNIT.match(line.strip())
        if not m or int(m.group(1)) <= now:
            continue
        shown = run(["systemctl", "--user", "show", "resume-%s.service" % m.group(1), "-p", "ExecStart", "--value"],
                    capture_output=True, text=True)
        if shown.returncode == 0 and wanted in shown.stdout:
            return int(m.group(1))
    return None


def main(argv, run=subprocess.run, now=time.time, handoff=write_handoff):
    command = argv[argv.index("--") + 1:] if "--" in argv else argv[1:]
    if not command:
        print("usage: watchdog.py -- <command...>", file=sys.stderr)
        return 2
    waiting = pending_resume(command, now(), run)
    if waiting is not None:
        when = datetime.datetime.fromtimestamp(waiting, datetime.timezone.utc).strftime("%Y-%m-%d %H:%M:%S UTC")
        print("resume already scheduled, waiting until %s; not invoking the command" % when)
        return 0
    res = run(command, capture_output=True, text=True)
    sys.stdout.write(res.stdout)
    sys.stderr.write(res.stderr)
    out = res.stdout + res.stderr
    at = reset_epoch(out, now()) if res.returncode != 0 else None
    if at is None:
        return res.returncode
    slack = int(os.environ.get("SESSION_RESUME_SLACK", "120"))
    timer = run(schedule(command, at, slack), capture_output=True, text=True)
    if timer.returncode != 0:
        if ALREADY.search(timer.stdout + timer.stderr):
            return 0
        sys.stderr.write(timer.stdout + timer.stderr)
        return timer.returncode
    handoff(os.environ.get("SESSION_TASK", ""), handoff_text(command, at + slack, out))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
