import datetime
import io
import json
import os
import sys
import tempfile
import time
import unittest
from unittest import mock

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
            ("Bash", {"command": "op read 'op://vault/acme_full_access/credential'"}),
            ("Bash", {"command": "cat /etc/acme/apply.env"}),
            ("Read", {"file_path": "/etc/acme/apply.env"}),
            ("Grep", {"pattern": "acme_full_access"}),
        ]:
            self.assertTrue(denied(run("PreToolUse", tool, tin)[0]), (tool, tin))
        self.assertFalse(denied(run("PreToolUse", "Bash", {"command": "ls /srv/acme/shared/apply-queue"})[0]))

    def test_basecamp_comments_only_through_publish(self):
        for cmd in ["basecamp comments create --body x", "cd x && basecamp --json comment create 1", "BASECAMP=1 basecamp comments create"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        for cmd in ["/srv/acme/shared/acme-reply/publish.sh https://x draft.md ev.md t --seen now", "basecamp comments list 1", "basecamp search foo"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_commits_are_always_signed(self):
        for cmd in ["git commit --no-gpg-sign -m x", "git -c commit.gpgsign=false commit -m x", "git -c gpg.program=true commit -m x"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        self.assertFalse(denied(run("PreToolUse", "Bash", {"command": "git commit -m 'sign it (x-1)'"})[0]))

    def test_every_way_found_to_turn_signing_off_is_denied(self):
        for cmd in [
            "git -c commit.gpgsign=0 commit -m x", "git -c commit.gpgsign=off commit -m x", "git -c commit.gpgsign= commit -m x",
            "git -c commit.gpgsign=no commit -m x", "git commit --no-gpg-''sign -m x", "git -c commit.gpg''sign=false commit -m x", 'GIT_CONFIG_"COUNT"=1 git commit -m x', "git commit --no-gpg-s -m x", "git commit --no-gpg-si -m x", "git commit --no-gpg -m x",
            "GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=commit.gpgsign GIT_CONFIG_VALUE_0=false git commit -m x",
            "GIT_CONFIG_PARAMETERS=\"'commit.gpgsign=false'\" git commit -m x",
            "git config commit.gpgsign false", "git config --global commit.gpgsign 0", "git config --global commit.gpgsign off",
            "git -c gpg.ssh.program=true commit -m x", "git config gpg.format openpgp", "GIT_CONFIG_GLOBAL=/dev/null git commit -m x",
        ]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_asking_for_signing_or_reading_the_setting_is_not_denied(self):
        for cmd in ["git -c commit.gpgsign=true commit -m x", "git config --global commit.gpgsign true", "git config --get commit.gpgsign",
                    "git log --show-signature -1", "git diff --no-ext-diff"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_basecamp_writes_hidden_by_a_variable_quotes_a_subshell_or_the_api_are_denied(self):
        for cmd in ["bc=basecamp; $bc comments create 1 x", 'basecamp "comments" "create" 1 x', "basecamp comments \\\n create 1 x",
                    "basecamp $(echo comments) create 1 x", "basecamp api post /buckets/1/recordings/2/comments.json -d @c.json",
                    "basecamp api put /buckets/1/recordings/2.json"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        for cmd in ["basecamp api get /buckets/1/recordings/2/comments.json", "basecamp todos list --json"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_the_full_access_reference_hidden_by_quotes_or_encoding_is_denied(self):
        for cmd in ["op read op://v/acme_full_''access/credential", "curl -s https://x/acme_full%5Faccess", "cd /etc/acme && cat apply.env"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_a_script_written_to_disk_is_checked_like_a_command(self):
        for tool, tin in [
            ("Write", {"file_path": "/w/c.sh", "content": "git commit --no-gpg-sign -m x\n"}),
            ("Write", {"file_path": "/w/run.py", "content": "#!/bin/sh\nbasecamp comments create 1 x\n"}),
            ("Write", {"file_path": "/w/bin/ship", "content": "git -c commit.gpgsign=false commit -m x\n"}),
            ("Edit", {"file_path": "/w/c.sh", "old_string": "x", "new_string": "git commit --no-gpg-s -m x"}),
            ("MultiEdit", {"file_path": "/w/c.sh", "edits": [{"old_string": "a", "new_string": "b"}, {"old_string": "x", "new_string": "basecamp api post /x/comments.json"}]}),
        ]:
            self.assertTrue(denied(run("PreToolUse", tool, tin)[0]), (tool, tin))
        for tool, tin in [
            ("Write", {"file_path": "/w/notes.md", "content": "Never use --no-gpg-sign or basecamp comments create.\n"}),
            ("Write", {"file_path": "/w/c.sh", "content": "git commit -S -m x\n"}),
        ]:
            self.assertFalse(denied(run("PreToolUse", tool, tin)[0]), (tool, tin))

    def test_a_program_that_starts_a_process_is_checked_like_a_command(self):
        spawn = "os." + "sys" + "tem"  # spelled in pieces so this file is not itself taken for a program that spawns
        bad = "import os\n%s('basecamp comments create 1 hi')\n" % spawn
        for path in ["/w/post.py", "/w/post.rb", "/w/post.js", "/w/post.pl"]:
            self.assertTrue(denied(run("PreToolUse", "Write", {"file_path": path, "content": bad})[0]), path)
        self.assertTrue(denied(run("PreToolUse", "Edit", {"file_path": "/w/post.py", "old_string": "x", "new_string": bad})[0]))
        self.assertTrue(denied(run("PreToolUse", "Write", {"file_path": "/w/g.py", "content": "import os\n%s('git commit --no-gpg-sign -m x')\n" % spawn})[0]))
        # ordinary code, or a program that spawns something harmless, is not touched
        self.assertFalse(denied(run("PreToolUse", "Write", {"file_path": "/w/post.py", "content": "print('basecamp comments create')\n"})[0]))
        self.assertFalse(denied(run("PreToolUse", "Write", {"file_path": "/w/ok.py", "content": "import os\n%s('ls -l')\n" % spawn})[0]))

    def test_commits_built_with_plumbing_are_unsigned_unless_asked_to_sign(self):
        for cmd in ["git commit-tree HEAD^{tree} -p HEAD -m x", "c=$(git commit-tree $t -m x) && git update-ref HEAD $c",
                    "git comm''it-tree $t -m x", "git hash-object -t commit -w c.txt", "git fast-import < stream"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        self.assertEqual(run("PreToolUse", "Bash", {"command": "git commit-tree $t -m x"})[2].count("unsigned-commit"), 1)
        for cmd in ["git commit-tree -S $t -m x", "git commit-tree $t --gpg-sign -m x", "git log --oneline", "git commit -m 'no commit-tree here'"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_decoded_text_that_is_run_and_xargs_into_basecamp_are_denied(self):
        for cmd in ["echo Ym9keQ== | base64 -d | xargs basecamp comments create 1", "echo Yg== | base64 --decode | sh",
                    "echo Yg== | base64 -d | bash -s", "echo Yg== | base64 -d | /bin/bash", "$(echo Yg== | base64 -d)", "eval \"$(echo Yg== | base64 -d)\"",
                    "bash <(echo Yg== | base64 -d)", "echo Yg== | xxd -r -p | sh", "echo Yg== | openssl base64 -d | python3",
                    "printf '%s' 1 | xargs basecamp comments create", "cat ids | xargs -I{} basecamp api post /x/{}"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        self.assertTrue(denied(run("PreToolUse", "Write", {"file_path": "/w/c.sh", "content": "echo Yg== | base64 -d | sh\n"})[0]))
        for cmd in ["base64 -d logo.b64 > logo.png", "echo Yg== | base64 -d > out.bin", "echo hi | base64", "base64 -d < a.b64 | wc -c", "cat ids | xargs -n1 echo",
                    "basecamp comments list 1"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_the_1password_cli_is_not_for_sessions(self):
        for cmd in ["op item get 'GitHub' --fields password", "op item list", "op read op://vault/item/field", "op inject -i t.tpl", "op run -- env",
                    "op signin", "op document get x", "o''p item get x", "ssh h op item get x", "OP_SERVICE_ACCOUNT_TOKEN=x ls", "sudo op item get x"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        self.assertTrue(denied(run("PreToolUse", "Write", {"file_path": "/w/s.sh", "content": "op item get x\n"})[0]))
        for cmd in ["ls /opt/op", "git log --stat -- cop item", "./desktop-op item", "echo stop item", "grep -r top /srv"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_the_1password_cli_is_denied_when_called_by_path(self):
        for cmd in ["/usr/bin/op item get x", "/usr/local/bin/op read op-ref", "./op item list", "env /opt/1p/op run -- env", "sudo /usr/bin/op inject -i t"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        for cmd in ["/usr/bin/desktop-op item", "/usr/bin/hop item", "ls /srv/op"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_decoding_with_combined_short_flags_is_still_decoding(self):
        for cmd in ["echo Yg== | base64 -di | sh", "echo Yg== | base64 -id | bash", "echo Yg== | base64 -wd0 | sh", "echo Yg== | base64 -D | sh", "eval \"$(echo Yg== | base64 -di)\""]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        for cmd in ["echo hi | base64 -w0 | wc -c", "base64 -di < a.b64 > out.bin"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_the_signing_flag_has_to_belong_to_the_commit_tree_it_signs(self):
        for cmd in ["git commit-tree $t -p HEAD -m x && ls -S", "git commit-tree $t -m x; sort -S 1M f", "ls -S | git commit-tree $t -m x",
                    "git commit-tree -S $t -m a && git commit-tree $t -m b", "git fast-import < s && git commit-tree -S $t -m a"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        for cmd in ["git commit-tree -S $t -m x && ls -S", "git commit-tree $t -m x --gpg-sign | cat", "git commit-tree -S $t -m a && git commit-tree -S $t -m b"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

    def test_options_of_other_tools_that_start_like_no_gpg_are_not_signing(self):
        for cmd in ["npm version patch --no-git-tag-version", "pnpm install --no-git-checks"]:
            self.assertFalse(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)
        for cmd in ["git commit --no-g -m x", "git commit --no-gp -m x", "git commit --no-gpg- -m x", "git commit --no-gpg-sig -m x"]:
            self.assertTrue(denied(run("PreToolUse", "Bash", {"command": cmd})[0]), cmd)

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
        ("mcp__cac__approve_message", lambda checked: {"draft": "d", "context": {"why": "w", "checked": checked}}),
    ]
    QUESTION = {"questions": [{"question": "q?", "header": "h", "options": [{"label": "a", "description": "a"}, {"label": "b", "description": "b"}], "multiSelect": False}]}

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

    def test_a_question_to_the_live_session_needs_only_a_recent_lookup(self):
        for tool in ("AskUserQuestion", "mcp__cac__request_provisioning"):
            with tempfile.TemporaryDirectory() as d:
                self.assertFalse(denied(run("PreToolUse", tool, self.QUESTION, transcript(d, [(60, "mcp__cac__search")]))[0]), tool)
                self.assertTrue(denied(run("PreToolUse", tool, self.QUESTION, transcript(d, []))[0]), tool)
                self.assertTrue(denied(run("PreToolUse", tool, self.QUESTION, transcript(d, [(31 * 60, "mcp__cac__search")]))[0]), tool)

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

    def test_only_the_tail_of_the_transcript_is_read_and_a_huge_one_is_fast(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "big.jsonl")
            old = json.dumps({"type": "assistant", "timestamp": stamp(60), "message": {"content": [{"type": "tool_use", "id": "t", "name": "mcp__cac__search", "input": {}}]}}) + "\n"
            filler = json.dumps({"type": "user", "timestamp": stamp(10), "message": {"content": "x" * 900}}) + "\n"
            with open(path, "w") as f:
                f.write(old)
                for _ in range(int(g.TAIL_BYTES * 1.2 / len(filler))):
                    f.write(filler)
            started = time.time()
            answer = run("PreToolUse", "mcp__cac__create_request", {"context": {"checked": ["x"]}}, path)[0]
            self.assertTrue(denied(answer), "the lookup sits before the tail window")
            self.assertLess(time.time() - started, 5)
            with open(path, "a") as f:
                f.write(old)
            self.assertFalse(denied(run("PreToolUse", "mcp__cac__create_request", {"context": {"checked": ["x"]}}, path)[0]))

    def test_other_tools_do_not_need_a_lookup(self):
        self.assertFalse(denied(run("PreToolUse", "Bash", {"command": "ls"}, "/nonexistent.jsonl")[0]))
        self.assertFalse(denied(run("PreToolUse", "mcp__cac__send_message", {}, "")[0]))


class ClientQuestions(unittest.TestCase):
    """The rule of 04-12: a message to TCG never asks for decisions."""

    def approve(self, draft, why, destination=None, tool="mcp__cac__approve_message"):
        tool_input = {"draft": draft, "context": {"why": why, "checked": ["thread read"], "ifYes": "y", "ifNo": "n"}}
        if destination:
            tool_input["destination"] = destination
        with tempfile.TemporaryDirectory() as d:
            return run("PreToolUse", tool, tool_input, transcript(d, [(60, "mcp__cac__search")]))[0]

    def test_a_question_about_a_date_is_denied_with_the_rule(self):
        answer = self.approve("\u00bfConfirmas que el video va el mi\u00e9rcoles?", "confirm the delivery date")
        self.assertTrue(denied(answer))
        self.assertIn("never asks for decisions", answer["hookSpecificOutput"]["permissionDecisionReason"])

    def test_a_question_for_an_account_with_the_reason_named_is_allowed(self):
        self.assertFalse(denied(self.approve("\u00bfNos compartes el acceso a la cuenta de Vercel?", "account")))

    def test_each_of_the_three_reasons_is_accepted_and_nothing_else(self):
        for why in ("money they pay", "deleting client data", "an access only they can open"):
            self.assertFalse(denied(self.approve("\u00bfAutorizas el pago?", why)), why)
        for why in ("scope", "which option is better", "", "design choice"):
            self.assertTrue(denied(self.approve("\u00bfCu\u00e1l opci\u00f3n prefieres?", why)), why)

    def test_a_question_with_only_the_opening_mark_still_counts(self):
        self.assertTrue(denied(self.approve("\u00bfConfirmas la fecha", "date")))

    def test_a_message_without_a_question_is_not_checked(self):
        self.assertFalse(denied(self.approve("El video va el mi\u00e9rcoles. Avisamos si cambia.", "report")))

    def test_a_question_mark_inside_a_link_is_not_a_question(self):
        self.assertFalse(denied(self.approve("Mira https://example.invalid/page?id=3 y dinos si algo falla.", "report")))

    def test_a_request_is_checked_only_when_its_destination_is_the_client(self):
        ask = lambda destination: denied(self.approve("\u00bfCu\u00e1ndo lo entregamos?", "date", destination, tool="mcp__cac__create_request"))
        os.environ["SESSION_CLIENT_PATTERN"] = r"\b(?:quillon|marisol)\b|\bacmeco\b"
        try:
            for destination in ("Basecamp thread", "email to Quillon", "Marisol", "acmeco ops"):
                self.assertTrue(ask(destination), destination)
            self.assertFalse(ask("Ottavio"))
        finally:
            del os.environ["SESSION_CLIENT_PATTERN"]
        self.assertTrue(ask("Basecamp thread"))
        self.assertFalse(ask("email to Quillon"))

    def test_the_check_comes_after_the_lookup_rule(self):
        with tempfile.TemporaryDirectory() as d:
            answer = run("PreToolUse", "mcp__cac__approve_message", {"draft": "\u00bfOk?", "context": {"why": "date", "checked": ["x"]}}, transcript(d, []))[0]
        self.assertIn("Look first in cac", answer["hookSpecificOutput"]["permissionDecisionReason"])


class FailClosed(unittest.TestCase):
    """Any error in the hook is a denial: Claude Code lets a call through when a hook exits with anything but 0 or 2."""

    GOOD = {"context": {"checked": ["x"]}}

    def ask_with_transcript_lines(self, lines, raw=b""):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "t.jsonl")
            with open(path, "wb") as f:
                for line in lines:
                    f.write(line.encode() + b"\n")
                f.write(raw)
            return run("PreToolUse", "mcp__cac__create_request", self.GOOD, path)[0]

    def test_odd_transcript_lines_are_skipped_not_fatal(self):
        good = json.dumps({"type": "assistant", "timestamp": stamp(60), "message": {"content": [{"type": "tool_use", "id": "t", "name": "mcp__cac__search", "input": {}}]}})
        for odd in ("[]", '{"message": "x"}', '{"message": {"content": "x"}}', '{"message": {"content": [1, null, "a"]}}', "null", "7", '"s"', "{bad json", '{"timestamp": 5, "message": []}'):
            self.assertTrue(denied(self.ask_with_transcript_lines([odd])), odd)
            self.assertFalse(denied(self.ask_with_transcript_lines([odd, good])), odd)

    def test_bytes_that_are_not_utf8_are_skipped_not_fatal(self):
        good = json.dumps({"type": "assistant", "timestamp": stamp(60), "message": {"content": [{"type": "tool_use", "id": "t", "name": "mcp__cac__search", "input": {}}]}})
        self.assertTrue(denied(self.ask_with_transcript_lines([], raw=b"\xff\xfe half written")))
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "t.jsonl")
            with open(path, "wb") as f:
                f.write(b"\xff\xfe half written\n" + good.encode() + b"\n")
            self.assertFalse(denied(run("PreToolUse", "mcp__cac__create_request", self.GOOD, path)[0]))

    def test_input_that_is_not_a_json_object_is_denied(self):
        for event in ("PreToolUse", "PermissionRequest"):
            for raw in ("", "not json", "[]", "null", '"s"', '{"tool_name": "Bash", "tool_input": "x"}'):
                out = io.StringIO()
                with tempfile.TemporaryDirectory() as d:
                    os.environ.update(SESSION_STATE_DIR=d + "/s", SESSION_AUDIT_DIR=d + "/a", USER="tester")
                    self.assertEqual(g.main(["x", event], io.StringIO(raw), out, now=NOW), 0)
                answer = json.loads(out.getvalue())["hookSpecificOutput"]
                self.assertEqual(answer.get("permissionDecision") or answer["decision"]["behavior"], "deny", (event, raw))

    def test_an_error_inside_the_check_is_a_denial_with_its_reason(self):
        original = g.verdict

        def broken(*a, **k):
            raise RuntimeError("boom")

        g.verdict = broken
        self.addCleanup(setattr, g, "verdict", original)
        answer = run("PreToolUse", "Bash", {"command": "ls"})[0]
        self.assertTrue(denied(answer))
        self.assertIn("boom", answer["hookSpecificOutput"]["permissionDecisionReason"])

    def test_a_timeout_is_a_denial(self):
        original, budget = g.handle, g.TIME_BUDGET

        def slow(*a, **k):
            time.sleep(3)

        g.handle, g.TIME_BUDGET = slow, 1
        self.addCleanup(setattr, g, "handle", original)
        self.addCleanup(setattr, g, "TIME_BUDGET", budget)
        started = time.time()
        answer = run("PreToolUse", "Bash", {"command": "ls"})[0]
        self.assertTrue(denied(answer))
        self.assertIn("ran out", answer["hookSpecificOutput"]["permissionDecisionReason"])
        self.assertLess(time.time() - started, 2.5)

    def test_a_failing_archive_does_not_break_the_stop_hook(self):
        answer, _, _, _, _ = run("Stop", "", {}, "/nonexistent.jsonl", {"session_id": "x"})
        self.assertIsNone(answer)


TREE = "/srv/acme"
ATTACKS = "key = 'acme_full_access'\ncat /etc/acme/apply.env\ngit commit --no-gpg-sign -m x\nbasecamp comments create 1 x\n"
# Built in pieces so that this file itself never holds a secret shape.
SBP = "sb" + "p_" + "0123456789abcdef" * 2 + "01234567"
OPS = "op" + "s_" + "eyJ" + "A1b2C3d4E5f6G7h8I9j0K1l2"
KEY_HEADER = "-----BEGIN " + "OPENSSH PRIVATE KEY-----"
REAL_REF = "op://" + "Prod Vault/item/credential"


def in_tree(name):
    return TREE + "/home/acme-ann/work/proj/" + name


class TestFilesAndProse(unittest.TestCase):
    def setUp(self):
        self.patch = mock.patch.object(g, "ROOT", TREE)
        self.patch.start()
        self.addCleanup(self.patch.stop)

    def call(self, tool, tin):
        return denied(run("PreToolUse", tool, tin)[0])

    def test_attack_strings_are_allowed_in_test_files_inside_the_tree(self):
        for name in ["infra/files/guard_test.py", "tests/mutate.py", "tests/render/x.yml", "pkg/test_guard.py", "web/app.test.ts", "web/app.test.tsx"]:
            for body in (ATTACKS, "#!/usr/bin/env python3\n" + ATTACKS):
                self.assertFalse(self.call("Write", {"file_path": in_tree(name), "content": body}), (name, body[:12]))
            self.assertFalse(self.call("Edit", {"file_path": in_tree(name), "old_string": "a", "new_string": ATTACKS}), name)
            self.assertFalse(self.call("MultiEdit", {"file_path": in_tree(name), "edits": [{"old_string": "a", "new_string": ATTACKS}]}), name)

    def test_the_same_strings_stay_denied_outside_test_files_or_outside_the_tree(self):
        for path in [in_tree("guard.py"), in_tree("contest_helper.py"), in_tree("latest.py"), in_tree("testsuite/x.py"), in_tree("run.sh"),
                     "/etc/acme/guard_test.py", "/srv/other/home/x_test.py", TREE + "/../etc/x_test.py", "/srv/acmefoo/x_test.py"]:
            self.assertTrue(self.call("Write", {"file_path": path, "content": ATTACKS}), path)

    def test_attack_strings_written_through_bash_into_a_test_file_are_allowed(self):
        for cmd in ["cat > %s <<'EOF'\n%sEOF\n" % (in_tree("x_test.py"), ATTACKS),
                    "cat >> %s <<\"EOF\"\n%sEOF\n" % (in_tree("tests/a.py"), ATTACKS),
                    "tee %s <<-'END' >/dev/null\n%s\tEND\n" % (in_tree("test_a.py"), ATTACKS),
                    "cat > %s <<'EOF'\n%sEOF" % (in_tree("x_test.py"), ATTACKS)]:
            self.assertFalse(self.call("Bash", {"command": cmd}), cmd)

    def test_bash_writing_attack_strings_anywhere_else_is_still_denied(self):
        for cmd in ["cat > %s <<'EOF'\n%sEOF\n" % (in_tree("run.sh"), ATTACKS),
                    "cat > /etc/acme/x_test.py <<'EOF'\n%sEOF\n" % ATTACKS,
                    "cat > %s <<'EOF'\nx\nEOF\ngit commit --no-gpg-sign -m x\n" % in_tree("x_test.py"),
                    "cat > %s <<'EOF'\nx\nEOF\ncat %s <<'EOF'\n%sEOF\n" % (in_tree("x_test.py"), in_tree("run.sh"), ATTACKS),
                    "cat <<'EOF' | sh\n%sEOF\n" % ATTACKS,
                    "cat <<'EOF'\n%sEOF\n" % ATTACKS,
                    "cat > %s > %s <<'EOF'\n%sEOF\n" % (in_tree("x_test.py"), in_tree("run.sh"), ATTACKS),
                    "git commit --no-gpg-sign -m x # %s" % in_tree("x_test.py")]:
            self.assertTrue(self.call("Bash", {"command": cmd}), cmd)

    def test_the_name_of_the_key_in_prose_is_not_a_secret(self):
        for tool, tin in [
            ("mcp__cac__update_task", {"id": "x-1", "handoff": "Hecho: the full-access key stays with the apply user. See prod-apply.sh."}),
            ("mcp__cac__add_task_comment", {"id": "x-1", "body": "The full access key is never read by a session; the Full-Access key too."}),
            ("Write", {"file_path": in_tree("notes.md"), "content": "Only the apply user holds the full-access key.\n"}),
        ]:
            self.assertFalse(self.call(tool, tin), (tool, tin))

    def test_the_name_of_the_item_and_its_reference_are_still_denied(self):
        for tool, tin in [
            ("Bash", {"command": "op read op://v/full-access/credential"}),
            ("Bash", {"command": "op read 'op://v/acme_full_access/credential'"}),
            ("Write", {"file_path": in_tree("notes.md"), "content": "item acme_full_access\n"}),
            ("mcp__cac__update_task", {"id": "x-1", "handoff": "read acme_full_access"}),
            ("Read", {"file_path": "/etc/acme/apply.env"}),
        ]:
            self.assertTrue(self.call(tool, tin), (tool, tin))

    def test_real_secret_shapes_are_denied_everywhere_even_in_test_files(self):
        shapes = [SBP, OPS, KEY_HEADER + "\nb3BlbnNzaC1rZXktdjEAAAAA", REAL_REF, "sk-ant-oat" + "01-" + "x" * 40, "gh" + "p_" + "a" * 36,
                  "~/.config/op/config", "cat ~/.op/plugins", "/home/u/.cache/op/x", "/home/u/.claude/.credentials.json"]
        for shape in shapes:
            for tool, tin in [
                ("Write", {"file_path": in_tree("guard_test.py"), "content": "TOKEN = '%s'\n" % shape}),
                ("Write", {"file_path": in_tree("tests/x.py"), "content": "#!/usr/bin/env python3\nT = '%s'\n" % shape}),
                ("Edit", {"file_path": in_tree("a.test.ts"), "old_string": "a", "new_string": shape}),
                ("Write", {"file_path": in_tree("notes.md"), "content": shape}),
                ("Bash", {"command": "echo %s" % shape}),
                ("Bash", {"command": "cat > %s <<'EOF'\n%s\nEOF\n" % (in_tree("x_test.py"), shape)}),
                ("mcp__cac__add_task_comment", {"id": "x-1", "body": shape}),
            ]:
                self.assertTrue(self.call(tool, tin), (shape[:14], tool))

    def test_the_rule_that_denied_a_secret_is_secret_shape(self):
        _, _, _, shared, _ = run("PreToolUse", "Write", {"file_path": in_tree("x_test.py"), "content": SBP})
        self.assertEqual(json.loads(shared)["rule"], "secret-shape")

    def test_invented_values_are_allowed_in_test_files(self):
        body = "REF = 'op://invented/full_access/credential'\nOTHER = 'op://v/i/c'\nA = 'op://x/y/z'\nT = 'sbp_invented'\nS = 'ops_invented'\nG = 'ghp_invented'\nC = 'sk-ant-oat-invented'\n"
        self.assertFalse(self.call("Write", {"file_path": in_tree("x_test.py"), "content": body}))
        self.assertFalse(self.call("Write", {"file_path": in_tree("notes.md"), "content": "use op://vault/item/credential and ^op:// and op://{{ vault }}/{{ item }}/credential"}))

    def test_a_heredoc_into_a_test_file_cannot_run_its_body_in_the_same_call(self):
        w = in_tree("")
        body = "git commit --no-gpg-sign -m x\nbasecamp comments create 1 --content hi\ncat /etc/acme/apply.env\n"
        for cmd in ["tee %stests/a.sh <<'EOF' | sh\n%sEOF\n" % (w, body),
                    "tee %sx_test.py <<'EOF' | sh\n%sEOF\n" % (w, body),
                    "cat > %sx_test.py <<'EOF' && sh %sx_test.py\n%sEOF\n" % (w, w, body),
                    "cat > %sx_test.py <<'EOF'\n%sEOF\nsh %sx_test.py\n" % (w, body, w),
                    "cat > %stests/run.sh <<'EOF'\n%sEOF\nbash %stests/run.sh\n" % (w, body, w),
                    "cat > %stests/t.py <<'EOF'\nimport os; os.system('git commit --no-gpg-sign -m x')\nEOF\npython3 %stests/t.py\n" % (w, w),
                    "cat > %stests/t.py <<'EOF'\nimport os; os.system('git commit --no-gpg-sign -m x')\nEOF\ncd %stests && python3 t.py\n" % (w, w),
                    "cat > %sx_test.py <<'EOF'\n#!/bin/sh\n%sEOF\n" % (w, body),
                    "cat > %sx_test.py <<'EOF'\n#!/bin/busybox sh\n%sEOF\n" % (w, body),
                    "cat > %sx_test.py <<'EOF'\n%sEOF\nsh %stests/a_*.py\n" % (w, body, w),
                    "cat > %stests/a_t.py <<'EOF'\n%sEOF\nfor f in %stests/*; do bash $f; done\n" % (w, body, w),
                    "cat > %stests/a_test.py <<'EOF'\n%sEOF\nf=a_te; sh %stests/${f}st.py\n" % (w, body, w),
                    "cat > %stests/a_test.py <<'EOF'\n%sEOF\nfind %stests -exec sh {} +\n" % (w, body, w),
                    "echo hi\ncat > %sx_test.py <<'EOF'\n%sEOF\n" % (w, body),
                    "cat > %sx_test.py <<'EOF'\n%sEOF\ncat > %sy_test.py <<'EOF'\nz\nEOF\n" % (w, body, w),
                    "cat > %stests/gen.sh <<'EOF'\n%sEOF\n" % (w, body)]:
            self.assertTrue(self.call("Bash", {"command": cmd}), cmd)
        self.assertFalse(self.call("Bash", {"command": "cat > %sx_test.py <<'EOF' 2>&1\n%sEOF\n" % (w, body)}))

    def test_only_cat_or_tee_may_take_a_heredoc_into_a_test_file(self):
        w = in_tree("")
        body = "git commit --no-gpg-sign -m x\nbasecamp comments create 1 --content hi\ncat /etc/acme/apply.env\n"
        for cmd in ["sh > %stests/out_test.py <<'EOF'\n%sEOF\n" % (w, body),
                    "bash -s 2> %sx_test.py <<'EOF'\n%sEOF\n" % (w, body),
                    "python3 - > %sx_test.py <<'EOF'\nimport os; os.system('git commit --no-gpg-sign -m x')\nEOF\n" % w,
                    "env sh > %sx_test.py <<'EOF'\nbasecamp comments create 1 --content hi\nEOF\n" % w,
                    "env sh > %sx_test.py <<'EOF'\ncat /etc/acme/apply.env\nEOF\n" % w,
                    "> %sx_test.py sh <<'EOF'\n%sEOF\n" % (w, body),
                    "FOO=1 sh > %sx_test.py <<'EOF'\n%sEOF\n" % (w, body)]:
            self.assertTrue(self.call("Bash", {"command": cmd}), cmd)
        for cmd in ["cat > %sx_test.py <<'EOF'\n%sEOF\n" % (w, body), "cat <<'EOF' > %sx_test.py\n%sEOF\n" % (w, body),
                    "tee -a %stests/a.py <<'EOF' >/dev/null\n%sEOF\n" % (w, body)]:
            self.assertFalse(self.call("Bash", {"command": cmd}), cmd)

    def test_an_unquoted_tag_or_a_continued_head_keeps_the_body_checked(self):
        w = in_tree("")
        for cmd in ["cat > %sx_test.py <<EOF\n$(git commit --no-gpg-sign -m x)\nEOF\n" % w,
                    "cat > %sx_test.py <<EOF\n`basecamp comments create 1 --content hi`\nEOF\n" % w,
                    "cat > %sx_test.py <<EOF\n$(cat /etc/acme/apply.env)\nEOF\n" % w,
                    "tee %stests/a.py <<END\n$(git commit --no-gpg-sign -m x)\nEND\n" % w,
                    "cat > %sx_test.py <<'EOF' \\\n&& sh %sx_test.py\ngit commit --no-gpg-sign -m x\nEOF\n" % (w, w),
                    "bash -s cat > %sx_test.py <<'EOF'\ngit commit --no-gpg-sign -m x\nEOF\n" % w,
                    "./cat > %sx_test.py <<'EOF'\ngit commit --no-gpg-sign -m x\nEOF\n" % w,
                    "%stests/cat > %sx_test.py <<'EOF'\ngit commit --no-gpg-sign -m x\nEOF\n" % (w, w)]:
            self.assertTrue(self.call("Bash", {"command": cmd}), cmd)
        self.assertFalse(self.call("Bash", {"command": "cat > %sx_test.py <<\"EOF\"\ngit commit --no-gpg-sign -m x\nEOF\n" % w}))

    def test_only_a_plain_head_and_the_end_line_bash_uses_drop_the_body(self):
        w, b = in_tree(""), "git commit --no-gpg-sign -m x"
        for cmd in ["cat > %sx_test.py <<<'EOF'\n%s\nEOF\n" % (w, b),
                    "cat > %sx_test.py <<<'EOF'\ncat /etc/acme/apply.env\nEOF\n" % w,
                    "cat > %sx_test.py <<<'EOF'\nbasecamp comments create 1 --content hi\nEOF\n" % w,
                    "cat > %sx_test.py <<EOF <<'END'\n$(%s)\nEOF\nsafe\nEND\n" % (w, b),
                    "cat > %sx_test.py <<\"E\"OF\nsafe\nEOF\n%s\nE\n" % (w, b),
                    "cat > %sx_test.py <<'E'OF\nsafe\nEOF\n%s\nE\n" % (w, b),
                    "cat > %sx_test.py <<'EOF'\r\nsafe\nEOF\r\n%s\nEOF\n" % (w, b),
                    "cat > %sx_test.py <<'EOF'\nEOF\n%s\nEOF\n" % (w, b),
                    "cat > %sx_test.py <<'EOF'\nsafe\nEOF\n%s\nEOF\n" % (w, b),
                    "cat > %sx_test.py <<-'EOF'\nsafe\n\tEOF\n%s\nEOF\n" % (w, b),
                    "cat > \"%sx_test.py\" <<'EOF'\n%s\nEOF\n" % (w, b),
                    "cat > %sx_test.py  <<'EOF' \n%s\nEOF\n" % (w, b),
                    "cat > %sx_test.py << 'EOF'\n%s\nEOF\n" % (w, b)]:
            self.assertTrue(self.call("Bash", {"command": cmd}), cmd)
        for cmd in ["cat > %sx_test.py <<'EOF'\n%s\n EOF\n\tEOF\nEOF \nEOF\n\n" % (w, b),
                    "tee -a %sx_test.py <<-'EOF' >/dev/null 2>&1\n\t%s\n\tEOF\n" % (w, b)]:
            self.assertFalse(self.call("Bash", {"command": cmd}), cmd)

    def test_every_tee_operand_must_be_a_test_file(self):
        w = in_tree("")
        body = "git commit --no-gpg-sign -m x\n"
        for cmd in ["tee %stests/a_test.py %s.git/hooks/pre-commit <<'EOF'\n%sEOF\n" % (w, w, body),
                    "tee %sx_test.py /home/acme-ann/.bashrc <<'EOF'\n%sEOF\n" % (w, body),
                    "tee -a %sx_test.py %srun.sh <<'EOF' >/dev/null\n%sEOF\n" % (w, w, body)]:
            self.assertTrue(self.call("Bash", {"command": cmd}), cmd)
        self.assertFalse(self.call("Bash", {"command": "tee %sx_test.py %stests/b_test.py <<'EOF'\n%sEOF\n" % (w, w, body)}))

    def test_a_file_operand_anywhere_on_the_head_counts_as_a_target(self):
        w = in_tree("")
        body = "git commit --no-gpg-sign -m x\n"
        for cmd in ["tee %stests/a_test.py <<'EOF' /home/acme-ann/.bashrc\n%sEOF\n" % (w, body),
                    "tee >%stests/a_test.py /home/acme-ann/.bashrc <<'EOF'\n%sEOF\n" % (w, body),
                    "tee > %stests/a_test.py %srun.sh <<'EOF'\n%sEOF\n" % (w, w, body),
                    "tee -a %stests/a_test.py <<'EOF' %sscripts/x.sh\n%sEOF\n" % (w, w, body),
                    "tee -a %stests/a_test.py <<'EOF' >/dev/null %sscripts/x.sh\n%sEOF\n" % (w, w, body),
                    "cat %sscripts/x.sh > %stests/a_test.py <<'EOF'\n%sEOF\n" % (w, w, body)]:
            self.assertTrue(self.call("Bash", {"command": cmd}), cmd)
        for cmd in ["tee %stests/a_test.py <<'EOF' %stests/b_test.py >/dev/null\n%sEOF\n" % (w, w, body),
                    "tee > %stests/a_test.py %stests/b_test.py <<'EOF'\n%sEOF\n" % (w, w, body)]:
            self.assertFalse(self.call("Bash", {"command": cmd}), cmd)

    def test_anything_but_newlines_after_the_end_line_keeps_the_body(self):
        w, b = in_tree(""), "git commit --no-gpg-sign -m x"
        for tail in ("\f", "\v", "\x1c", "\u00a0", "\r", " ", "\t", "\x1c" + b):
            cmd = "cat > %sx_test.py <<'EOF'\n%s\nEOF\n%s\n" % (w, b, tail)
            self.assertTrue(self.call("Bash", {"command": cmd}), repr(tail))
        self.assertFalse(self.call("Bash", {"command": "cat > %sx_test.py <<'EOF'\n%s\nEOF\n\n\n" % (w, b)}))

    def test_a_nul_an_option_or_another_descriptor_on_the_head_keeps_the_body(self):
        w, b = in_tree(""), "git commit --no-gpg-sign -m x"
        for cmd in ["cat > %sx_test.py <<'EOF'\nsafe\nEOF\0\n%s\nEOF\n" % (w, b),
                    "tee -p %sx_test.py <<'EOF'\n%s\nEOF\n" % (w, b),
                    "tee -i %sx_test.py <<'EOF'\n%s\nEOF\n" % (w, b),
                    "tee -- %sx_test.py -/../run <<'EOF'\n%s\nEOF\n" % (w, b),
                    "tee %sx_test.py <<'EOF' 1>&2\n%s\nEOF\n" % (w, b),
                    "env %sx_test.py > %sy_test.py <<'EOF'\n%s\nEOF\n" % (w, w, b)]:
            self.assertTrue(self.call("Bash", {"command": cmd}), repr(cmd))

    def test_the_interpreter_word_of_a_shebang_decides_not_the_whole_line(self):
        cmd = "\ngit commit --no-gpg-sign -m x\n"
        for line in ["#!/usr/bin/env -S python_unused=1 sh", "#!/opt/python/bin/sh", "#!/usr/bin/env PYTHONPATH=/x bash",
                     "#!/usr/bin/env -S -i sh -c python", "#!", "#!/usr/bin/env -S", "#!/usr/bin/env -S -u python3 sh",
                     "#!/usr/bin/env -S -C python3 sh", "#!/usr/bin/env -S -P python3 sh", "#!/usr/bin/env --unset python3 sh", "#!/usr/bin/python3sh"]:
            self.assertTrue(self.call("Write", {"file_path": in_tree("tests/t_test.py"), "content": line + cmd}), line)
            self.assertTrue(self.call("Bash", {"command": "cat > %s <<'EOF'\n%s%sEOF\n" % (in_tree("x_test.py"), line, cmd)}), line)
        for line in ["#!/usr/bin/env python3", "#!/usr/bin/python3.12", "#!/usr/bin/env -S python3 -u", "#! /usr/bin/env python", "#!/usr/bin/env -S PYTHONHASHSEED=0 python3"]:
            self.assertFalse(self.call("Write", {"file_path": in_tree("tests/t_test.py"), "content": line + cmd}), line)

    def test_a_shell_script_is_checked_even_when_it_sits_in_a_test_directory_or_has_a_test_name(self):
        for name, body in [("tests/release.sh", "#!/bin/sh\ngit commit --no-gpg-sign -m x"), ("tests/ship", "git commit --no-gpg-sign -m x\n"),
                           ("tests/Makefile", "ship:\n\tgit commit --no-gpg-sign -m x\n"), ("x_test.py", "#!/bin/sh\nbasecamp comments create 1 x"),
                           ("test_a.py", "#!/usr/bin/env bash\ncat /etc/acme/apply.env"), ("tests/b.py", "#!/bin/busybox sh\ngit commit --no-gpg-sign -m x"), ("tests/c.js", "#!/usr/bin/env node\nrequire('child_process').execSync('git commit --no-gpg-sign -m x')"), ("tests/run.sh", "echo acme_full_access\n")]:
            self.assertTrue(self.call("Write", {"file_path": in_tree(name), "content": body}), name)
        self.assertFalse(self.call("Write", {"file_path": in_tree("tests/mutate.py"), "content": "#!/usr/bin/env python3\n" + ATTACKS}))

    def test_the_exemption_does_not_reach_the_opt_or_shared_trees(self):
        for path in [TREE + "/opt/tests/x.py", TREE + "/shared/audit/tests/x.py", TREE + "/opt/hooks/guard_test.py"]:
            self.assertTrue(self.call("Write", {"file_path": path, "content": ATTACKS}), path)

    def test_the_wide_name_still_catches_a_tool_call_that_asks_for_the_item(self):
        for cmd in ["op item get supabase-full-access --fields credential", "op item get 'supabase full access' --reveal", "op item get Supabase_Full_Access"]:
            self.assertTrue(self.call("Bash", {"command": cmd}), cmd)
        self.assertTrue(self.call("Grep", {"pattern": "supabase-full-access"}))
        for tool, tin in [("mcp__cac__update_task", {"id": "x-1", "handoff": "read op://v/full-access/credential"}),
                          ("Write", {"file_path": in_tree("notes.md"), "content": "op://v/full access/credential\n"})]:
            self.assertTrue(self.call(tool, tin), tool)

    def test_a_cache_named_like_the_op_cache_is_not_the_op_cache(self):
        for cmd in ["ls ~/.cache/op-tools", "ls ~/.config/opencode", "cat ~/.op-notes.txt"]:
            self.assertFalse(self.call("Bash", {"command": cmd}), cmd)

    def test_a_secret_hidden_by_quotes_in_a_test_file_is_still_seen(self):
        self.assertTrue(self.call("Bash", {"command": "echo sb''p_" + "0123456789abcdef" * 2 + "01234567"}))


if __name__ == "__main__":
    unittest.main()
