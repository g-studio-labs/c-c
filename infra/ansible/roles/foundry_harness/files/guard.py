#!/usr/bin/env python3
"""Claude Code hooks of the team host: nothing waits for a person.

PreToolUse denies what a session must never do; PermissionRequest turns every permission prompt into a denial that
is logged and queued for cac, so a session never sits on a prompt nobody will answer; Stop and SessionEnd copy the
transcript to the shared tree, where the weekly audit can read it.
"""
import datetime
import json
import os
import re
import shutil
import sys
import time

ROOT = os.environ.get("SESSION_ROOT") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PREFIX = os.path.basename(ROOT)

FULL_ACCESS = re.compile(os.environ.get("SESSION_FULL_ACCESS_PATTERN", "supabase_full_access"), re.I)
BASECAMP_COMMENT = re.compile(r"\bbasecamp\b[^|;&\n]*\bcomments?\s+create\b", re.I)
NO_SIGN = re.compile(r"--no-gpg-sign|commit\.gpgsign\s*=\s*false|-c\s+gpg\.program\s*=\s*(?:true|false|/bin/true)", re.I)
APPLY_FILES = re.compile(r"/etc/[\w.-]+/apply\.|prod-apply|apply\.env", re.I)

ASKS = {"mcp__cac__create_request", "mcp__cac__open_request", "AskUserQuestion"}
LOOKUPS = {"mcp__cac__search", "mcp__cac__get_context", "mcp__cac__get_related", "mcp__cac__get_decision"}
LOOKUP_WINDOW = 30 * 60
LOOK_FIRST = ("Look first in cac: the decisions (get_decision, search), the memory and the whole thread, and put what you checked "
              "in context.checked. If the answer is already there, act on it and report. If it is a technical decision, "
              "decide it and report it: DWIT decides everything technical. Ask only about money, scope, deleting client "
              "data, messages to the client and accounts only TCG can open.")


def parse_time(value):
    try:
        return datetime.datetime.fromisoformat(str(value).replace("Z", "+00:00")).timestamp()
    except ValueError:
        return None


def looked_first(transcript_path, now):
    """True if the transcript shows a cac lookup in the last 30 minutes."""
    try:
        with open(transcript_path, encoding="utf-8") as f:
            lines = f.read().splitlines()
    except (OSError, TypeError):
        return False
    for line in lines:
        try:
            entry = json.loads(line)
        except ValueError:
            continue
        at = parse_time(entry.get("timestamp"))
        content = (entry.get("message") or {}).get("content")
        if at is None or at < now - LOOKUP_WINDOW or not isinstance(content, list):
            continue
        if any(isinstance(c, dict) and c.get("type") == "tool_use" and c.get("name") in LOOKUPS for c in content):
            return True
    return False


def has_checked(tool_input):
    context = tool_input.get("context")
    checked = context.get("checked") if isinstance(context, dict) else None
    if isinstance(checked, str):
        return bool(checked.strip())
    if isinstance(checked, list):
        return any(isinstance(c, str) and c.strip() for c in checked)
    return False


def verdict(tool, tool_input, transcript_path="", now=None):
    """Returns (rule, reason) when a tool call is denied, or None."""
    text = json.dumps(tool_input, ensure_ascii=False)
    key = "the full-access key is only used by the apply user: leave a package in the apply queue"
    if FULL_ACCESS.search(text) or (APPLY_FILES.search(text) and tool != "Bash"):
        return "full-access-key", key
    if tool == "Bash":
        command = str(tool_input.get("command", ""))
        if FULL_ACCESS.search(command) or re.search(r"/etc/[\w.-]+/apply\.", command):
            return "full-access-key", key
        if BASECAMP_COMMENT.search(command):
            return "basecamp-comment", "Basecamp comments go out only through publish.sh (lint, independent review, mention check)"
        if NO_SIGN.search(command):
            return "unsigned-commit", "commits are always signed; fix the signing key instead of bypassing it"
    if tool in ASKS:
        now = time.time() if now is None else now
        if not looked_first(transcript_path, now):
            return "context-before-asking", "no cac lookup (search, get_context, get_related or get_decision) in the last 30 minutes. " + LOOK_FIRST
        if not has_checked(tool_input):
            return "context-before-asking", "context.checked is empty. " + LOOK_FIRST
    return None


def user_name():
    return os.environ.get("USER", "")


def audit_dir():
    return os.environ.get("SESSION_AUDIT_DIR") or os.path.join(ROOT, "shared", "audit")


def log(kind, tool, rule, reason, detail):
    row = {"at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "kind": kind, "tool": tool, "rule": rule, "reason": reason, "detail": detail[:300], "user": user_name()}
    state = os.environ.get("SESSION_STATE_DIR") or os.path.join(os.path.expanduser("~"), ".local", "state", PREFIX)
    os.makedirs(state, exist_ok=True)
    with open(os.path.join(state, "denials.jsonl"), "a") as f:
        f.write(json.dumps(row) + "\n")
    try:
        os.makedirs(audit_dir(), exist_ok=True)
        with open(os.path.join(audit_dir(), "denials-%s.jsonl" % (user_name() or "unknown")), "a") as f:
            f.write(json.dumps(row) + "\n")
    except OSError:
        pass
    outbox = os.environ.get("SESSION_OUTBOX")
    if outbox and kind == "permission-prompt":
        os.makedirs(outbox, exist_ok=True)
        name = "%d-%d.json" % (time.time() * 1000, os.getpid())
        path = os.path.join(outbox, name)
        with open(path, "w") as f:
            json.dump(row, f)
        os.chmod(path, 0o660)


def archive(data):
    source = data.get("transcript_path") or ""
    if not os.path.isfile(source):
        return
    target = os.path.join(os.environ.get("SESSION_TRANSCRIPTS") or os.path.join(ROOT, "shared", "transcripts"), user_name() or "unknown")
    os.makedirs(target, exist_ok=True)
    dest = os.path.join(target, "%s.jsonl" % re.sub(r"[^\w.-]", "_", str(data.get("session_id") or os.path.basename(source))))
    shutil.copyfile(source, dest)
    os.chmod(dest, 0o660)


def main(argv, stdin=sys.stdin, stdout=sys.stdout, now=None):
    event = argv[1] if len(argv) > 1 else "PreToolUse"
    data = json.load(stdin)
    if event in ("Stop", "SessionEnd"):
        archive(data)
        return 0
    tool, tool_input = data.get("tool_name", ""), data.get("tool_input", {}) or {}
    if event == "PermissionRequest":
        reason = "no one answers prompts on this host; the request was logged and sent to cac"
        log("permission-prompt", tool, "permission-prompt", reason, json.dumps(tool_input)[:300])
        out = {"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "deny", "message": reason, "interrupt": False}}}
        json.dump(out, stdout)
        return 0
    denial = verdict(tool, tool_input, data.get("transcript_path", ""), now)
    if denial is None:
        return 0
    rule, reason = denial
    log("denied", tool, rule, reason, json.dumps(tool_input)[:300])
    json.dump({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason}}, stdout)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
