import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fleet_outbox as o  # noqa: E402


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
        self.put("1.json", {"kind": "permission-prompt", "tool": "Bash", "user": "fleet-diego", "detail": "rm -rf x"})
        sent = []
        o.flush(self.outbox, self.tmp.name, lambda t, b: sent.append((t, b)) or True)
        self.assertEqual(len(sent), 1)
        self.assertIn("fleet-diego", sent[0][0])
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


if __name__ == "__main__":
    unittest.main()
