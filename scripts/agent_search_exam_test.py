import json
import os
import tempfile
import unittest

import agent_search_exam as exam


def call(name, args, result="", error=False):
    return {"name": name, "args": args, "ts": "2026-01-01T00:00:00Z",
            "result": result if isinstance(result, str) else json.dumps(result), "error": error}


def search(query, *ids, result=None):
    body = {"tasks": [{"kind": "task", "id": i, "title": i} for i in ids], "docs": [], "notes": []}
    return call(exam.SEARCH, {"query": query}, body if result is None else result)


def get(task, **kw):
    return call("mcp__cac__get_task", {"id": task}, **kw)


def outcome(*calls, aliases=None):
    return exam.judge(list(calls), 0, aliases or {})


class Judge(unittest.TestCase):
    def test_opened_hit_keeps_its_rank(self):
        row = outcome(search("blue widget", "a", "b"), get("b"))
        self.assertEqual((row["outcome"], row["rank"]), ("opened", 2))

    def test_a_ref_matches_the_hit_id(self):
        row = outcome(search("blue widget", "a"), get("ACME-1"), aliases={"acme-1": "a"})
        self.assertEqual(row["outcome"], "opened")

    def test_miss_needs_a_reworded_search_that_showed_it(self):
        row = outcome(search("blue widget", "a"), search("blue gadget", "c"), get("c"))
        self.assertEqual((row["outcome"], row["wanted"]), ("missed", "c"))

    def test_an_unrelated_next_search_is_not_a_miss(self):
        row = outcome(search("blue widget", "a"), search("payroll taxes", "c"), get("c"))
        self.assertEqual(row["outcome"], "unknown")

    def test_something_the_later_search_never_showed_is_not_a_miss(self):
        row = outcome(search("blue widget", "a"), search("blue gadget", "c"), get("z"))
        self.assertEqual(row["outcome"], "reworded")

    def test_something_already_read_is_not_a_miss(self):
        calls = [get("c"), search("blue widget", "a"), search("blue gadget", "c"), get("c")]
        self.assertEqual(exam.judge(calls, 1, {})["outcome"], "reworded")

    def test_a_failed_read_does_not_count(self):
        row = outcome(search("blue widget", "a"), get("a", error=True))
        self.assertEqual(row["outcome"], "unknown")

    def test_org_error_and_empty_answer(self):
        self.assertEqual(outcome(search("x y", result="search needs orgId: ..."))["outcome"], "no-org")
        self.assertEqual(outcome(search("x y"))["outcome"], "empty")

    def test_opened_too_late_does_not_count(self):
        filler = [call("Bash", {})] * exam.WINDOW
        row = outcome(search("blue widget", "a"), *filler, get("a"))
        self.assertEqual(row["outcome"], "unknown")


class Stored(unittest.TestCase):
    def test_a_result_saved_to_a_file_is_read_from_it(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "r.txt")
            with open(path, "w") as f:
                json.dump([{"type": "text", "text": json.dumps({"tasks": []})}], f)
            note = f"<persisted-output>\nOutput too large. Full output saved to: {path}\n</persisted-output>"
            self.assertEqual(exam.parsed({"result": note}), {"tasks": []})


class SessionOrg(unittest.TestCase):
    def rows(self, *before):
        lost = search("blue widget", result="search needs orgId: ...")
        known = [get("a", result={"task": {"id": "a", "orgId": "o1"}}),
                 get("b", result={"task": {"id": "b", "orgId": "o2"}})]
        return list(exam.rows_of([known, [*before, lost]]))[0]["session_orgs"]

    def test_counts_the_orgs_of_the_tasks_read_or_claimed_before(self):
        claim = call("mcp__cac__update_task", {"id": "b", "claim": True})
        self.assertEqual(self.rows(), 0)
        self.assertEqual(self.rows(get("a")), 1)
        self.assertEqual(self.rows(claim), 1)
        self.assertEqual(self.rows(get("a"), claim), 2)

    def test_a_context_opened_before_counts(self):
        answer = {"space": {"orgId": "o3"}}
        self.assertEqual(self.rows(call("mcp__cac__get_context", {"spaceId": "s"}, answer)), 1)
        self.assertEqual(self.rows(call("mcp__cac__get_context", {}, answer)), 0)

    def test_a_failed_read_or_a_plain_update_tells_nothing(self):
        self.assertEqual(self.rows(get("a", error=True)), 0)
        self.assertEqual(self.rows(call("mcp__cac__update_task", {"id": "a"})), 0)


class Report(unittest.TestCase):
    def test_shares_are_of_the_judged_searches(self):
        rows = [{"query": "a b", "outcome": "opened", "rank": 1},
                {"query": "a b", "outcome": "opened", "rank": 5},
                {"query": "a b", "outcome": "missed"},
                {"query": "a b", "outcome": "unknown"}]
        text = exam.report(rows)
        self.assertIn("judged (opened + missed + empty): 3", text)
        self.assertIn("right result first: 1 (33% of judged)", text)
        self.assertIn("right result anywhere: 2 (67% of judged)", text)


if __name__ == "__main__":
    unittest.main()
