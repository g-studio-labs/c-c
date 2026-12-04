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

# The item's name. In prose (a cac comment or handoff, a document written to disk) the phrase «the full-access key» is not
# a secret, so only the identifier form counts there; a command or a script keeps the wide pattern (op item get
# supabase-full-access), and an op:// reference is caught in both.
FULL_ACCESS_WIDE = re.compile(os.environ.get("SESSION_FULL_ACCESS_PATTERN", "full[_ -]?access"), re.I)
FULL_ACCESS = re.compile(os.environ.get("SESSION_FULL_ACCESS_PATTERN", "full_?access"), re.I)
FULL_ACCESS_REF = re.compile(r"op://\S*full[_ -]?access", re.I)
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

# Shapes of real secrets, denied everywhere, test files included: a test uses invented values (sbp_invented, op://v/i/c).
SECRET_SHAPES = [
    re.compile(r"sbp_[0-9a-f]{40}(?![0-9a-f])"),
    re.compile(r"ops_eyJ[A-Za-z0-9+/=_-]{16,}"),
    re.compile(r"sk-ant-oat[0-9]*-[A-Za-z0-9_-]{30,}"),
    re.compile(r"gh[pousr]_[A-Za-z0-9]{36,}"),
    re.compile(r"-----BEGIN(?: [A-Z]+)* PRIVATE KEY-----"),
    re.compile(r"(?:^|[/\s=:~])\.(?:config|cache)/op(?:/|$|[\s'\"\\])|(?:^|[/\s=:~])\.op/|\.claude/\.credentials\.json"),
]
OP_REFERENCE = re.compile(r"op://([^/'\"\n]+)/([^/'\"\n]+)/([^\s'\"]+)")
PLACEHOLDER_VAULTS = {"x", "v", "vault", "invented", "example", "test", "fake", "demo", "acme"}
TEST_FILE = re.compile(r"(?:_test\.py|(?:^|/)test_[^/]*\.py|\.test\.[^/]+)$")
HEREDOC = re.compile(r"^(?P<head>[^\n]*<<-?\s*(?P<q>['\"]?)(?P<tag>\w+)(?P=q)[^\n]*)\n(?P<body>.*?)\n[ \t]*(?P=tag)[ \t]*$", re.M | re.S)
SCRIPT_PATH = re.compile(r"(?:\.(?:sh|bash|zsh|ksh)|(?:^|/)(?:Makefile|justfile|[^./]+))$")
SHEBANG = re.compile(r"\s*#!([^\n]*)")
PYTHON = re.compile(r"python[\d.]*")
# Only these commands write a heredoc without running it.
HEREDOC_WRITERS = {"cat", "tee"}
# env options that take no separate value; any other option could leave its value where the interpreter goes.
ENV_FLAGS = {"-S", "-i", "-", "--ignore-environment"}
# The head of a heredoc may only redirect it into a file: anything chained or piped could run the body.
CHAINING = re.compile(r"[|;&`(]|\$\(")
OUTSIDE_TESTS = {"opt", "shared", "etc"}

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


def is_test_file(path):
    """A test file inside the session tree (a path outside it, or one that climbs out with .., never counts)."""
    if not path or not os.path.isabs(path):
        return False
    path = os.path.normpath(path)
    root = os.path.normpath(ROOT)
    if not path.startswith(root + os.sep):
        return False
    parts = path[len(root) + 1:].split(os.sep)
    if parts[0] in OUTSIDE_TESTS:
        return False
    return TEST_FILE.search(path) is not None or "tests" in parts[:-1]


def shell_shebang(code):
    """Any interpreter that is not python makes a file a script (#!/bin/busybox sh, #!/usr/bin/env -S x=1 sh).

    The interpreter word decides, not the line: a python mention elsewhere on it proves nothing. env's assignments and
    -S/-i are skipped; any other env option makes it a script (-u python3 sh would run sh)."""
    m = SHEBANG.match(code)
    if not m:
        return False
    words = m.group(1).split()
    if words and os.path.basename(words[0]) == "env":
        rest = words[1:]
        while rest and (rest[0] in ENV_FLAGS or ("=" in rest[0] and not rest[0].startswith("-"))):
            rest = rest[1:]
        if rest and rest[0].startswith("-"):
            return True
        words = rest
    return not (words and PYTHON.fullmatch(os.path.basename(words[0])))


def is_script(path, code):
    return SCRIPT_PATH.search(path) is not None or shell_shebang(code)


def written_path(tool_input):
    return str(tool_input.get("file_path") or tool_input.get("notebook_path") or "")


def redirect_targets(head):
    found = re.findall(r">>?\s*([^\s;|&<>]+)", head)
    for operands in re.findall(r"\btee((?:\s+[^\s;|&<>]+)*)", head):
        found += [w for w in operands.split() if not w.startswith("-")]
    return [t for t in found if t.strip("\"'") != "/dev/null"]


def without_test_file_heredocs(command):
    """The command with the body of every heredoc removed that only writes test data into a test file inside the tree.

    Only when the call is that one write and nothing else: any command before or after the heredoc could run the file
    (sh tests/a_*.py, a loop, find -exec). The body also stays when the head is not cat or tee (sh > x_test.py would run
    it), when the tag is unquoted (the shell expands $(...) in the body), when the head ends in a backslash (bash reads
    the next line as command), when a file is a script, when the body starts as one, or when the head chains or pipes."""
    def drop(m):
        head = re.sub(r"\d*>&\d+", "", m.group("head"))
        targets = [t.strip("\"'") for t in redirect_targets(head)]
        alone = not (command[:m.start()] + command[m.end():]).strip()
        writer = head.split()[0] in HEREDOC_WRITERS
        quoted = m.group("q") and not m.group("head").rstrip().endswith("\\")
        data = (quoted and targets and all(is_test_file(t) and not is_script(t, "") for t in targets) and not shell_shebang(m.group("body")) and writer
                and not CHAINING.search(re.sub(r"<<-?\s*['\"]?\w+['\"]?", "", head)) and alone)
        return m.group("head") + "\n" if data else m.group(0)
    return HEREDOC.sub(drop, command)


def secret_shape(text):
    for candidate in (text, normalized(text)):
        if any(p.search(candidate) for p in SECRET_SHAPES):
            return True
        for vault, _, _ in OP_REFERENCE.findall(candidate):
            if not (set(vault) & set("{$<>") or vault.strip().lower() in PLACEHOLDER_VAULTS):
                return True
    return False


def shell_code(tool, tool_input):
    """The shell code a call runs or leaves behind to run: a Bash command, or a script written with Write or Edit."""
    if tool == "Bash":
        return str(tool_input.get("command", ""))
    if tool not in WRITE_TOOLS:
        return None
    code = written_code(tool_input)
    return code if code.startswith("#!") or SCRIPT_PATH.search(written_path(tool_input)) else None


def written_code(tool_input):
    parts = [tool_input.get(k) for k in ("content", "new_string", "new_source")]
    parts += [e.get("new_string") for e in tool_input.get("edits") or () if isinstance(e, dict)]
    return "\n".join(p for p in parts if isinstance(p, str))


def verdict(tool, tool_input, transcript_path="", now=None):
    """Returns (rule, reason) when a tool call is denied, or None."""
    text = json.dumps(tool_input, ensure_ascii=False)
    if secret_shape(text):
        return "secret-shape", "this looks like a real secret (a token, a private key, an op:// reference or the path of a credential cache); use an invented value in a test and never write a real one"
    if tool in WRITE_TOOLS and is_test_file(written_path(tool_input)) and not is_script(written_path(tool_input), written_code(tool_input)):
        return None
    if tool == "Bash" and "<<" in str(tool_input.get("command", "")):
        tool_input = dict(tool_input, command=without_test_file_heredocs(str(tool_input["command"])))
        text = json.dumps(tool_input, ensure_ascii=False)
    key = "the full-access key is only used by the apply user: leave a package in the apply queue"
    prose = tool.startswith("mcp__") or (tool in WRITE_TOOLS and shell_code(tool, tool_input) is None)
    pattern = FULL_ACCESS if prose else FULL_ACCESS_WIDE
    named = pattern.search(text) or pattern.search(normalized(text)) or FULL_ACCESS_REF.search(normalized(text))
    if named or (APPLY_FILES.search(text) and tool != "Bash" and not tool.startswith("mcp__")):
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
