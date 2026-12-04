#!/usr/bin/env python3
"""Claude Code hooks of the fleet: nothing waits for a person on gstd.

PreToolUse denies what a fleet session must never do; PermissionRequest turns
every permission prompt into a denial that is logged and queued for cac, so a
session never sits on a prompt nobody will answer.
"""
import json
import os
import re
import sys
import time

FULL_ACCESS = re.compile(os.environ.get("FLEET_FULL_ACCESS_PATTERN", "supabase_full_access"), re.I)
BASECAMP_COMMENT = re.compile(r"\bbasecamp\b[^|;&\n]*\bcomments?\s+create\b", re.I)
NO_SIGN = re.compile(r"--no-gpg-sign|commit\.gpgsign\s*=\s*false|-c\s+gpg\.program\s*=\s*(?:true|false|/bin/true)", re.I)
APPLY_FILES = re.compile(r"/etc/fleet/apply\.|prod-apply|apply\.env", re.I)


def verdict(tool, tool_input):
    """Returns the reason a tool call is denied, or None."""
    text = json.dumps(tool_input, ensure_ascii=False)
    if FULL_ACCESS.search(text) or (APPLY_FILES.search(text) and tool != "Bash"):
        return "the full-access key is only used by fleet-apply: leave a package in the apply queue"
    if tool == "Bash":
        command = str(tool_input.get("command", ""))
        if FULL_ACCESS.search(command) or re.search(r"/etc/fleet/apply\.", command):
            return "the full-access key is only used by fleet-apply: leave a package in the apply queue"
        if BASECAMP_COMMENT.search(command):
            return "Basecamp comments go out only through tcg-reply publish.sh (lint, independent review, mention check)"
        if NO_SIGN.search(command):
            return "commits are always signed; fix the signing key instead of bypassing it"
    return None


def log(kind, tool, reason, detail):
    state = os.environ.get("FLEET_STATE_DIR") or os.path.join(os.path.expanduser("~"), ".local", "state", "fleet")
    os.makedirs(state, exist_ok=True)
    row = {"at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "kind": kind, "tool": tool, "reason": reason, "detail": detail[:300], "user": os.environ.get("USER", "")}
    with open(os.path.join(state, "denials.jsonl"), "a") as f:
        f.write(json.dumps(row) + "\n")
    outbox = os.environ.get("FLEET_OUTBOX")
    if outbox and kind == "permission-prompt":
        os.makedirs(outbox, exist_ok=True)
        name = "%d-%d.json" % (time.time() * 1000, os.getpid())
        path = os.path.join(outbox, name)
        with open(path, "w") as f:
            json.dump(row, f)
        os.chmod(path, 0o660)


def main(argv, stdin=sys.stdin, stdout=sys.stdout):
    event = argv[1] if len(argv) > 1 else "PreToolUse"
    data = json.load(stdin)
    tool, tool_input = data.get("tool_name", ""), data.get("tool_input", {}) or {}
    if event == "PermissionRequest":
        reason = "no one answers prompts on the fleet host; the request was logged and sent to cac"
        log("permission-prompt", tool, reason, json.dumps(tool_input)[:300])
        out = {"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "deny", "message": reason, "interrupt": False}}}
        json.dump(out, stdout)
        return 0
    reason = verdict(tool, tool_input)
    if reason is None:
        return 0
    log("denied", tool, reason, json.dumps(tool_input)[:300])
    json.dump({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason}}, stdout)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
