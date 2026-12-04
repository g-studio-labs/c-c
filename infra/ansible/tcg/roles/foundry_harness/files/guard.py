#!/usr/bin/env python3
"""Claude Code hooks of the team host: nothing waits for a person.

PreToolUse denies what a session must never do; PermissionRequest turns every permission prompt into a denial that
is logged and queued for cac, so a session never sits on a prompt nobody will answer; Stop and SessionEnd copy the
transcript to the shared tree, where the weekly audit can read it.

Threat model: these checks catch the plausible mistakes of a well-meaning model; they do not try to stop an
adversary. A regex can always be evaded, so what must hold is held by structure (separate users, root-owned files,
credentials a session cannot read) and the patterns here are only the first warning. The hook fails closed: any
error, odd input or timeout is a denial with its reason, never a pass.
"""
import datetime
import json
import os
import re
import shutil
import signal
import sys
import time
import urllib.parse

ROOT = os.environ.get("SESSION_ROOT") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PREFIX = os.path.basename(ROOT)

FULL_ACCESS = re.compile(os.environ.get("SESSION_FULL_ACCESS_PATTERN", "full[_ -]?access"), re.I)
BASECAMP = re.compile(r"\bbasecamp\b", re.I)
# Matched anywhere in the command once quotes are gone, so a variable ($bc comments create), a subshell or a quoted word
# still trips it; a read (comments list, search) does not.
BASECAMP_WRITES = [re.compile(r"\bcomments?\b.*\bcreate\b", re.I | re.S), re.compile(r"\bapi\b.*\b(?:post|put|patch)\b", re.I | re.S)]
# Anything that turns signing off: the abbreviations git accepts for --no-gpg-sign, a gpgsign set to anything but
# true (empty included), the env vars that inject config, and a different signer program.
SIGN_BYPASS = [
    re.compile(r"--no-g(?:p(?:g(?:-(?:s(?:i(?:g(?:n)?)?)?)?)?)?)?(?![\w-])", re.I),
    re.compile(r"gpgsign\s*=\s*(?!(?:true|yes|on|1)\b)", re.I),
    re.compile(r"gpgsign\s+(?!(?:true|yes|on|1)\b)\S", re.I),
    re.compile(r"GIT_CONFIG_(?:COUNT|KEY|VALUE|PARAMETERS|GLOBAL|SYSTEM|NOSYSTEM)", re.I),
    re.compile(r"-c\s+gpg\.|\bgpg\.(?:program|ssh\.program|format)\b", re.I),
]
APPLY_FILES = re.compile(r"/etc/[\w.-]+/apply\.|prod-apply|apply\.env", re.I)
APPLY_FILES_IN_SHELL = re.compile(r"/etc/[\w.-]+/apply\.|\bapply\.env\b", re.I)
WRITE_TOOLS = {"Write", "Edit", "MultiEdit", "NotebookEdit"}
SCRIPT_PATH = re.compile(r"(?:\.(?:sh|bash|zsh|ksh)|(?:^|/)(?:Makefile|justfile|[^./]+))$")
# A program in another language is a script too once it starts a process: os.system("basecamp ...") in a .py is the
# same call as the command. Only files that spawn something are read, so ordinary code never trips the shell rules.
PROGRAM_PATH = re.compile(r"\.(?:py|pl|rb|php|lua|js|mjs|cjs|ts|ps1)$", re.I)
SPAWNS = re.compile(r"\bos\.(?:system|popen|exec\w*|spawn\w*)|\bsubprocess\b|\bpopen\b|\bpty\.spawn|\bchild_process\b|\bexecSync\b|\bspawnSync\b|\bshell_exec\b|\bpassthru\b|\bKernel\.system|\bsystem\s*\(|\bexec\s*\(|\bProcess\.Start|`[^`]*`|%x[\[({]", re.I)
# A commit built by plumbing never goes through commit.gpgsign: commit-tree needs its own -S, and a commit object can
# be written with hash-object or fast-import. update-ref then points a branch at it.
COMMIT_PLUMBING = re.compile(r"\bgit\s+(?:-\S+\s+(?:\S+\s+)?)*(?:commit-tree|fast-import)\b|\bhash-object\b.*-t\s*commit", re.I | re.S)
COMMIT_SIGNED = re.compile(r"\bcommit-tree\b.*(?:\s-S\S*|--gpg-sign)", re.I | re.S)
# Text decoded and then run hides what runs from every pattern above: the decoder piped into a shell, eval, xargs or an
# interpreter, or inside $( ) / <( ). Decoding to a file is fine. xargs feeding the basecamp CLI takes its arguments from
# somewhere the guard cannot see.
DECODER = r"(?:(?:\bbase64\b|\bbasenc\b|\bopenssl\s+(?:enc|base64))[^|;&\n]*?(?:\s-d\b|\s-D\b|--decode)|\bxxd\s+-\w*r\b)"
EXECUTORS = r"(?:sudo\s+)?(?:\S*/)?(?:sh|bash|zsh|dash|ksh|eval|source|xargs|python3?|perl|ruby|node|php)\b"
DECODED_RUN = [re.compile(DECODER + r"[^;&\n]*\|\s*" + EXECUTORS, re.I), re.compile(r"[$<]\([^)]*" + DECODER, re.I), re.compile(r"\beval\b.*" + DECODER, re.I | re.S)]
XARGS_BASECAMP = re.compile(r"\bxargs\b[^|;&\n]*\bbasecamp\b", re.I)
# The 1Password CLI reads secrets (op item get, op read, op inject, op run ...). No session holds a token for it, and
# the vault of the apply key also holds other items.
VAULT = [re.compile(r"(?<![\w./-])op\s+(?:item|read|inject|run|document|signin|account|vault|connect|user|group|service-account|events-api)\b", re.I), re.compile(r"\bop://|OP_SERVICE_ACCOUNT_TOKEN|OP_CONNECT_TOKEN", re.I)]

# A request for a person needs a recent cac lookup and a filled context.checked; a question put to the person in
# the live session only needs the lookup.
ASKS_WITH_CONTEXT = {"mcp__cac__create_request", "mcp__cac__open_request", "mcp__cac__approve_message"}
ASKS_LOOKUP_ONLY = {"AskUserQuestion", "mcp__cac__request_provisioning"}
# A message to the client never asks for a decision. Only money they pay, deleting client data and an account or access
# only they can open are asked, and context.why must name one of them. Who counts as the client (people, company)
# comes from the host's SESSION_CLIENT_PATTERN, never from this public repository.
ALLOWED_REASONS = {
    "money": re.compile(r"\bmoney\b|\bpay(?:ment|s|ing)?\b|\bspend|dinero|pago|gasto", re.I),
    "deleting-client-data": re.compile(r"delet|erase|borrar|elimin", re.I),
    "account-or-access": re.compile(r"\baccounts?\b|\baccess|cuenta|acceso", re.I),
}
QUESTION = re.compile(r"[?\u00bf]")
URL = re.compile(r"https?://\S+")
DRAFT_KEYS = ("draft", "text", "body", "message", "content")
DESTINATION_KEYS = ("destination", "to", "channel", "recipient", "audience", "url", "target")
LOOKUPS = {"mcp__cac__search", "mcp__cac__get_context", "mcp__cac__get_related", "mcp__cac__get_decision"}
LOOKUP_WINDOW = 30 * 60
TAIL_BYTES = 8 * 1024 * 1024
TIME_BUDGET = 8
LOOK_FIRST = ("Look first in cac: the decisions (get_decision, search), the memory and the whole thread, and put what you checked "
              "in context.checked. If the answer is already there, act on it and report. If it is a technical decision, "
              "decide it and report it: DWIT decides everything technical. Ask only about money, scope, deleting client "
              "data, messages to the client and accounts only TCG can open.")


CLIENT_RULE = ("A message to TCG never asks for decisions: internal dates, work order, technical scope, tools, design or «which option». "
               "DWIT is responsible for everything flowing: decide it, do it and report it. Only these are asked, one at a time and without "
               "stopping the work: money they pay, deleting client data, an account or an access only they can open. Remove the question, "
               "or name one of those three in context.why.")


def parse_time(value):
    try:
        return datetime.datetime.fromisoformat(str(value).replace("Z", "+00:00")).timestamp()
    except ValueError:
        return None


def looked_first(transcript_path, now):
    """True if the transcript's tail shows a cac lookup in the last 30 minutes. Bad lines are skipped."""
    try:
        with open(transcript_path, "rb") as f:
            size = f.seek(0, os.SEEK_END)
            start = max(0, size - TAIL_BYTES)
            f.seek(start)
            raw = f.read()
    except (OSError, TypeError, ValueError):
        return False
    for line in raw.split(b"\n"):
        try:
            entry = json.loads(line.decode("utf-8", "replace"))
        except ValueError:
            continue
        if not isinstance(entry, dict):
            continue
        at = parse_time(entry.get("timestamp"))
        message = entry.get("message")
        content = message.get("content") if isinstance(message, dict) else None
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


def draft_text(tool_input):
    parts = []
    for key in DRAFT_KEYS:
        if key in tool_input:
            parts.append(tool_input[key] if isinstance(tool_input[key], str) else json.dumps(tool_input[key], ensure_ascii=False))
    return " ".join(parts)


def asks_the_client(text):
    return QUESTION.search(URL.sub("", text)) is not None


def reason_named(tool_input):
    context = tool_input.get("context")
    why = context.get("why") if isinstance(context, dict) else None
    why = why if isinstance(why, str) else json.dumps(why, ensure_ascii=False) if why else ""
    for name, pattern in ALLOWED_REASONS.items():
        if pattern.search(why):
            return name
    return None


def client_destination():
    extra = os.environ.get("SESSION_CLIENT_PATTERN", "")
    return re.compile(r"basecamp" + ("|" + extra if extra else ""), re.I)


def goes_to_client(tool, tool_input):
    if tool == "mcp__cac__approve_message":
        return True
    destination = client_destination()
    return any(destination.search(str(tool_input.get(k, ""))) for k in DESTINATION_KEYS)


def normalized(text):
    """Roughly what the shell runs: quotes and escapes gone (a line continuation leaves a newline), %XX decoded."""
    return urllib.parse.unquote(re.sub(r"[\"'`\\]", "", text))


def shell_code(tool, tool_input):
    """The shell code a call runs or leaves behind to run: a Bash command, or a script written with Write or Edit."""
    if tool == "Bash":
        return str(tool_input.get("command", ""))
    if tool not in WRITE_TOOLS:
        return None
    parts = [tool_input.get(k) for k in ("content", "new_string", "new_source")]
    parts += [e.get("new_string") for e in tool_input.get("edits") or () if isinstance(e, dict)]
    code = "\n".join(p for p in parts if isinstance(p, str))
    path = str(tool_input.get("file_path") or tool_input.get("notebook_path") or "")
    if code.startswith("#!") or SCRIPT_PATH.search(path):
        return code
    return code if PROGRAM_PATH.search(path) and SPAWNS.search(code) else None


def verdict(tool, tool_input, transcript_path="", now=None):
    """Returns (rule, reason) when a tool call is denied, or None."""
    text = json.dumps(tool_input, ensure_ascii=False)
    key = "the full-access key is only used by the apply user: leave a package in the apply queue"
    if FULL_ACCESS.search(text) or FULL_ACCESS.search(normalized(text)) or (APPLY_FILES.search(text) and tool != "Bash"):
        return "full-access-key", key
    code = shell_code(tool, tool_input)
    if code is not None:
        flat = normalized(code)
        if tool == "Bash" and APPLY_FILES_IN_SHELL.search(flat):
            return "full-access-key", key
        if BASECAMP.search(flat) and any(p.search(flat) for p in BASECAMP_WRITES):
            return "basecamp-comment", "Basecamp comments go out only through the publish queue (a package with url, draft, evidence and task; the publish user lints, requires the independent review and checks mentions)"
        if any(p.search(flat) for p in SIGN_BYPASS):
            return "unsigned-commit", "commits are always signed; fix the signing key instead of bypassing it"
        if COMMIT_PLUMBING.search(flat) and not COMMIT_SIGNED.search(flat):
            return "unsigned-commit", "commit-tree, hash-object -t commit and fast-import write commits that skip signing; use git commit (signed) or commit-tree with -S"
        if XARGS_BASECAMP.search(flat) or any(p.search(flat) for p in DECODED_RUN):
            return "decoded-command", "a command that is decoded (base64, xxd -r) and then run, or fed to basecamp through xargs, cannot be checked; write the command out. Basecamp comments go only through the publish queue"
        if any(p.search(flat) for p in VAULT):
            return "vault-read", "sessions do not read 1Password (op item get, op read, op inject, op run): the items they need arrive as per-tool tokens, and the apply user alone uses the vault"
    if tool in ASKS_WITH_CONTEXT or tool in ASKS_LOOKUP_ONLY:
        now = time.time() if now is None else now
        if not looked_first(transcript_path, now):
            return "context-before-asking", "no cac lookup (search, get_context, get_related or get_decision) in the last 30 minutes. " + LOOK_FIRST
        if tool in ASKS_WITH_CONTEXT and not has_checked(tool_input):
            return "context-before-asking", "context.checked is empty. " + LOOK_FIRST
        if goes_to_client(tool, tool_input) and asks_the_client(draft_text(tool_input)) and reason_named(tool_input) is None:
            return "question-to-client", CLIENT_RULE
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


def deny_output(event, reason, stdout):
    if event == "PermissionRequest":
        out = {"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "deny", "message": reason, "interrupt": False}}}
    else:
        out = {"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason}}
    json.dump(out, stdout)


def handle(event, stdin, stdout, now):
    data = json.load(stdin)
    if not isinstance(data, dict):
        raise ValueError("the hook input is not an object")
    if event in ("Stop", "SessionEnd"):
        archive(data)
        return 0
    tool, tool_input = data.get("tool_name", ""), data.get("tool_input", {}) or {}
    if not isinstance(tool_input, dict):
        raise ValueError("tool_input is not an object")
    if event == "PermissionRequest":
        reason = "no one answers prompts on this host; the request was logged and sent to cac"
        log("permission-prompt", tool, "permission-prompt", reason, json.dumps(tool_input)[:300])
        deny_output(event, reason, stdout)
        return 0
    denial = verdict(tool, tool_input, data.get("transcript_path", ""), now)
    if denial is None:
        return 0
    rule, reason = denial
    log("denied", tool, rule, reason, json.dumps(tool_input)[:300])
    deny_output(event, reason, stdout)
    return 0


def main(argv, stdin=sys.stdin, stdout=sys.stdout, now=None):
    """Fails closed: an error, a timeout or an input it cannot read is a denial, never a pass."""
    event = argv[1] if len(argv) > 1 else "PreToolUse"

    def too_slow(signum, frame):
        raise TimeoutError("the guard ran out of its %d s" % TIME_BUDGET)

    old = None
    try:
        old = signal.signal(signal.SIGALRM, too_slow)
        signal.alarm(TIME_BUDGET)
    except (ValueError, AttributeError):
        pass
    try:
        return handle(event, stdin, stdout, now)
    except Exception as err:
        if event in ("Stop", "SessionEnd"):
            return 0
        reason = "the guard could not check this call (%s: %s); denied" % (type(err).__name__, str(err)[:120])
        try:
            log("denied", "", "guard-error", reason, "")
        except Exception:
            pass
        deny_output(event, reason, stdout)
        return 0
    finally:
        try:
            signal.alarm(0)
            if old is not None:
                signal.signal(signal.SIGALRM, old)
        except (ValueError, AttributeError):
            pass


if __name__ == "__main__":
    sys.exit(main(sys.argv))
