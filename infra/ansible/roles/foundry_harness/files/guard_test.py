import datetime
import io
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import guard as g  # noqa: E402

NOW = 1_900_000_000.0


def stamp(seconds_ago):
    return datetime.datetime.fromtimestamp(NOW - seconds_ago, datetime.timezone.utc).isoformat().replace("+00:00", "Z")


def transcript(directory, calls):
    """calls: [(seconds_ago, tool name)] written the way Claude Code writes a transcript."""
    path = os.path.join(directory, "session.jsonl")
    with open(path, "w") as f:
        for ago, name in calls:
            f.write(json.dumps({"type": "assistant", "timestamp": stamp(ago), "message": {"content": [{"type": "text", "text": "x"}, {"type": "tool_use", "id": "t", "name": name, "input": {}}]}}) + "\n")
    return path


def run(event, tool, tool_input, transcript_path="", extra=None):
    with tempfile.TemporaryDirectory() as d:
        os.environ.update(SESSION_STATE_DIR=d + "/state", SESSION_OUTBOX=d + "/outbox", SESSION_AUDIT_DIR=d + "/audit", SESSION_TRANSCRIPTS=d + "/transcripts", USER="tester")
        out = io.StringIO()
        data = {"tool_name": tool, "tool_input": tool_input, "transcript_path": transcript_path}
        data.update(extra or {})
        g.main(["x", event], io.StringIO(json.dumps(data)), out, now=NOW)
        outbox = os.listdir(d + "/outbox") if os.path.isdir(d + "/outbox") else []
        log = ""
        if os.path.exists(d + "/state/denials.jsonl"):
            with open(d + "/state/denials.jsonl") as f:
                log = f.read()
        shared = ""
        if os.path.exists(d + "/audit/denials-tester.jsonl"):
            with open(d + "/audit/denials-tester.jsonl") as f:
                shared = f.read()
        archived = os.listdir(d + "/transcripts/tester") if os.path.isdir(d + "/transcripts/tester") else []
        return (json.loads(out.getvalue()) if out.getvalue() else None), outbox, log, shared, archived


def denied(answer):
    return answer is not None and answer["hookSpecificOutput"]["permissionDecision"] == "deny"


class Guard(unittest.TestCase):
    def test_the_full_access_reference_is_never_read(self):
        for tool, tin in [
            ("Bash", {"command": "op read 'op://vault/supabase_full_access/credential'"}),
            ("Bash", {"command": "cat /etc/acme/apply.env"}),
            ("Read", {"file_path": "/etc/acme/apply.env"}),
            ("Grep", {"pattern": "supabase_full_access"}),
        ]:
            self.assertTrue(denied(run("PreToolUse", tool, tin)[0]), (tool, tin))
        self.assertFalse(denied(run("PreToolUse", "Bash", {"command": "ls /srv/acme/shared/apply-queue"})[0]))

    def test_basecamp_comments_only_through_publish(self):
        for cmd in ["basecamp comments create --body x", "cd x && basecamp --json comment create 1", "BASECAMP=1 basecamp comments create"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        for cmd in ["/srv/acme/shared/tcg-reply/publish.sh https://x draft.md ev.md t --seen now", "basecamp comments list 1", "basecamp search foo"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_commits_are_always_signed(self):
        for cmd in ["git commit --no-gpg-sign -m x", "git -c commit.gpgsign=false commit -m x", "git -c gpg.program=true commit -m x"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        self.assertFalse(denied(run("PreToolUse", "Bash", {"command": "git commit -m 'sign it (x-1)'"})[0]))

    def test_a_permission_prompt_is_denied_logged_and_queued_for_cac(self):
        answer, outbox, log, shared, _ = run("PermissionRequest", "Bash", {"command": "rm -rf build"})
        decision = answer["hookSpecificOutput"]["decision"]
        self.assertEqual(decision["behavior"], "deny")
        self.assertFalse(decision.get("interrupt"))
        self.assertEqual(len(outbox), 1)
        self.assertIn("permission-prompt", log)
        self.assertEqual(json.loads(shared)["rule"], "permission-prompt")

    def test_a_denial_is_logged_with_its_rule_in_the_shared_audit_dir(self):
        _, outbox, log, shared, _ = run("PreToolUse", "Bash", {"command": "git commit --no-gpg-sign"})
        self.assertIn('"kind": "denied"', log)
        self.assertEqual(json.loads(shared)["rule"], "unsigned-commit")
        self.assertEqual(outbox, [])

    def test_stop_and_session_end_copy_the_transcript_to_the_shared_tree(self):
        with tempfile.TemporaryDirectory() as d:
            path = transcript(d, [(10, "mcp__cac__search")])
            for event in ("Stop", "SessionEnd"):
                answer, _, _, _, archived = run(event, "", {}, path, {"session_id": "abc-1"})
                self.assertIsNone(answer)
                self.assertEqual(archived, ["abc-1.jsonl"])


class Seal(unittest.TestCase):
    """Context before asking: a cac lookup in the last 30 minutes and a non-empty context.checked."""

    ASKS = [
        ("mcp__cac__create_request", lambda checked: {"summary": "q", "context": {"checked": checked}}),
        ("mcp__cac__open_request", lambda checked: {"id": "r1", "context": {"checked": checked}}),
        ("AskUserQuestion", lambda checked: {"questions": [], "context": {"checked": checked}}),
    ]

    def ask(self, tool, build, calls, checked):
        with tempfile.TemporaryDirectory() as d:
            return run("PreToolUse", tool, build(checked), transcript(d, calls))[0]

    def test_no_lookup_in_the_transcript_is_denied(self):
        for tool, build in self.ASKS:
            for calls in ([], [(5, "Bash"), (10, "mcp__cac__get_task")]):
                self.assertTrue(denied(self.ask(tool, build, calls, ["decisions, thread"])), (tool, calls))

    def test_a_lookup_older_than_thirty_minutes_is_denied(self):
        for tool, build in self.ASKS:
            self.assertTrue(denied(self.ask(tool, build, [(31 * 60, "mcp__cac__search")], ["decisions"])), tool)

    def test_an_empty_checked_is_denied(self):
        for tool, build in self.ASKS:
            for checked in ([], [""], ["  "], "", "  ", None):
                self.assertTrue(denied(self.ask(tool, build, [(60, "mcp__cac__search")], checked)), (tool, checked))
        for tool, _ in self.ASKS:
            with tempfile.TemporaryDirectory() as d:
                self.assertTrue(denied(run("PreToolUse", tool, {"summary": "q"}, transcript(d, [(60, "mcp__cac__search")]))[0]), tool)

    def test_a_recent_lookup_and_a_filled_checked_is_allowed(self):
        for tool, build in self.ASKS:
            for lookup in ("mcp__cac__search", "mcp__cac__get_context", "mcp__cac__get_related", "mcp__cac__get_decision"):
                self.assertFalse(denied(self.ask(tool, build, [(29 * 60, lookup)], ["decision 1, memory, whole thread"])), (tool, lookup))
            self.assertFalse(denied(self.ask(tool, build, [(60, "mcp__cac__search")], "read the thread")), tool)

    def test_a_missing_transcript_is_denied(self):
        self.assertTrue(denied(run("PreToolUse", "mcp__cac__create_request", {"context": {"checked": ["x"]}}, "/nonexistent.jsonl")[0]))

    def test_the_reason_sends_the_session_to_look_and_to_decide_technical_things(self):
        with tempfile.TemporaryDirectory() as d:
            answer = run("PreToolUse", "mcp__cac__create_request", {"context": {"checked": ["x"]}}, transcript(d, []))[0]
        reason = answer["hookSpecificOutput"]["permissionDecisionReason"]
        for words in ("decisions", "memory", "whole thread", "act on it and report", "decide it and report"):
            self.assertIn(words, reason)

    def test_other_tools_do_not_need_a_lookup(self):
        self.assertFalse(denied(run("PreToolUse", "Bash", {"command": "ls"}, "/nonexistent.jsonl")[0]))
        self.assertFalse(denied(run("PreToolUse", "mcp__cac__send_message", {}, "")[0]))


if __name__ == "__main__":
    unittest.main()
