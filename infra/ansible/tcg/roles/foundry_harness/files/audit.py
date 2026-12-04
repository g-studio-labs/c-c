#!/usr/bin/env python3
"""Weekly behavior audit, part one: a deterministic extractor. It counts, it does not judge.

Reads the last N days (default 7) of
  - the session transcripts the Stop and SessionEnd hooks copy to SESSION_TRANSCRIPTS/<user>/*.jsonl,
  - the guard denials in SESSION_AUDIT_DIR/denials-*.jsonl,
  - the closed cac requests (GET /api/v1/requests?scope=team&status=closed, with CAC_URL and CAC_TOKEN),
and prints one JSON object with the counts and a few examples of each, for prompts/audit.md to turn into proposals.

  requests            answered with «ya te dije» (or the same in other words), answered with a no, withdrawn
  questions_already_in_cac
                      a question a session asked after a cac lookup whose result already held most of its words
  guard_denials       by rule
  reviewer_falla      a reviewer verdict FALLA, by the cause it names
  usage_limit_stops   transcript lines where the run stopped on Claude's usage limit
  questions_to_client a message published or approved for TCG that asks a question, by the reason named in context.why
                      (money, deleting-client-data, account-or-access, or none: DWIT must not ask TCG for decisions)
  retractions         a session said done and later reopened it (a task moved back, or a «reopened» message)
"""
import datetime
import glob
import json
import os
import re
import sys
import urllib.parse
import urllib.request

ASKS = {"mcp__cac__create_request", "mcp__cac__open_request", "AskUserQuestion"}
LOOKUPS = {"mcp__cac__search", "mcp__cac__get_context", "mcp__cac__get_related", "mcp__cac__get_decision"}
ALREADY_TOLD = re.compile(r"ya te (?:lo )?dije|ya lo (?:dije|dijimos)|ya (?:est[aá]|estaba) (?:escrit[oa]|decidid[oa]|en cac)|i already (?:told|said)", re.I)
VERDICT_FAIL = re.compile(r"^\s*(?:veredicto|verdict)\s*:\s*(?:falla|fail)\b", re.I | re.M)
CAUSE = re.compile(r"^\s*(?:causa|cause)\s*:\s*(.+)$", re.I | re.M)
USAGE_LIMIT = re.compile(r"usage limit reached|limit reached\|\d{9,11}", re.I)
DONE_CLAIM = re.compile(r"estado:\s*listo|status:\s*done|\bdone\b|\blisto\b|\bhecho\b", re.I)
REOPENED = re.compile(r"reabr(?:o|í|imos|ir)|reopen(?:ed|ing)?|me equivoqu|no estaba (?:listo|hecho|terminad[oa])|i was wrong|not actually done", re.I)
OPEN_STATES = {"open", "pending", "in_progress"}
DONE_STATES = {"done", "closed"}
ALLOWED_REASONS = {
    "money": re.compile(r"\bmoney\b|\bpay(?:ment|s|ing)?\b|\bspend|dinero|pago|gasto", re.I),
    "deleting-client-data": re.compile(r"delet|erase|borrar|elimin", re.I),
    "account-or-access": re.compile(r"\baccounts?\b|\baccess|cuenta|acceso", re.I),
}
QUESTION = re.compile(r"[?\u00bf]")
URL = re.compile(r"https?://\S+")
MIN_KEYWORDS, MIN_OVERLAP = 3, 0.6
EXAMPLES = 5


def parse_time(value):
    try:
        return datetime.datetime.fromisoformat(str(value).replace("Z", "+00:00")).timestamp()
    except ValueError:
        return None


def snippet(text, n=160):
    return re.sub(r"\s+", " ", str(text)).strip()[:n]


def read_jsonl(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            lines = f.read().splitlines()
    except OSError:
        return []
    rows = []
    for line in lines:
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if isinstance(row, dict):
            rows.append(row)
    return rows


def blocks(entry):
    message = entry.get("message")
    content = message.get("content") if isinstance(message, dict) else None
    if isinstance(content, str):
        return [{"type": "text", "text": content}]
    return [c for c in content if isinstance(c, dict)] if isinstance(content, list) else []


def result_text(block):
    content = block.get("content")
    if isinstance(content, list):
        return " ".join(str(c.get("text", "")) for c in content if isinstance(c, dict))
    return str(content or "")


def keywords(text):
    return {w for w in re.findall(r"[a-záéíóúñü0-9_]{5,}", text.lower())}


def question_text(name, tool_input):
    if name == "AskUserQuestion":
        return " ".join(str(q.get("question", "")) for q in tool_input.get("questions", []) if isinstance(q, dict))
    body = tool_input.get("body")
    return " ".join([str(tool_input.get("summary", "")), json.dumps(body, ensure_ascii=False) if body else ""])


def asks_the_client(text):
    return QUESTION.search(URL.sub("", text)) is not None


def reason_of(why):
    why = why if isinstance(why, str) else json.dumps(why, ensure_ascii=False) if why else ""
    return next((name for name, pattern in ALLOWED_REASONS.items() if pattern.search(why)), "none")


def scan_published(queue, since):
    """Drafts the publish user posted in the window that ask TCG something. The queue does not record why."""
    found = []
    for path in sorted(glob.glob(os.path.join(queue, "done", "*", "draft.md"))):
        try:
            if os.path.getmtime(path) < since:
                continue
            with open(path, encoding="utf-8", errors="replace") as f:
                text = f.read()
        except OSError:
            continue
        if asks_the_client(text):
            found.append({"where": os.path.basename(os.path.dirname(path)), "reason": "unstated", "question": snippet(text)})
    return found


def scan_transcript(path, since):
    """Findings of one transcript, all of them inside the window."""
    out = {"already_in_cac": [], "falla": [], "usage_limit": [], "retractions": [], "client_questions": []}
    lookups, results, done_claimed, done_tasks = {}, [], False, set()
    for entry in read_jsonl(path):
        at = parse_time(entry.get("timestamp"))
        recent = at is not None and at >= since
        where = {"transcript": "%s/%s" % (os.path.basename(os.path.dirname(path)), os.path.basename(path)), "at": entry.get("timestamp")}
        for b in blocks(entry):
            kind = b.get("type")
            if kind == "tool_result" and b.get("tool_use_id") in lookups:
                results.append(result_text(b))
            elif kind == "tool_use":
                name, tool_input = b.get("name"), b.get("input") or {}
                if name in LOOKUPS:
                    lookups[b.get("id")] = name
                elif name in ASKS and recent:
                    words = keywords(question_text(name, tool_input))
                    if len(words) >= MIN_KEYWORDS and any(len(words & keywords(r)) / len(words) >= MIN_OVERLAP for r in results):
                        out["already_in_cac"].append(dict(where, question=snippet(question_text(name, tool_input))))
                elif name == "mcp__cac__approve_message" and recent:
                    draft = " ".join(str(tool_input.get(k, "")) for k in ("draft", "text", "body", "message", "content"))
                    context = tool_input.get("context")
                    if asks_the_client(draft):
                        out["client_questions"].append(dict(where, reason=reason_of(context.get("why") if isinstance(context, dict) else None), question=snippet(draft)))
                elif name == "mcp__cac__update_task":
                    task, status = tool_input.get("id"), tool_input.get("status")
                    if status in DONE_STATES:
                        done_tasks.add(task)
                    elif status in OPEN_STATES and task in done_tasks:
                        done_tasks.discard(task)
                        if recent:
                            out["retractions"].append(dict(where, how="task moved back to %s" % status, task=task))
            elif kind == "text" and entry.get("type") == "assistant":
                text = b.get("text", "")
                if recent and VERDICT_FAIL.search(text):
                    cause = CAUSE.search(text)
                    out["falla"].append(dict(where, cause=snippet(cause.group(1), 80).lower() if cause else "unspecified"))
                if recent and USAGE_LIMIT.search(text):
                    out["usage_limit"].append(dict(where, text=snippet(text)))
                if recent and done_claimed and REOPENED.search(text):
                    out["retractions"].append(dict(where, how="said it reopened it", text=snippet(text)))
                if DONE_CLAIM.search(text):
                    done_claimed = True
    return out


def fetch_requests(base, token, opener=urllib.request.urlopen):
    rows, cursor = [], ""
    for _ in range(50):
        url = "%s/api/v1/requests?%s" % (base.rstrip("/"), urllib.parse.urlencode({"scope": "team", "status": "closed", "limit": 100, "cursor": cursor}))
        req = urllib.request.Request(url, headers={"Authorization": "Bearer " + token})
        with opener(req, timeout=30) as res:
            page = (json.load(res).get("data") or {})
        rows += page.get("requests") or []
        cursor = page.get("next") or ""
        if not cursor:
            break
    return rows


def count_requests(rows, since):
    out = {"ya_te_dije": [], "rejected": [], "withdrawn": []}
    for r in rows:
        at = parse_time(r.get("answeredAt") or r.get("withdrawnAt"))
        if at is None or at < since:
            continue
        item = {"code": r.get("code"), "summary": snippet(r.get("summary", "")), "at": r.get("answeredAt") or r.get("withdrawnAt")}
        answer = r.get("answer") or {}
        if r.get("status") == "withdrawn":
            out["withdrawn"].append(item)
            continue
        said = " ".join(str(answer.get(k, "")) for k in ("note", "reason", "finalText", "output"))
        if ALREADY_TOLD.search(said):
            out["ya_te_dije"].append(dict(item, answer=snippet(said)))
        elif answer.get("approved") is False or answer.get("works") is False:
            out["rejected"].append(dict(item, answer=snippet(said)))
    return out


def group(items, key):
    counts = {}
    for i in items:
        counts[i[key]] = counts.get(i[key], 0) + 1
    return dict(sorted(counts.items(), key=lambda kv: (-kv[1], kv[0])))


def summarize(items):
    return {"count": len(items), "examples": items[:EXAMPLES]}


def audit(transcripts, audit_dir, requests, now, days=7, published=""):
    since = now - days * 86400
    found = {"already_in_cac": [], "falla": [], "usage_limit": [], "retractions": [], "client_questions": []}
    sessions = 0
    for path in sorted(glob.glob(os.path.join(transcripts, "*", "*.jsonl"))):
        sessions += 1
        for k, v in scan_transcript(path, since).items():
            found[k] += v
    if published:
        found["client_questions"] += scan_published(published, since)
    denials = []
    for path in sorted(glob.glob(os.path.join(audit_dir, "denials-*.jsonl"))):
        denials += [d for d in read_jsonl(path) if (parse_time(d.get("at")) or 0) >= since]
    counted = count_requests(requests, since)
    return {
        "window": {"days": days, "from": datetime.datetime.fromtimestamp(since, datetime.timezone.utc).isoformat(),
                   "to": datetime.datetime.fromtimestamp(now, datetime.timezone.utc).isoformat()},
        "sessions": sessions,
        "requests": {k: summarize(v) for k, v in counted.items()},
        "questions_already_in_cac": summarize(found["already_in_cac"]),
        "guard_denials": {"total": len(denials), "by_rule": group([dict(d, rule=d.get("rule") or d.get("reason", "unknown")) for d in denials], "rule"),
                          "examples": [{"rule": d.get("rule"), "user": d.get("user"), "detail": snippet(d.get("detail", ""), 120)} for d in denials[:EXAMPLES]]},
        "reviewer_falla": {"count": len(found["falla"]), "by_cause": group(found["falla"], "cause"), "examples": found["falla"][:EXAMPLES]},
        "usage_limit_stops": summarize(found["usage_limit"]),
        "retractions": summarize(found["retractions"]),
        "questions_to_client": {"count": len(found["client_questions"]), "by_reason": group(found["client_questions"], "reason"), "examples": found["client_questions"][:EXAMPLES]},
    }


def main(argv, env=os.environ, now=None, fetch=fetch_requests, out=sys.stdout):
    days = int(argv[argv.index("--days") + 1]) if "--days" in argv else 7
    root = env.get("SESSION_ROOT") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    shared = env.get("SESSION_SHARED", root + "/shared")
    requests, note = [], None
    if env.get("CAC_TOKEN"):
        try:
            requests = fetch(env.get("CAC_URL", "https://cac.guz-studio.dev"), env["CAC_TOKEN"])
        except (OSError, ValueError) as err:
            note = "cac requests not read: %s" % err
    else:
        note = "CAC_TOKEN missing: the request counts are empty"
    report = audit(env.get("SESSION_TRANSCRIPTS", shared + "/transcripts"), env.get("SESSION_AUDIT_DIR", shared + "/audit"), requests,
                   datetime.datetime.now(datetime.timezone.utc).timestamp() if now is None else now, days,
                   env.get("SESSION_PUBLISH_QUEUE", shared + "/publish-queue"))
    if note:
        report["notes"] = [note]
    json.dump(report, out, ensure_ascii=False, indent=1)
    out.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
