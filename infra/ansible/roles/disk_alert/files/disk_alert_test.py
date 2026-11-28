"""Pruebas del aviso de disco: python3 -I infra/ansible/roles/disk_alert/files/disk_alert_test.py"""

import os
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import disk_alert  # noqa: E402

NOW = 1_800_000_000


class Due(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.state = self.tmp.name

    def tearDown(self):
        self.tmp.cleanup()

    def test_under_the_threshold_nobody_is_told(self):
        self.assertFalse(disk_alert.due(self.state, "/", 79, 80, 6, NOW))

    def test_at_the_threshold_it_tells_once_and_repeats_only_after_the_interval(self):
        self.assertTrue(disk_alert.due(self.state, "/", 80, 80, 6, NOW))
        disk_alert.mark(self.state, "/", NOW)
        self.assertFalse(disk_alert.due(self.state, "/", 85, 80, 6, NOW + 3600))
        self.assertTrue(disk_alert.due(self.state, "/", 85, 80, 6, NOW + 6 * 3600))

    def test_going_down_and_up_again_tells_again_without_waiting(self):
        disk_alert.mark(self.state, "/", NOW)
        self.assertFalse(disk_alert.due(self.state, "/", 60, 80, 6, NOW + 60))
        self.assertTrue(disk_alert.due(self.state, "/", 81, 80, 6, NOW + 120))


class Main(unittest.TestCase):
    def run_main(self, percent, post):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.state_dir = tmp.name
        env = {"CAC_TOKEN": "t", "STATE_DIRECTORY": tmp.name, "DISK_ALERT_PATHS": "/", "CAC_ORG_ID": "org-1"}
        with mock.patch.dict(os.environ, env), \
                mock.patch.object(disk_alert, "usage", return_value=(percent, 40.0, 387.0)), \
                mock.patch.object(disk_alert, "api", side_effect=post) as api:
            code = disk_alert.main([])
        return code, api

    def test_a_full_disk_posts_to_the_owners_bell_with_the_host_and_the_percent(self):
        code, api = self.run_main(86, lambda *a, **k: 201)
        self.assertEqual(code, 0)
        _, _, method, route, body = api.call_args.args
        self.assertEqual((method, route), ("POST", "/api/v1/notifications/self"))
        self.assertIn("86 %", body["title"])
        self.assertLessEqual(len(body["title"]), 120)
        self.assertEqual(body["orgId"], "org-1")

    def test_a_disk_with_room_posts_nothing(self):
        _, api = self.run_main(50, lambda *a, **k: 201)
        api.assert_not_called()

    def test_a_failed_post_is_retried_next_time_and_fails_the_run(self):
        def down(*a, **k):
            raise OSError("connection refused")
        code, _ = self.run_main(90, down)
        self.assertEqual(code, 1)
        self.assertEqual(os.listdir(self.state_dir), [], "un aviso que no llegó quedó apuntado como enviado")


if __name__ == "__main__":
    unittest.main()
