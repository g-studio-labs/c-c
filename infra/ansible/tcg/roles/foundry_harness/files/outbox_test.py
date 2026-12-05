import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import outbox as o  # noqa: E402


class Outbox(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.outbox = self.tmp.name + "/outbox"
        os.makedirs(self.outbox)
        os.makedirs(self.tmp.name + "/inbox")

    def put(self, name, row):
        with open(os.path.join(self.outbox, name), "w") as f:
            json.dump(row, f)

    def test_a_permission_denial_becomes_one_notice_and_the_file_is_removed(self):
        self.put("1.json", {"kind": "permission-prompt", "tool": "Bash", "user": "acme-diego", "detail": "rm -rf x"})
        sent = []
        o.flush(self.outbox, self.tmp.name, lambda t, b: sent.append((t, b)) or True)
        self.assertEqual(len(sent), 1)
        self.assertIn("acme-diego", sent[0][0])
        self.assertEqual(os.listdir(self.outbox), [])

    def test_when_cac_refuses_nothing_is_lost(self):
        self.put("1.json", {"kind": "permission-prompt", "tool": "Bash", "user": "u", "detail": "d"})
        with open(self.tmp.name + "/inbox/attention.jsonl", "w") as f:
            f.write(json.dumps({"id": "e1", "type": "cac:gap"}) + "\n")
        self.assertEqual(o.flush(self.outbox, self.tmp.name, lambda t, b: False), 0)
        self.assertEqual(os.listdir(self.outbox), ["1.json"])
        self.assertFalse(os.path.exists(self.tmp.name + "/inbox/attention.jsonl.sent"))

    def test_an_attention_line_is_sent_once(self):
        with open(self.tmp.name + "/inbox/attention.jsonl", "w") as f:
            f.write(json.dumps({"id": "e1", "type": "notification:new"}) + "\n")
        sent = []
        send = lambda t, b: sent.append(t) or True
        o.flush(self.outbox, self.tmp.name, send)
        o.flush(self.outbox, self.tmp.name, send)
        self.assertEqual(len(sent), 1)
        with open(self.tmp.name + "/inbox/attention.jsonl", "a") as f:
            f.write(json.dumps({"id": "e2", "type": "notification:new"}) + "\n")
        o.flush(self.outbox, self.tmp.name, send)
        self.assertEqual(len(sent), 2)

    def test_only_json_rows_are_notices_and_the_handler_stamp_stays(self):
        self.put("1.json", {"kind": "unit-failed", "unit": "acme-router.service", "user": "acme-ann", "stopped": True, "retry": True})
        with open(os.path.join(self.outbox, ".unit-failed-acme-router.service"), "w"):
            pass
        sent = []
        self.assertEqual(o.flush(self.outbox, self.tmp.name, lambda t, b: sent.append(t) or True), 1)
        self.assertEqual(os.listdir(self.outbox), [".unit-failed-acme-router.service"])

    def test_a_unit_that_systemd_stopped_becomes_a_notice_that_says_how_to_look_and_restart(self):
        title, body = o.notice({"kind": "unit-failed", "unit": "acme-router.service", "user": "acme-ann", "stopped": True, "retry": True})
        self.assertIn("acme-router.service", title)
        for text in ("acme-ann", "journalctl --user -u acme-router.service", "systemctl --user reset-failed acme-router.service", "30 min", "varias veces"):
            self.assertIn(text, body)
        _, body = o.notice({"kind": "unit-failed", "unit": "acme-router.service", "user": "acme-ann", "stopped": True, "retry": False})
        self.assertNotIn("30 min", body)
        self.assertIn("reset-failed", body)

    def test_a_failed_run_of_a_timer_unit_is_not_told_as_a_stopped_unit(self):
        title, body = o.notice({"kind": "unit-failed", "unit": "acme-round.service", "user": "acme-ann", "stopped": False, "retry": False})
        self.assertIn("acme-round.service", title)
        for text in ("acme-ann", "journalctl --user -u acme-round.service", "timer"):
            self.assertIn(text, body)
        for text in ("varias veces", "30 min", "reset-failed", "se detuvo"):
            self.assertNotIn(text, title + body)


class Results(unittest.TestCase):
    REC = {"at": "2099-01-01T00:00:00Z", "job": "j1", "kind": "sql", "mode": "apply", "task": "proj-12", "ref": "abcdefghijklmnopqrst",
           "function": "", "status": "ok", "ensayo": "dynamic", "auto_backup": "20990101000000", "reason": ""}

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.results = self.tmp.name + "/results"
        self.published = self.tmp.name + "/inbox/results.published"
        os.makedirs(self.results)

    def put(self, name, **fields):
        with open(os.path.join(self.results, name), "w") as f:
            json.dump(dict(self.REC, **fields), f)

    def publish(self, comment_ok=True, notice_ok=True):
        comments, notices = [], []
        n = o.publish_results(self.results, self.published,
                              lambda task, body: comments.append((task, body)) or comment_ok,
                              lambda title, body: notices.append((title, body)) or notice_ok)
        return n, comments, notices

    def test_a_record_becomes_a_comment_on_its_task_and_a_notice(self):
        self.put("1.json")
        n, comments, notices = self.publish()
        self.assertEqual((n, len(comments), len(notices)), (2, 1, 1))
        self.assertEqual(comments[0][0], "proj-12")
        for text in ("aplicado", "20990101000000", "restore-auto", "abcdefghijklmnopqrst", "ensayo completo"):
            self.assertIn(text, comments[0][1])
        self.assertIn("proj-12", notices[0][0])

    def test_a_published_record_is_not_published_twice(self):
        self.put("1.json")
        self.publish()
        n, comments, notices = self.publish()
        self.assertEqual((n, comments, notices), (0, [], []))

    def test_when_cac_refuses_the_comment_it_is_retried_and_the_notice_waits(self):
        self.put("1.json")
        n, comments, notices = self.publish(comment_ok=False)
        self.assertEqual((n, len(comments), notices), (0, 1, []))
        n, comments, notices = self.publish()
        self.assertEqual((n, len(comments), len(notices)), (2, 1, 1))

    def test_when_cac_refuses_the_notice_only_the_notice_is_retried(self):
        self.put("1.json")
        self.publish(notice_ok=False)
        n, comments, notices = self.publish()
        self.assertEqual((n, comments, len(notices)), (1, [], 1))

    def test_a_record_without_a_task_still_gets_its_notice(self):
        self.put("1.json", task="")
        n, comments, notices = self.publish()
        self.assertEqual((n, comments, len(notices)), (1, [], 1))
        self.assertIn("sin tarea", notices[0][0])

    def test_a_failed_and_a_refused_job_say_so_and_a_function_says_how_it_is_undone(self):
        self.put("1.json", status="failed")
        self.put("2.json", status="refused", reason="missing-verify: verify.sql is missing or empty")
        self.put("3.json", kind="fn", mode="deploy", function="sync-prices", status="ok", ensayo="not-sql", auto_backup="")
        _, comments, _ = self.publish()
        texts = [c[1] for c in comments]
        self.assertIn("falló", texts[0])
        self.assertIn("rechazado", texts[1])
        self.assertIn("missing-verify", texts[1])
        self.assertIn("sync-prices", texts[2])
        self.assertIn("restore", texts[2])

    def test_a_record_that_cannot_be_read_does_not_stop_the_others(self):
        with open(os.path.join(self.results, "0-bad.json"), "w") as f:
            f.write("{not json")
        self.put("1.json")
        n, comments, _ = self.publish()
        self.assertEqual(len(comments), 1)

    def test_a_corrupt_published_list_does_not_stop_publishing(self):
        os.makedirs(os.path.dirname(self.published))
        with open(self.published, "w") as f:
            f.write("{oops")
        self.put("1.json")
        self.assertEqual(self.publish()[0], 2)

    def test_no_results_directory_is_nothing_to_do(self):
        self.assertEqual(o.publish_results(self.tmp.name + "/none", self.published, lambda t, b: True, lambda t, b: True), 0)


if __name__ == "__main__":
    unittest.main()
