import io
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fleet_guard as g  # noqa: E402


def run(event, tool, tool_input):
    with tempfile.TemporaryDirectory() as d:
        os.environ["FLEET_STATE_DIR"] = d + "/state"
        os.environ["FLEET_OUTBOX"] = d + "/outbox"
        out = io.StringIO()
        g.main(["x", event], io.StringIO(json.dumps({"tool_name": tool, "tool_input": tool_input})), out)
        outbox = os.listdir(d + "/outbox") if os.path.isdir(d + "/outbox") else []
        log = ""
        if os.path.exists(d + "/state/denials.jsonl"):
            with open(d + "/state/denials.jsonl") as f:
                log = f.read()
        return (json.loads(out.getvalue()) if out.getvalue() else None), outbox, log


def denied(answer):
    return answer is not None and answer["hookSpecificOutput"]["permissionDecision"] == "deny"


class Guard(unittest.TestCase):
    def test_the_full_access_reference_is_never_read(self):
        for tool, tin in [
            ("Bash", {"command": "op read 'op://vault/supabase_full_access/credential'"}),
            ("Bash", {"command": "cat /etc/fleet/apply.env"}),
            ("Read", {"file_path": "/etc/fleet/apply.env"}),
            ("Grep", {"pattern": "supabase_full_access"}),
        ]:
            self.assertTrue(denied(run("PreToolUse", tool, tin)[0]), (tool, tin))
        self.assertFalse(denied(run("PreToolUse", "Bash", {"command": "ls /srv/fleet/shared/apply-queue"})[0]))

    def test_basecamp_comments_only_through_publish(self):
        for cmd in ["basecamp comments create --body x", "cd x && basecamp --json comment create 1", "BASECAMP=1 basecamp comments create"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        for cmd in ["/srv/fleet/shared/tcg-reply/publish.sh https://x draft.md ev.md t --seen now", "basecamp comments list 1", "basecamp search foo"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_commits_are_always_signed(self):
        for cmd in ["git commit --no-gpg-sign -m x", "git -c commit.gpgsign=false commit -m x"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        self.assertFalse(denied(run("PreToolUse", "Bash", {"command": "git commit -m 'sign it (x-1)'"})[0]))

    def test_a_permission_prompt_is_denied_logged_and_queued_for_cac(self):
        answer, outbox, log = run("PermissionRequest", "Bash", {"command": "rm -rf build"})
        decision = answer["hookSpecificOutput"]["decision"]
        self.assertEqual(decision["behavior"], "deny")
        self.assertFalse(decision.get("interrupt"))
        self.assertEqual(len(outbox), 1)
        self.assertIn("permission-prompt", log)

    def test_a_denial_is_logged(self):
        _, outbox, log = run("PreToolUse", "Bash", {"command": "git commit --no-gpg-sign"})
        self.assertIn('"kind": "denied"', log)
        self.assertEqual(outbox, [])


if __name__ == "__main__":
    unittest.main()
