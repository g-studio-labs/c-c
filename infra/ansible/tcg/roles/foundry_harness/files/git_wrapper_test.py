"""Real git, a throwaway repo, a real ssh signing key: the wrapper must stop a push of an unsigned commit."""
import importlib.machinery
import importlib.util
import os
import pathlib
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WRAPPER = os.path.join(HERE, "git-wrapper")


def load():
    loader = importlib.machinery.SourceFileLoader("git_wrapper", WRAPPER)
    spec = importlib.util.spec_from_loader("git_wrapper", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


@unittest.skipUnless((shutil.which("git") and shutil.which("ssh-keygen")) or os.environ.get("CI") == "true", "needs git and ssh-keygen")
class GitWrapper(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR"))
        self.addCleanup(self.tmp.cleanup)
        t = self.tmp.name
        self.env = dict(os.environ, HOME=t, GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=t + "/gitconfig", GIT_WRAPPER_REAL=shutil.which("git"))
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "t", "-f", t + "/key"], check=True)
        pub = pathlib.Path(t, "key.pub").read_text().split()
        pathlib.Path(t, "signers").write_text("t@example.invalid %s %s\n" % (pub[0], pub[1]))
        for k, v in (("user.name", "t"), ("user.email", "t@example.invalid"), ("gpg.format", "ssh"), ("user.signingkey", t + "/key.pub"),
                     ("gpg.ssh.allowedSignersFile", t + "/signers"), ("commit.gpgsign", "true"), ("init.defaultBranch", "main")):
            self.git("config", "--global", k, v, cwd=t)
        self.git("init", "-q", "--bare", t + "/remote.git", cwd=t)
        self.repo = t + "/work"
        self.git("init", "-q", self.repo, cwd=t)
        self.git("remote", "add", "origin", t + "/remote.git", cwd=self.repo)

    def git(self, *args, cwd=None, check=True):
        return subprocess.run([shutil.which("git")] + list(args), cwd=cwd or self.repo, env=self.env, capture_output=True, text=True, check=check)

    def wrapped(self, *args):
        return subprocess.run(["python3", "-I", WRAPPER] + list(args), cwd=self.repo, env=self.env, capture_output=True, text=True)

    def commit(self, name, signed):
        pathlib.Path(self.repo, name).write_text(name)
        self.git("add", name)
        self.git("-c", "commit.gpgsign=%s" % ("true" if signed else "false"), "commit", "-q", "-m", name)

    def test_a_signed_commit_is_pushed(self):
        self.commit("a", True)
        out = self.wrapped("push", "origin", "main")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertIn("main", self.git("ls-remote", "origin", cwd=self.repo).stdout)

    def test_an_unsigned_commit_is_refused_and_nothing_reaches_the_remote(self):
        self.commit("a", True)
        self.commit("b", False)
        out = self.wrapped("push", "origin", "main")
        self.assertEqual(out.returncode, 1)
        self.assertIn("without a good signature", out.stderr)
        self.assertEqual(self.git("ls-remote", "origin", cwd=self.repo).stdout, "")

    def test_a_commit_signed_by_an_unknown_key_is_refused(self):
        self.commit("a", True)
        pathlib.Path(self.tmp.name, "signers").write_text("")
        self.assertEqual(self.wrapped("push", "origin", "main").returncode, 1)

    def test_global_options_an_alias_and_other_refspecs_do_not_get_around_it(self):
        self.commit("a", True)
        self.git("checkout", "-q", "-b", "side")
        self.commit("b", False)
        self.git("checkout", "-q", "main")
        self.git("config", "alias.p", "push")
        self.git("config", "alias.sh", "!git push")
        for args in (("push", "origin", "side:other"), ("push", "--all", "origin"), ("-C", self.repo, "push", "origin", "side"), ("-c", "push.default=simple", "push", "origin", "side:x"),
                     ("p", "origin", "side"), ("sh", "origin", "side")):
            self.assertEqual(self.wrapped(*args).returncode, 1, args)
        self.assertEqual(self.git("ls-remote", "origin", cwd=self.repo).stdout, "")
        self.git("checkout", "-q", "side")
        for args in (("push", "-u", "origin", "HEAD"), ("-C", self.repo, "push", "origin", "main", "side")):
            self.assertEqual(self.wrapped(*args).returncode, 1, args)

    def test_a_push_whose_commits_cannot_be_listed_is_refused(self):
        bare = os.path.join(self.tmp.name, "norepo")
        os.makedirs(bare)
        env = dict(self.env, GIT_CEILING_DIRECTORIES=self.tmp.name)
        out = subprocess.run(["python3", "-I", WRAPPER, "push", "origin", "main"], cwd=bare, env=env, capture_output=True, text=True)
        self.assertEqual(out.returncode, 1)
        self.assertIn("could not list the commits", out.stderr)

    def test_what_is_not_a_push_passes_through(self):
        self.commit("a", False)
        out = self.wrapped("log", "--oneline")
        self.assertEqual(out.returncode, 0)
        self.assertIn("a", out.stdout)
        self.assertEqual(self.wrapped("push", "--dry-run", "origin", "main").returncode, 0)

    def test_commits_already_on_the_remote_are_not_checked_again(self):
        self.commit("a", False)
        self.git("push", "-q", "origin", "main")
        self.git("fetch", "-q", "origin")
        self.commit("b", True)
        self.assertEqual(self.wrapped("push", "origin", "main").returncode, 0)

    def test_split_finds_the_subcommand_after_options_with_values(self):
        w = load()
        self.assertEqual(w.split(["-C", "x", "-c", "a=b", "--no-pager", "push", "o"]), (["-C", "x", "-c", "a=b", "--no-pager"], "push", ["o"]))


if __name__ == "__main__":
    unittest.main()
