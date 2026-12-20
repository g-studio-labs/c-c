"""Pruebas de `request_class_baseline.py` (command-and-control-605, fase 0),
con pedidos inventados.

    python3 -I scripts/request_class_baseline_test.py
"""

import datetime as dt
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import request_class_baseline as rb  # noqa: E402

# La clase que el backend da a cada fila del catálogo, escrita a mano: si el
# fichero cambia una clase, esta tabla y la de `domain.TestEveryActionClassifiesByTheWorstDimension`
# lo tienen que decir.
EXPECTED = {
    ("sandbox.run", "dwit:internal"): 1,
    ("code.branch", "dwit:cac"): 1,
    ("code.branch", "internal:app"): 1,
    ("code.draft_pr", "dwit:cac"): 1,
    ("code.draft_pr", "internal:app"): 1,
    ("comment.internal", "dwit:cac"): 1,
    ("comment.internal", "internal:app"): 1,
    ("doc.draft", "dwit:cac"): 1,
    ("doc.draft", "internal:app"): 1,
    ("decision.technical", "dwit:cac"): 1,
    ("decision.technical", "internal:app"): 1,
    ("decision.technical.uncertain", "dwit:cac"): 3,
    ("decision.technical.uncertain", "internal:app"): 3,
    ("decision.stack", "internal:app"): 1,
    ("decision.stack", "dwit:cac"): 1,
    ("decision.stack.change", "internal:app"): 3,
    ("decision.stack.change", "dwit:cac"): 3,
    ("decision.stack", "client:basecamp"): 4,
    ("decision.stack", "tcg:basecamp"): 4,
    ("decision.stack.change", "client:basecamp"): 4,
    ("decision.stack.change", "tcg:basecamp"): 4,
    ("decision.architecture", "internal:app"): 1,
    ("decision.architecture", "dwit:cac"): 1,
    ("decision.architecture.change", "internal:app"): 3,
    ("decision.architecture.change", "dwit:cac"): 3,
    ("decision.architecture", "client:basecamp"): 4,
    ("decision.architecture", "tcg:basecamp"): 4,
    ("decision.architecture.change", "client:basecamp"): 4,
    ("decision.architecture.change", "tcg:basecamp"): 4,
    ("decision.infra", "internal:app"): 1,
    ("decision.infra", "dwit:cac"): 1,
    ("decision.infra.change", "internal:app"): 3,
    ("decision.infra.change", "dwit:cac"): 3,
    ("decision.infra", "client:basecamp"): 4,
    ("decision.infra", "tcg:basecamp"): 4,
    ("decision.infra.change", "client:basecamp"): 4,
    ("decision.infra.change", "tcg:basecamp"): 4,
    ("prod.data_change", "dwit:prod:db"): 2,
    ("prod.data_change", "internal:prod:db"): 2,
    ("prod.data_change.irreversible", "dwit:prod:db"): 4,
    ("prod.data_change.irreversible", "internal:prod:db"): 4,
    ("prod.deploy", "dwit:cac"): 2,
    ("prod.deploy", "tcg:repo"): 4,
    ("prod.deploy", "client:repo"): 4,
    ("merge", "tcg:repo"): 4,
    ("merge", "client:repo"): 4,
    ("message.internal", "dwit:cac"): 4,
    ("message.internal", "internal:app"): 4,
    ("message.tcg", "tcg:basecamp"): 4,
    ("message.client", "client:basecamp"): 4,
    ("message.client_final", "client:final"): 4,
    ("question.client", "tcg:basecamp"): 4,
    ("question.client", "client:basecamp"): 4,
    ("credential.use", "dwit:internal"): 4,
    ("secret.obtain", "dwit:internal"): 4,
    ("human.step", "dwit:internal"): 4,
    ("money.spend", "dwit:internal"): 4,
    ("provisioning.apply", "server:gstd"): 4,
    ("scope.change", "tcg:basecamp"): 4,
    ("scope.change", "client:basecamp"): 4,
    ("product.behavior", "tcg:basecamp"): 4,
    ("product.behavior", "client:basecamp"): 4,
}


def req(code, kind, summary, body=None, of="Ana", at="2026-11-20T10:00:00Z"):
    return {"code": code, "kind": kind, "summary": summary, "body": body or {},
            "requestedOf": {"name": of}, "createdAt": at}


class CatalogTest(unittest.TestCase):
    def setUp(self):
        self.rules = rb.load_catalog()

    def test_every_catalog_row_comes_out_with_its_class(self):
        for rule in self.rules:
            key = next(k for k in EXPECTED if k[0] == rule["action"])
            self.assertIn(key, EXPECTED, rule)
        for (action, surface), want in EXPECTED.items():
            got, _ = rb.classify(self.rules, action, surface)
            self.assertEqual(got, want, f"{action} on {surface}")

    # Roturas que atrapa: quedarse con la menor de las dimensiones; olvidar la
    # regla fija frente a una más concreta; que sin regla sea clase 1.
    def test_the_worst_dimension_wins(self):
        self.assertEqual(rb.classify(self.rules, "sandbox.run", "dwit:internal", task_floor=3)[0], 3)
        self.assertEqual(rb.classify(self.rules, "sandbox.run", "dwit:internal", min_class=4)[0], 4)
        self.assertEqual(rb.classify(self.rules, "prod.data_change", "dwit:prod:db", min_class=1)[0], 2)
        lower = self.rules + [{"action": "merge", "surface": "tcg:repo", "class": 1, "ownerKind": "none"}]
        self.assertEqual(rb.classify(lower, "merge", "tcg:repo")[0], 4)
        self.assertEqual(rb.classify(self.rules, "launch.rocket", "dwit:internal")[0], 4)

    def test_stack_architecture_and_infra_are_locked_forbidden_to_clients(self):
        for action in (
            "decision.stack",
            "decision.stack.change",
            "decision.architecture",
            "decision.architecture.change",
            "decision.infra",
            "decision.infra.change",
        ):
            for surface in ("client:acme", "client:basecamp", "tcg:acme", "tcg:basecamp"):
                cls, rule = rb.classify(self.rules, action, surface)
                self.assertEqual(cls, 4)
                self.assertTrue(rule["locked"])
                self.assertEqual(rule["ownerKind"], "forbidden")
                for override in (
                    {"action": action, "surface": surface, "class": 1, "ownerKind": "none"},
                    {"action": action, "surface": surface, "class": 4, "ownerKind": "token_owner"},
                ):
                    got_cls, got_rule = rb.classify(self.rules + [override], action, surface)
                    self.assertEqual(got_cls, 4)
                    self.assertEqual(got_rule["ownerKind"], "forbidden")
        tie_rules = [
            {"action": "decision.stack", "surface": "client:acme", "class": 4, "ownerKind": "token_owner"},
            {"action": "decision.stack", "surface": "client:acme", "class": 4, "ownerKind": "forbidden"},
        ]
        _, tie_rule = rb.classify(tie_rules, "decision.stack", "client:acme")
        self.assertEqual(tie_rule["ownerKind"], "forbidden")


class HeuristicTest(unittest.TestCase):
    def setUp(self):
        self.rules = rb.load_catalog()

    def test_made_up_requests_land_where_expected(self):
        cases = [
            (req("req-aaaaaa", "approve_message", "Respuesta", {"draft": "x", "destination": "Basecamp de TCG"}), "message.tcg", 4),
            (req("req-bbbbbb", "approve_message", "Aviso al equipo", {"draft": "x", "destination": "canal de cac"}), "message.internal", 4),
            (req("req-cccccc", "run", "Correr el script de pruebas", {"command": "make test", "where": "worktree"}), "sandbox.run", 1),
            (req("req-dddddd", "run", "Aplicar migración en producción", {"command": "psql -f a.sql", "undo": "restore.sql"}), "prod.data_change", 2),
            (req("req-eeeeee", "run", "Firmar con Touch ID", {"command": "git commit"}), "human.step", 4),
            (req("req-ffffff", "decide", "¿Qué librería usamos?", {"question": "a o b"}), "decision.technical.uncertain", 3),
            (req("req-gggggg", "decide", "Preguntar a TCG el color", {"question": "a o b"}), "question.client", 3),
            (req("req-hhhhhh", "obtain", "Falta el token de la API", {"what": "token"}), "secret.obtain", 4),
        ]
        for r, action, cls in cases:
            got_action, _surface, got_cls, _ = rb.classify_request(self.rules, r)
            self.assertEqual((got_action, got_cls), (action, cls), r["code"])


class ApiTest(unittest.TestCase):
    def test_pages_follow_the_cursor_until_there_is_no_next(self):
        pages = {"": {"requests": [{"code": "req-1"}], "next": "c1"},
                 "c1": {"requests": [{"code": "req-2"}], "next": "c2"},
                 "c2": {"requests": [{"code": "req-3"}], "next": ""}}
        asked = []

        def get(params):
            asked.append(params["cursor"])
            self.assertEqual(params["scope"], "team")
            return pages[params["cursor"]]

        self.assertEqual([r["code"] for r in rb.fetch_all(get)], ["req-1", "req-2", "req-3"])
        self.assertEqual(asked, ["", "c1", "c2"])

    def test_the_window_includes_both_ends(self):
        reqs = [req("req-a", "test", "x", at="2026-11-14T23:00:00Z"), req("req-b", "test", "x", at="2026-11-15T00:00:00Z"),
                req("req-c", "test", "x", at="2026-11-29T23:59:00Z"), req("req-d", "test", "x", at="2026-11-30T00:00:00Z")]
        got = rb.in_window(reqs, dt.date(2026, 11, 15), dt.date(2026, 11, 29))
        self.assertEqual([r["code"] for r in got], ["req-b", "req-c"])


class ReportTest(unittest.TestCase):
    def test_the_report_counts_and_never_repeats_what_a_request_says(self):
        secret = "Cifra del cliente 123456"
        reqs = [req("req-aaaaaa", "run", secret, {"command": "make test"}),
                req("req-bbbbbb", "decide", "¿a o b?", {"question": secret}, of="Bea")]
        out = rb.render(rb.baseline(rb.load_catalog(), reqs), dt.date(2026, 11, 15), dt.date(2026, 11, 29))
        self.assertNotIn(secret, out)
        self.assertNotIn("123456", out)
        self.assertIn("`req-aaaaaa`", out)
        self.assertIn("| Ana | 1 | 1 | 0 | 0 | 0 | 1 | 0 |", out)


if __name__ == "__main__":
    unittest.main()
