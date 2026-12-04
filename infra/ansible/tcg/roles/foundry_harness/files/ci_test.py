"""In CI the suites that need outside tools fail when the tool is missing instead of skipping."""
import importlib
import os
import shutil
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

SUITES = {"render_test": "Rendered", "apply_queue_test": "RealPostgres", "git_wrapper_test": "GitWrapper"}


def load(name, ci):
    env = {k: v for k, v in os.environ.items() if k not in ("CI", "ANSIBLE_PLAYBOOK")}
    if ci:
        env["CI"] = "true"
    with mock.patch.dict(os.environ, env, clear=True), mock.patch.object(shutil, "which", return_value=None):
        sys.modules.pop(name, None)
        try:
            return importlib.import_module(name)
        finally:
            sys.modules.pop(name, None)


class MissingTools(unittest.TestCase):
    def test_outside_ci_a_missing_tool_skips(self):
        for name, cls in SUITES.items():
            self.assertTrue(getattr(getattr(load(name, False), cls), "__unittest_skip__", False), name)

    def test_in_ci_a_missing_tool_does_not_skip(self):
        for name, cls in SUITES.items():
            self.assertFalse(getattr(getattr(load(name, True), cls), "__unittest_skip__", False), name)

    def test_in_ci_render_fails_loudly_without_ansible(self):
        module = load("render_test", True)
        with mock.patch.object(module, "ansible", return_value=None):
            with self.assertRaisesRegex(RuntimeError, "CI=true"):
                module.Rendered.setUpClass()


if __name__ == "__main__":
    unittest.main()
