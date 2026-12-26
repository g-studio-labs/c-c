#!/usr/bin/env python3
"""How well `search` served past agent sessions, read from Claude Code transcripts.

The queries and what they opened are private: write the report outside the repo.

    python3 scripts/agent_search_exam.py ~/.claude/projects/<project> --since 2026-01-01 --out DIR

What counts as "the right result" is a hint, not a fact: a session opened it
right after searching. Check a sample by hand (`sample.md`) before trusting it.
"""

import argparse
import collections
import glob
import json
import os
import random
import re

SEARCH = "mcp__cac__search"
# How many tool calls after a search still count as following from it.
WINDOW = 8
ORG_ERROR = "search needs orgId"
OPENERS = {
    "mcp__cac__get_task": lambda a: [("task", a.get("id"))],
    "mcp__cac__get_task_sources": lambda a: [("task", a.get("taskId"))],
    "mcp__cac__get_related": lambda a: [("task", a.get("id") or a.get("ref"))],
    "mcp__cac__get_doc_page": lambda a: [("page", a.get("pageId"))],
    "mcp__cac__get_doc": lambda a: [("tab", tab_key(a.get("ownerId"), a.get("tab")))],
    "mcp__cac__get_decision": lambda a: [("decision", a.get("id"))],
    "mcp__cac__get_note": lambda a: [("note", a.get("id"))],
    "mcp__cac__get_repo_doc": lambda a: [("repoDoc", a.get("id"))],
    "mcp__cac__get_incident": lambda a: [("incident", a.get("id"))],
}


def tab_key(owner, tab):
    return f"{owner}:{tab}" if owner and tab else None


def result_text(block):
    content = block.get("content")
    if isinstance(content, str):
        return content
    return "".join(part.get("text", "") for part in content or [] if isinstance(part, dict))


def read_calls(path):
    """The tool calls of one transcript, in order, each with its result text."""
    calls, by_id = [], {}
    with open(path, errors="replace") as lines:
        for line in lines:
            try:
                entry = json.loads(line)
            except ValueError:
                continue
            content = (entry.get("message") or {}).get("content")
            if not isinstance(content, list):
                continue
            for block in content:
                if block.get("type") == "tool_use":
                    call = {
                        "name": block["name"],
                        "args": block.get("input") or {},
                        "ts": entry.get("timestamp", ""),
                        "result": "",
                        "error": False,
                    }
                    calls.append(call)
                    by_id[block["id"]] = call
                elif block.get("type") == "tool_result" and block.get("tool_use_id") in by_id:
                    call = by_id[block["tool_use_id"]]
                    call["result"] = result_text(block)
                    call["error"] = bool(block.get("is_error"))
    return calls


def stored_text(text):
    """A result too large for the transcript is saved to a file it names."""
    saved = re.search(r"<persisted-output>.*?saved to: (\S+)", text, re.S)
    if saved:
        try:
            with open(saved.group(1), errors="replace") as f:
                return f.read()
        except OSError:
            pass
    return text


def parsed(call):
    text = stored_text(call["result"])
    try:
        # The file of an MCP result holds its content blocks, not the bare text.
        value = json.loads(text)
        if isinstance(value, list):
            value = json.loads("".join(part.get("text", "") for part in value))
    except ValueError:
        return None
    return value if isinstance(value, dict) else None


def hits_of(body):
    """Every hit with its keys and its 1-based rank inside its own kind."""
    hits = []
    for group in ("tasks", "notes", "docs"):
        ranks = collections.Counter()
        for hit in body.get(group) or []:
            kind = hit.get("kind")
            ranks[kind] += 1
            if kind == "doc" and hit.get("pageId"):
                key = ("page", hit["pageId"])
            elif kind == "doc":
                key = ("tab", tab_key(hit.get("ownerId"), hit.get("tab")))
            else:
                key = (kind, hit.get("id"))
            if key[1]:
                hits.append({"key": key, "rank": ranks[kind], "title": hit.get("title", "")})
    return hits


def task_aliases(sessions):
    """ref and URL forms of a task id, so `get_task proteus-1` matches its hit."""
    aliases = {}
    for calls in sessions:
        for call in calls:
            if call["name"] != "mcp__cac__get_task":
                continue
            body = parsed(call)
            task = (body or {}).get("task") or {}
            if task.get("id"):
                aliases[str(call["args"].get("id", "")).lower()] = task["id"]
                if body.get("ref"):
                    aliases[body["ref"].lower()] = task["id"]
    return aliases


def opened(call, aliases):
    if call["error"]:
        return []
    keys = OPENERS.get(call["name"], lambda _: [])(call["args"])
    out = []
    for kind, value in keys:
        if not value:
            continue
        if kind == "task":
            value = aliases.get(str(value).lower(), value)
        out.append((kind, value))
    return out


def words(query):
    return {w[:5] for w in re.findall(r"\w{3,}", query.lower())}


def judge(calls, at, aliases):
    """What happened after the search at `calls[at]`."""
    call = calls[at]
    query = str(call["args"].get("query", ""))
    row = {"ts": call["ts"], "query": query, "expand": bool(call["args"].get("expand"))}
    if ORG_ERROR in call["result"]:
        return {**row, "outcome": "no-org"}
    if call["error"]:
        return {**row, "outcome": "error"}
    body = parsed(call)
    if body is None:
        return {**row, "outcome": "no-result" if not call["result"] else "unreadable"}
    hits = hits_of(body)
    row["hits"] = [{"kind": h["key"][0], "rank": h["rank"], "title": h["title"]} for h in hits]
    by_key = {h["key"]: h for h in hits}

    for later in calls[at + 1 : at + 1 + WINDOW]:
        if later["name"] == SEARCH:
            break
        for key in opened(later, aliases):
            if key in by_key:
                return {**row, "outcome": "opened", "rank": by_key[key]["rank"],
                        "kind": key[0], "title": by_key[key]["title"]}

    # A miss: a reworded search showed it, the session opened it, this one did
    # not show it and the session had not read it before.
    seen = {key for earlier in calls[:at] for key in opened(earlier, aliases)}
    reworded, shown = False, set()
    for later in calls[at + 1 : at + 1 + WINDOW]:
        if later["name"] == SEARCH:
            if words(query) & words(str(later["args"].get("query", ""))):
                reworded = True
                shown |= {h["key"] for h in hits_of(parsed(later) or {})}
            continue
        for key in opened(later, aliases):
            if key in shown and key not in by_key and key not in seen:
                return {**row, "outcome": "missed", "kind": key[0], "wanted": key[1]}
    if not hits:
        return {**row, "outcome": "empty"}
    return {**row, "outcome": "reworded" if reworded else "unknown"}


def task_orgs(sessions, aliases):
    """The organization of every task the transcripts show."""
    orgs = {}
    for calls in sessions:
        for call in calls:
            body = parsed(call) if call["name"] in ("mcp__cac__get_task", SEARCH) else None
            if not body:
                continue
            for task in [body.get("task"), *(body.get("tasks") or [])]:
                if task and task.get("id") and task.get("orgId"):
                    orgs[task["id"]] = task["orgId"]
    return orgs


def session_orgs(calls, at, aliases, orgs):
    """What the server would know before `calls[at]`: orgs of tasks and spaces opened or claimed."""
    seen = set()
    for call in calls[:at]:
        claim = call["name"] == "mcp__cac__update_task" and call["args"].get("claim")
        named = call["args"].get("spaceId")
        if call["name"] == "mcp__cac__get_context" and named and not call["error"]:
            space = (parsed(call) or {}).get("space") or {}
            if space.get("orgId"):
                seen.add(space["orgId"])
        if call["error"] or not (claim or call["name"] == "mcp__cac__get_task"):
            continue
        task = str(call["args"].get("id", ""))
        org = orgs.get(aliases.get(task.lower(), task))
        if org:
            seen.add(org)
    return seen


def rows_of(sessions, since="", until="9999"):
    aliases = task_aliases(sessions)
    orgs = task_orgs(sessions, aliases)
    for calls in sessions:
        for at, call in enumerate(calls):
            if call["name"] == SEARCH and since <= call["ts"] < until:
                row = judge(calls, at, aliases)
                if row["outcome"] == "no-org":
                    row["session_orgs"] = len(session_orgs(calls, at, aliases, orgs))
                yield row


def length_bucket(query):
    n = len(query.split())
    return "1-3 words" if n <= 3 else "4-5 words" if n <= 5 else "6+ words"


def report(rows):
    total = len(rows)
    outcomes = collections.Counter(r["outcome"] for r in rows)
    found = [r for r in rows if r["outcome"] == "opened"]
    judged = len(found) + outcomes["missed"] + outcomes["empty"]
    lines = [f"searches: {total}"]
    lines += [f"  {name}: {n} ({n * 100 / total:.0f}%)" for name, n in outcomes.most_common()]
    lines.append(f"judged (opened + missed + empty): {judged}")
    for label, top in (("first", 1), ("top 3", 3), ("anywhere", 99)):
        n = sum(r["rank"] <= top for r in found)
        lines.append(f"  right result {label}: {n} ({n * 100 / max(judged, 1):.0f}% of judged)")
    lines.append("by query length (right result anywhere / judged):")
    for bucket in ("1-3 words", "4-5 words", "6+ words"):
        mine = [r for r in rows if length_bucket(r["query"]) == bucket]
        ok = sum(r["outcome"] == "opened" for r in mine)
        out_of = ok + sum(r["outcome"] in ("missed", "empty") for r in mine)
        lines.append(f"  {bucket}: {ok}/{out_of} ({ok * 100 / max(out_of, 1):.0f}%)")
    lost = collections.Counter(min(r.get("session_orgs", 0), 2) for r in rows if r["outcome"] == "no-org")
    if lost:
        lines.append("searches without an org, by what the session had touched before:")
        lines += [f"  {label}: {lost[n]}" for n, label in
                  ((1, "one org (resolved)"), (0, "nothing opened (needs a single org)"), (2, "two orgs (still asks)"))]
    return "\n".join(lines) + "\n"


def sample(rows, per_outcome, seed=771):
    pick = random.Random(seed)
    lines = []
    for outcome in ("opened", "missed", "empty", "reworded", "unknown"):
        mine = [r for r in rows if r["outcome"] == outcome]
        for r in pick.sample(mine, min(per_outcome, len(mine))):
            lines.append(f"## {outcome} · {r['ts'][:16]} · {r['query']}")
            if outcome == "opened":
                lines.append(f"opened {r['kind']} rank {r['rank']}: {r['title']}")
            if outcome == "missed":
                lines.append(f"wanted {r['kind']} {r['wanted']}")
            lines += [f"- {h['kind']} {h['rank']}: {h['title']}" for h in r.get("hits", [])[:12]]
    return "\n".join(lines) + "\n"


def main():
    args = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    args.add_argument("projects", nargs="+", help="folders with *.jsonl transcripts")
    args.add_argument("--since", default="")
    args.add_argument("--until", default="9999")
    args.add_argument("--out", required=True, help="private folder for rows.json, report.txt, sample.md")
    args.add_argument("--sample", type=int, default=10)
    opt = args.parse_args()

    paths = sorted(p for d in opt.projects for p in glob.glob(os.path.join(d, "*.jsonl")))
    rows = list(rows_of([read_calls(p) for p in paths], opt.since, opt.until))
    if not rows:
        raise SystemExit("no searches in that range")
    os.makedirs(opt.out, exist_ok=True)
    text = report(rows)
    for name, body in (("rows.json", json.dumps(rows, ensure_ascii=False)),
                       ("report.txt", text), ("sample.md", sample(rows, opt.sample))):
        with open(os.path.join(opt.out, name), "w") as out:
            out.write(body)
    print(text, end="")


if __name__ == "__main__":
    main()
