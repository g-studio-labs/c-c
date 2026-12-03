import io
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fleet_route as r  # noqa: E402

TABLE = r.load_table("""
# who owns which front
default: attention
routes:
  portento: fleet-jose
  Crossfire: 'fleet-diego'   # quoted, mixed case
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
        self.assertEqual(TABLE["routes"], {"portento": "fleet-jose", "crossfire": "fleet-diego"})
        self.assertEqual(TABLE["default"], "attention")

    def test_an_event_goes_to_the_owner_of_its_project_or_group(self):
        self.assertEqual(r.owner_of(event(1, data={"project": {"name": "Portento"}}), TABLE), "fleet-jose")
        self.assertEqual(r.owner_of(event(2, data={"group": "crossfire"}), TABLE), "fleet-diego")
        self.assertEqual(r.owner_of(event(3, project="PORTENTO"), TABLE), "fleet-jose")

    def test_what_nobody_owns_and_every_gap_go_to_attention(self):
        self.assertEqual(r.owner_of(event(1, data={"project": {"name": "unknown"}}), TABLE), "attention")
        gap = event(2, type="cac:gap", data={"project": {"name": "portento"}})
        self.assertEqual(r.owner_of(gap, TABLE), "attention")

    def test_an_event_is_claimed_once_even_if_delivered_twice(self):
        e = event(1, data={"project": {"name": "portento"}})
        self.assertEqual(r.place(e, TABLE, self.tmp.name), ("placed", "fleet-jose"))
        self.assertEqual(r.place(e, TABLE, self.tmp.name), ("duplicate", None))
        self.assertEqual(len(self.inbox("fleet-jose")), 1)

    def test_an_unsafe_event_id_is_refused(self):
        with self.assertRaises(ValueError):
            r.place(event(1, id="../x"), TABLE, self.tmp.name)

    def test_an_event_is_acknowledged_only_after_it_is_placed_and_in_order(self):
        r.SHARED = self.tmp.name
        with open(os.path.join(self.tmp.name, "reparto.yml"), "w") as f:
            f.write("default: attention\nroutes:\n  portento: fleet-jose\n")
        seen = []

        def ack(seq):
            seen.append((seq, len(self.inbox("fleet-jose")) + len(self.inbox("attention"))))

        lines = "\n".join(json.dumps(e) for e in [event(1, data={"project": {"name": "portento"}}), event(2)])
        r.main(io.StringIO(lines), ack)
        self.assertEqual(seen, [(1, 1), (2, 2)])
        self.assertEqual(len(self.inbox("attention")), 1)


if __name__ == "__main__":
    unittest.main()
