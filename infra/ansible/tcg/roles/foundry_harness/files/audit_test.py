import datetime
import io
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import audit as a  # noqa: E402

NOW = 1_900_000_000.0
DAY = 86400


def iso(days_ago):
    return datetime.datetime.fromtimestamp(NOW - days_ago * DAY, datetime.timezone.utc).isoformat().replace("+00:00", "Z")


def text(days_ago, body, kind="assistant"):
    return {"type": kind, "timestamp": iso(days_ago), "message": {"content": [{"type": "text", "text": body}]}}


def use(days_ago, name, tool_input, id="t1"):
    return {"type": "assistant", "timestamp": iso(days_ago), "message": {"content": [{"type": "tool_use", "id": id, "name": name, "input": tool_input}]}}


def result(days_ago, id, body):
    return {"type": "user", "timestamp": iso(days_ago), "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": [{"type": "text", "text": body}]}]}}


class Audit(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.t, self.d = self.tmp.name + "/transcripts", self.tmp.name + "/audit"
        self.pq = self.tmp.name + "/publish-queue"
        os.makedirs(self.t + "/alice")
        os.makedirs(self.d)

    def transcript(self, rows, name="s1"):
        with open("%s/alice/%s.jsonl" % (self.t, name), "w") as f:
            for r in rows:
                f.write(json.dumps(r) + "\n")

    def run_audit(self, requests=()):
        return a.audit(self.t, self.d, list(requests), NOW)

    # --- requests

    def test_counts_ya_te_dije_rejections_and_withdrawals_inside_the_window(self):
        rows = [
            {"code": "R1", "status": "answered", "answeredAt": iso(1), "summary": "which index", "answer": {"note": "Ya te dije que el índice es parcial"}},
            {"code": "R2", "status": "answered", "answeredAt": iso(2), "summary": "send it", "answer": {"approved": False, "reason": "wrong tone"}},
            {"code": "R3", "status": "withdrawn", "withdrawnAt": iso(3), "summary": "old ask"},
            {"code": "R4", "status": "answered", "answeredAt": iso(1), "summary": "fine", "answer": {"approved": True, "note": "ok"}},
            {"code": "R5", "status": "answered", "answeredAt": iso(9), "summary": "too old", "answer": {"note": "ya te dije"}},
        ]
        r = self.run_audit(rows)["requests"]
        self.assertEqual([i["code"] for i in r["ya_te_dije"]["examples"]], ["R1"])
        self.assertEqual(r["rejected"]["count"], 1)
        self.assertEqual(r["withdrawn"]["count"], 1)

    def test_requests_are_read_page_by_page_with_the_cac_token(self):
        pages = [{"data": {"requests": [{"code": "A"}], "next": "c2"}}, {"data": {"requests": [{"code": "B"}], "next": ""}}]
        seen = []

        def opener(req, timeout):
            seen.append((req.full_url, req.get_header("Authorization")))
            return io.BytesIO(json.dumps(pages[len(seen) - 1]).encode())

        rows = a.fetch_requests("https://cac.example", "tok", opener)
        self.assertEqual([r["code"] for r in rows], ["A", "B"])
        self.assertIn("scope=team", seen[0][0])
        self.assertIn("cursor=c2", seen[1][0])
        self.assertEqual(seen[0][1], "Bearer tok")

    # --- transcripts

    def test_counts_a_question_whose_answer_a_prior_cac_lookup_already_held(self):
        self.transcript([
            use(1, "mcp__cac__search", {"query": "index"}, id="s"),
            result(1, "s", "Decision: partial indexes on the orders table are created concurrently, never during peak hours"),
            use(1, "mcp__cac__create_request", {"summary": "Should partial indexes on orders be created concurrently during peak hours?"}, id="q"),
        ])
        r = self.run_audit()["questions_already_in_cac"]
        self.assertEqual(r["count"], 1)

    def test_a_question_unrelated_to_what_was_looked_up_is_not_counted(self):
        self.transcript([
            use(1, "mcp__cac__search", {"query": "index"}, id="s"),
            result(1, "s", "Decision: partial indexes on the orders table are created concurrently"),
            use(1, "mcp__cac__create_request", {"summary": "Which invoice template should the quarterly statement use?"}, id="q"),
            use(1, "mcp__cac__create_request", {"summary": "tiny"}, id="q2"),
        ])
        self.assertEqual(self.run_audit()["questions_already_in_cac"]["count"], 0)

    def test_counts_reviewer_falla_verdicts_by_cause(self):
        self.transcript([
            text(1, "veredicto: FALLA\ncausa: the test passes against the broken code"),
            text(2, "Verdict: FAIL\nCause: the test passes against the broken code"),
            text(2, "veredicto: FALLA\ncausa: leaks a client name"),
            text(2, "veredicto: PASA"),
            text(20, "veredicto: FALLA\ncausa: too old"),
        ])
        r = self.run_audit()["reviewer_falla"]
        self.assertEqual(r["count"], 3)
        self.assertEqual(r["by_cause"], {"the test passes against the broken code": 2, "leaks a client name": 1})

    def test_counts_usage_limit_stops(self):
        self.transcript([text(1, "Claude AI usage limit reached"), text(2, "limit reached|1800003600"), text(3, "all fine"), text(30, "usage limit reached")])
        self.assertEqual(self.run_audit()["usage_limit_stops"]["count"], 2)

    def test_counts_a_task_moved_back_after_done_and_a_reopened_message_after_a_done_claim(self):
        self.transcript([
            use(3, "mcp__cac__update_task", {"id": "proj-1", "status": "done"}, id="u1"),
            use(2, "mcp__cac__update_task", {"id": "proj-1", "status": "in_progress"}, id="u2"),
            use(2, "mcp__cac__update_task", {"id": "proj-2", "status": "in_progress"}, id="u3"),
        ], name="s1")
        self.transcript([text(3, "estado: listo"), text(2, "Me equivoqué: lo reabro, faltaba la migración")], name="s2")
        self.transcript([text(2, "Me equivoqué en el nombre")], name="s3")
        r = self.run_audit()["retractions"]
        self.assertEqual(r["count"], 2)
        self.assertEqual({i["how"] for i in r["examples"]}, {"task moved back to in_progress", "said it reopened it"})

    def test_counts_guard_denials_by_rule_inside_the_window(self):
        with open(self.d + "/denials-alice.jsonl", "w") as f:
            for days, rule in ((1, "unsigned-commit"), (2, "unsigned-commit"), (2, "context-before-asking"), (40, "unsigned-commit")):
                f.write(json.dumps({"at": iso(days), "rule": rule, "user": "alice", "detail": "x"}) + "\n")
        r = self.run_audit()["guard_denials"]
        self.assertEqual(r["total"], 3)
        self.assertEqual(r["by_rule"], {"unsigned-commit": 2, "context-before-asking": 1})

    def test_lines_that_are_not_objects_or_not_utf8_do_not_stop_the_audit(self):
        good = json.dumps(text(1, "veredicto: FALLA\ncausa: weak test"))
        with open(self.t + "/alice/odd.jsonl", "wb") as f:
            for line in (b"[]", b'"s"', b"null", b"7", b'{"message": "x"}', b'{"message": {"content": 5}}', b"\xff\xfe broken", b"{bad", good.encode()):
                f.write(line + b"\n")
        with open(self.d + "/denials-alice.jsonl", "wb") as f:
            for line in (b"[]", b"\xff", json.dumps({"at": iso(1), "rule": "r", "user": "alice", "detail": "x"}).encode()):
                f.write(line + b"\n")
        r = self.run_audit()
        self.assertEqual(r["reviewer_falla"]["count"], 1)
        self.assertEqual(r["guard_denials"]["total"], 1)

    def test_counts_questions_to_the_client_in_approved_messages_by_reason(self):
        def approve(days, draft, why, id):
            return use(days, "mcp__cac__approve_message", {"draft": draft, "context": {"why": why, "checked": ["x"]}}, id)

        self.transcript([approve(1, "\u00bfConfirmas que el video va el mi\u00e9rcoles?", "date", "a"), approve(1, "\u00bfNos compartes el acceso a la cuenta?", "account", "b"),
                         approve(2, "\u00bfAutorizas el pago?", "money they pay", "c"), approve(2, "\u00bfCu\u00e1l opci\u00f3n prefieren?", "", "d"),
                         approve(1, "Todo listo, avisamos si cambia.", "report", "e"), approve(2, "Mira https://x.invalid/p?id=1", "report", "f"),
                         approve(40, "\u00bfViejo?", "date", "g")])
        r = self.run_audit()["questions_to_client"]
        self.assertEqual(r["count"], 4)
        self.assertEqual(r["by_reason"], {"none": 2, "account-or-access": 1, "money": 1})

    def test_counts_questions_in_drafts_the_publish_queue_posted(self):
        for name, text, age in (("j1", "\u00bfPuedes confirmar?", 1), ("j2", "Gracias, quedo listo.", 1), ("j3", "\u00bfViejo?", 40)):
            os.makedirs("%s/done/%s" % (self.pq, name))
            path = "%s/done/%s/draft.md" % (self.pq, name)
            with open(path, "w") as f:
                f.write(text)
            os.utime(path, (NOW - age * DAY, NOW - age * DAY))
        r = a.audit(self.t, self.d, [], NOW, published=self.pq)["questions_to_client"]
        self.assertEqual((r["count"], r["by_reason"]), (1, {"unstated": 1}))

    def test_the_audit_reasons_match_the_guard_rule(self):
        import guard
        self.assertEqual({k: v.pattern for k, v in a.ALLOWED_REASONS.items()}, {k: v.pattern for k, v in guard.ALLOWED_REASONS.items()})
        self.assertEqual((a.QUESTION.pattern, a.URL.pattern), (guard.QUESTION.pattern, guard.URL.pattern))

    def test_an_empty_week_is_all_zeros(self):
        r = self.run_audit()
        self.assertEqual((r["sessions"], r["guard_denials"]["total"], r["reviewer_falla"]["count"], r["retractions"]["count"]), (0, 0, 0, 0))

    def test_main_prints_json_and_says_when_the_token_is_missing(self):
        out = io.StringIO()
        a.main(["audit.py"], env={"SESSION_TRANSCRIPTS": self.t, "SESSION_AUDIT_DIR": self.d}, now=NOW, out=out)
        report = json.loads(out.getvalue())
        self.assertIn("CAC_TOKEN missing", report["notes"][0])


if __name__ == "__main__":
    unittest.main()
