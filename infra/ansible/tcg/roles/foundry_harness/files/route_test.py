import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import route as r  # noqa: E402

TABLE = r.load_table("""
# who owns which front
default: attention
routes:
  heron: acme-jose
  Larkspur: 'acme-diego'   # quoted, mixed case
""")


def event(i, **kw):
    e = {"seq": i, "id": "ev%d" % i, "type": "notification:new", "data": {}}
    e.update(kw)
    return e


class Route(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def inbox(self, name):
        p = os.path.join(self.tmp.name, "inbox", name + ".jsonl")
        if not os.path.exists(p):
            return []
        with open(p) as f:
            return [json.loads(x) for x in f]

    def test_the_table_is_read_case_insensitively_and_comments_are_ignored(self):
        self.assertEqual(TABLE["routes"], {"heron": "acme-jose", "larkspur": "acme-diego"})
        self.assertEqual(TABLE["default"], "attention")

    def test_an_event_goes_to_the_owner_of_its_project_or_group(self):
        self.assertEqual(r.owner_of(event(1, data={"project": {"name": "Heron"}}), TABLE), "acme-jose")
        self.assertEqual(r.owner_of(event(2, data={"group": "larkspur"}), TABLE), "acme-diego")
        self.assertEqual(r.owner_of(event(3, project="HERON"), TABLE), "acme-jose")

    def test_what_nobody_owns_and_every_gap_go_to_attention(self):
        self.assertEqual(r.owner_of(event(1, data={"project": {"name": "unknown"}}), TABLE), "attention")
        gap = event(2, type="cac:gap", data={"project": {"name": "heron"}})
        self.assertEqual(r.owner_of(gap, TABLE), "attention")

    def test_an_event_is_claimed_once_even_if_delivered_twice(self):
        e = event(1, data={"project": {"name": "heron"}})
        self.assertEqual(r.place(e, TABLE, self.tmp.name), ("placed", "acme-jose"))
        self.assertEqual(r.place(e, TABLE, self.tmp.name), ("duplicate", None))
        self.assertEqual(len(self.inbox("acme-jose")), 1)

    def test_an_unsafe_event_id_is_refused(self):
        with self.assertRaises(ValueError):
            r.place(event(1, id="../x"), TABLE, self.tmp.name)

    def test_an_event_is_acknowledged_only_after_it_is_placed_and_in_order(self):
        r.SHARED = self.tmp.name
        with open(os.path.join(self.tmp.name, "reparto.yml"), "w") as f:
            f.write("default: attention\nroutes:\n  heron: acme-jose\n")
        seen = []

        def ack(seq):
            seen.append((seq, len(self.inbox("acme-jose")) + len(self.inbox("attention"))))

        lines = "\n".join(json.dumps(e) for e in [event(1, data={"project": {"name": "heron"}}), event(2)])
        r.main(io.StringIO(lines), ack)
        self.assertEqual(seen, [(1, 1), (2, 2)])
        self.assertEqual(len(self.inbox("attention")), 1)


class RealCommand(unittest.TestCase):
    """route.py as the unit runs it: no injected ack and a PATH without the harness bin (04-12: 814 restarts)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.opt = os.path.join(self.tmp.name, "opt")
        self.shared = os.path.join(self.tmp.name, "shared")
        for d in (self.opt + "/hooks", self.opt + "/bin", self.shared):
            os.makedirs(d)
        shutil.copy(os.path.join(os.path.dirname(os.path.abspath(__file__)), "route.py"), self.opt + "/hooks/route.py")
        self.log = os.path.join(self.tmp.name, "acks.log")
        self.cac_mcp = self.opt + "/bin/cac-mcp"
        with open(self.cac_mcp, "w") as f:
            f.write('#!/bin/sh\necho "$@" >> "$ACK_LOG"\n')
        os.chmod(self.cac_mcp, 0o755)
        with open(self.shared + "/reparto.yml", "w") as f:
            f.write("default: attention\n")

    def route(self, lines):
        env = {"PATH": "/usr/bin:/bin", "SESSION_SHARED": self.shared, "SESSION_ROUTER_CONSUMER": "acme-router", "ACK_LOG": self.log}
        return subprocess.run([sys.executable, "-I", self.opt + "/hooks/route.py"], input=lines, env=env, capture_output=True, text=True, timeout=30)

    def test_the_ack_runs_the_harness_cac_mcp_even_when_it_is_not_on_path(self):
        res = self.route(json.dumps(event(7)) + "\n")
        self.assertEqual(res.returncode, 0, res.stderr)
        with open(self.log) as f:
            self.assertEqual(f.read(), "listen ack --consumer acme-router 7\n")

    def test_without_cac_mcp_it_stops_before_claiming_any_event(self):
        os.remove(self.cac_mcp)
        res = self.route(json.dumps(event(7)) + "\n")
        self.assertNotEqual(res.returncode, 0)
        self.assertIn(self.cac_mcp, res.stderr)
        self.assertNotIn("Traceback", res.stderr)
        self.assertFalse(os.path.exists(self.shared + "/claims"))


if __name__ == "__main__":
    unittest.main()
