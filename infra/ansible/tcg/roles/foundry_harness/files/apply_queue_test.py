import io
import json
import os
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import threading
import unittest
import unittest.mock
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import apply_queue as q  # noqa: E402
import autobackup  # noqa: E402
import ensayo  # noqa: E402

REF = "abcdefghijklmnopqrst"


def slurp(path):
    with open(path) as f:
        return f.read()

APPLY = """
create table if not exists dwit_backup.items_20990101 as select * from public.items;
insert into dwit_backup.defs_20990101 (name, def) select 'f', pg_get_functiondef('public.f()'::regprocedure);
insert into dwit_backup.defs_20990101 (name, def) select 'v', pg_get_viewdef('public.v'::regclass);
insert into dwit_backup.defs_20990101 (name, def) select policyname, qual from pg_policies where tablename = 'items' and policyname = 'p';
insert into dwit_backup.defs_20990101 (name, def) select tgname, pg_get_triggerdef(oid) from pg_trigger where tgname = 't' and tgrelid = 'public.items'::regclass;
update public.items set label = 'x' where label is null;
create or replace function public.f() returns int language sql as $$ select 1 $$;
create or replace view public.v as select 1;
drop policy if exists p on public.items;
drop trigger if exists t on public.items;
"""
BACKUP = "create table if not exists dwit_backup.items_20990101 as select * from public.items;\n"
# In CI a missing tool fails these tests instead of skipping them.
IN_CI = os.environ.get("CI") == "true"
HAVE_PG = bool(ensayo.shutil.which("initdb") and ensayo.shutil.which("psql") and ensayo.shutil.which("pg_ctl"))


def fake_rehearse(pkg, migrations, engine_factory=None, base=None, plan=None, change="apply.sql"):
    """The verdict a clean package gets: dynamic when the package brings migrations, as the real ensayo decides."""
    found = migrations and os.path.isdir(migrations) and any(n.endswith(".sql") for n in os.listdir(migrations))
    return {"mode": "dynamic" if found else "static-only", "reasons": []}


MIGRATION = "create table public.items (id int primary key, label text);\n"
DML_ONLY = BACKUP + "update public.items set label = 'x' where label is null;\n"


class Base(unittest.TestCase):
    # The queue's own tests use a clean verdict; the classes that run a real Postgres set this.
    REAL_ENSAYO = False

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        if not self.REAL_ENSAYO:
            patcher = mock.patch.object(q.ensayo, "rehearse", side_effect=fake_rehearse)
            patcher.start()
            self.addCleanup(patcher.stop)
        q.QUEUE = self.tmp.name + "/queue"
        q.STAGE = self.tmp.name + "/stage"
        q.SCRIPTS = self.tmp.name + "/scripts"
        q.AUTO_HOME = self.tmp.name + "/apply-home"
        # The runner's own copy of the repo's migrations; sql_job mirrors the package's folder into it unless a test says otherwise.
        self.repo_dir = self.tmp.name + "/repo-migrations"
        os.makedirs(self.repo_dir)
        patcher = mock.patch.object(q, "REPO_MIGRATIONS", self.repo_dir)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.results_dir = q.AUTO_HOME + "/results"
        os.makedirs(q.SCRIPTS)
        for name in ("prod-apply.sh", "prod-deploy-fn.sh"):
            p = os.path.join(q.SCRIPTS, name)
            with open(p, "w") as f:
                f.write('#!/bin/sh\necho "$@" > "$(dirname "$0")/last-%s"\necho "$PROD_APPLY_ENSAYO" > "$(dirname "$0")/ensayo-%s"\necho "$PROD_APPLY_AUTO_STAMP" > "$(dirname "$0")/stamp-%s"\nfor f in auto-backup.sql restore-auto.sql auto-size.sql; do [ -f "$2/$f" ] && cp "$2/$f" "$(dirname "$0")/last-$f"; done\n[ -z "$FAIL" ]\n' % (name, name, name))
            os.chmod(p, os.stat(p).st_mode | stat.S_IXUSR)

    def job(self, name, job, ready=True, files=()):
        d = os.path.join(q.QUEUE, "pending", name)
        os.makedirs(d)
        with open(d + "/job.json", "w") as f:
            json.dump(job, f)
        for rel in files:
            os.makedirs(os.path.dirname(os.path.join(d, rel)), exist_ok=True)
            open(os.path.join(d, rel), "w").close()
        if ready:
            open(d + "/READY", "w").close()
        return d

    def sql_job(self, name="a", apply=APPLY, drop=(), mode="apply", extra=None, files=None, migrations=True, repo="mirror"):
        pkg = {"dry-run.sql": "select 1;", "apply.sql": apply, "restore.sql": "select 2;", "verify.sql": "select 3;"}
        if migrations and not any(k.startswith("supabase/migrations/") for k in (files or {})):
            pkg["supabase/migrations/001_base.sql"] = MIGRATION
        pkg.update(files or {})
        for f in drop:
            pkg.pop(f)
        job = {"kind": "sql", "ref": REF, "task": "proj-12", "mode": mode}
        job.update(extra or {})
        d = self.job(name, job)
        for rel, text in pkg.items():
            os.makedirs(os.path.dirname(os.path.join(d, rel)), exist_ok=True)
            with open(os.path.join(d, rel), "w") as f:
                f.write(text)
        if repo == "mirror":
            repo = {k.rsplit("/", 1)[1]: v for k, v in pkg.items() if k.startswith("supabase/migrations/")}
        shutil.rmtree(os.path.join(self.repo_dir, REF), ignore_errors=True)
        if repo is not None:
            os.makedirs(os.path.join(self.repo_dir, REF))
            for name, text in repo.items():
                with open(os.path.join(self.repo_dir, REF, name), "w") as f:
                    f.write(text)
        return d

    def result(self, folder="failed"):
        names = os.listdir(os.path.join(q.QUEUE, folder))
        self.assertEqual(len(names), 1)
        with open(os.path.join(q.QUEUE, folder, names[0], "result.txt")) as f:
            return f.read()

    def refused(self, reason, **kw):
        shutil.rmtree(q.QUEUE, ignore_errors=True)
        for leftover in ("last-prod-apply.sh",):
            if os.path.exists(os.path.join(q.SCRIPTS, leftover)):
                os.remove(os.path.join(q.SCRIPTS, leftover))
        self.sql_job(**kw)
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"), "the script must not run")
        text = self.result("failed")
        self.assertIn("REFUSED", text)
        self.assertIn(reason, text)

    def accepted(self, **kw):
        shutil.rmtree(q.QUEUE, ignore_errors=True)
        self.sql_job(**kw)
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1, "refused: " + (self.result("failed") if os.path.isdir(q.QUEUE + "/failed") and os.listdir(q.QUEUE + "/failed") else ""))

    def last(self, script):
        with open(os.path.join(q.SCRIPTS, "last-" + script)) as f:
            return f.read().split()

    def rehearsed(self):
        with open(os.path.join(q.SCRIPTS, "ensayo-prod-apply.sh")) as f:
            return f.read().split()


class Queue(Base):
    def test_a_ready_sql_package_runs_prod_apply_on_a_staged_copy_and_lands_in_done(self):
        d = self.sql_job()
        q.main()
        argv = self.last("prod-apply.sh")
        self.assertEqual((argv[0], argv[2]), (REF, "proj-12"))
        self.assertNotEqual(os.path.realpath(argv[1]), os.path.realpath(d))
        self.assertTrue(argv[1].startswith(q.STAGE))
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1)
        self.assertFalse(os.path.exists(d))
        self.assertEqual(os.listdir(q.STAGE), [], "the staged copy is removed")

    def test_without_migrations_a_package_that_only_changes_rows_is_static_only(self):
        self.sql_job(apply=DML_ONLY, migrations=False)
        q.main()
        self.assertEqual(self.rehearsed(), ["static-only"])

    def test_without_migrations_a_package_that_changes_the_schema_is_refused(self):
        for apply in (APPLY, BACKUP + "alter table public.items add column extra int;\n", BACKUP + "create index items_label on public.items (label);\n"):
            self.refused("needs-migrations", apply=apply, migrations=False)

    REAL_SCHEMA = {"001_base.sql": MIGRATION, "002_other.sql": "create table public.other (id int);\n"}

    def test_a_hand_made_migrations_folder_is_not_the_repo_even_if_it_creates_the_touched_table(self):
        # The cc7c finding: one file with only the table apply.sql touches made the ensayo run without the real schema.
        self.refused("migrations-not-the-repo's: missing: 002_other.sql", repo=self.REAL_SCHEMA,
                     files={"supabase/migrations/001_base.sql": MIGRATION})
        self.refused("migrations-not-the-repo's: missing: 001_base.sql, 002_other.sql; not in the repo: 999_mine.sql", repo=self.REAL_SCHEMA,
                     files={"supabase/migrations/999_mine.sql": "create table items (id int primary key);\n"})

    def test_a_migration_that_differs_from_the_repo_by_one_byte_is_refused(self):
        self.refused("differs from the repo: 002_other.sql", repo=self.REAL_SCHEMA,
                     files={"supabase/migrations/001_base.sql": MIGRATION, "supabase/migrations/002_other.sql": "create table public.other (id bigint);\n"})

    def test_the_repo_folder_is_accepted_whole_and_extra_files_are_not(self):
        self.accepted(repo=self.REAL_SCHEMA, files={"supabase/migrations/" + k: v for k, v in self.REAL_SCHEMA.items()})
        self.refused("not in the repo: 003_extra.sql", repo=self.REAL_SCHEMA,
                     files={"supabase/migrations/" + k: v for k, v in dict(self.REAL_SCHEMA, **{"003_extra.sql": "select 1;\n"}).items()})

    def test_migrations_with_no_copy_of_the_repo_to_compare_with_are_refused(self):
        self.refused("migrations-not-the-repo's: the runner has no copy of the repo's migrations for this project", repo=None)
        self.refused("the runner's copy of the repo's migrations is empty", repo={})
        with mock.patch.object(q, "REPO_MIGRATIONS", ""):
            self.refused("the runner has no copy of the repo's migrations to compare with")

    def test_the_repo_s_schema_must_create_what_apply_writes(self):
        # Even the real folder does not excuse an apply.sql that changes a table the schema never creates.
        other = {"001_other.sql": "create table public.other (id int);\n"}
        self.refused("migrations-incomplete: apply.sql changes public.items", repo=other, files={"supabase/migrations/001_other.sql": other["001_other.sql"]})

    def test_the_repo_s_tables_may_be_created_in_any_file_or_altered_later(self):
        schema = {"001_a.sql": "create table public.other (id int);\n", "002_b.sql": "create table items (id int primary key);\n"}
        self.accepted(repo=schema, files={"supabase/migrations/" + k: v for k, v in schema.items()})

    def test_a_table_created_by_apply_itself_needs_no_migration(self):
        self.accepted(apply=BACKUP + "create table public.fresh (id int);\ninsert into public.fresh values (1);\n")

    def test_a_restore_that_changes_the_schema_needs_migrations_too(self):
        self.refused("needs-migrations: restore.sql", mode="restore", migrations=False, files={"restore.sql": BACKUP + "alter table public.items drop column if exists extra;\n"})

    def test_a_restore_job_is_checked_and_backed_up_like_an_apply(self):
        self.sql_job(mode="restore", drop=("apply.sql",), files={"restore.sql": BACKUP + "update public.items set label = null where id = 1;\n"})
        q.main()
        self.assertEqual(self.last("prod-apply.sh")[-1], "restore")
        self.assertIn(autobackup.backup_name(slurp(os.path.join(q.SCRIPTS, "stamp-prod-apply.sh")).strip(), "public", "items"),
                      slurp(os.path.join(q.SCRIPTS, "last-auto-backup.sql")))

    def test_a_restore_that_drops_or_empties_a_live_table_is_refused(self):
        self.refused("restore.sql: drops-live-table", mode="restore", files={"restore.sql": "truncate public.items;\ndrop table public.items;\n"})
        self.refused("restore.sql: no-row-backup", mode="restore", files={"restore.sql": "update public.items set label = null where id = 1;\n"})

    def test_a_restore_needs_its_dry_run_too(self):
        self.refused("missing-dry-run", mode="restore", drop=("dry-run.sql",), files={"restore.sql": BACKUP})

    def test_a_restore_is_rehearsed_with_restore_sql_as_its_change(self):
        seen = {}

        def fake(pkg, migrations, base=None, plan=None, change="apply.sql"):
            seen["change"] = change
            return {"mode": "dynamic", "reasons": []}

        with mock.patch.object(q.ensayo, "rehearse", side_effect=fake):
            self.sql_job(mode="restore", files={"restore.sql": BACKUP})
            q.main()
        self.assertEqual(seen["change"], "restore.sql")

    def function_backup(self, name="20990101T000000Z-v3", absent=False, function="my-fn"):
        d = os.path.join(q.AUTO_HOME, "backups", REF, function, name)
        os.makedirs(d)
        with open(d + "/meta.json", "w") as f:
            json.dump({"absent": absent, "verify_jwt": True}, f)
        return d

    def test_a_function_restore_takes_only_a_backup_the_runner_took(self):
        backup = self.function_backup()
        self.job("a", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "my-fn", "mode": "restore", "backup": os.path.basename(backup), "source": "src"}, files=["src/meta.json"])
        q.main()
        argv = self.last("prod-deploy-fn.sh")
        self.assertEqual((argv[2], argv[4]), (backup, "restore"))

    def test_a_function_restore_from_the_package_or_an_unknown_backup_is_refused(self):
        self.function_backup()
        self.function_backup(function="other-fn", absent=True)
        for i, extra in enumerate(({"source": "src"}, {"backup": "../../../etc"}, {"backup": "20990101T000000Z-v9"}, {"backup": "20990101T000000Z-v3/.."},
                                   {"backup": "../other-fn/20990101T000000Z-v3"})):
            job = {"kind": "fn", "ref": REF, "task": "proj-12", "function": "my-fn", "mode": "restore"}
            job.update(extra)
            self.job("r%d" % i, job, files=["src/meta.json"])
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), 5)

    # rev-cc7c #4: what the runner keeps stays where sessions cannot write.
    def test_a_function_restore_from_a_backup_others_can_write_is_refused(self):
        backup = self.function_backup()
        chain = [backup + "/meta.json", backup, os.path.dirname(backup), os.path.join(q.AUTO_HOME, "backups")]
        for i, path in enumerate(chain):
            mode = os.stat(path).st_mode & 0o7777
            os.chmod(path, mode | 0o020)
            self.job("w%d" % i, {"kind": "fn", "ref": REF, "task": "proj-12", "function": "my-fn", "mode": "restore", "backup": os.path.basename(backup)})
            q.main()
            os.chmod(path, mode)
            self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"), path)
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), len(chain))
        self.assertIn("others can write", slurp(os.path.join(q.QUEUE, "failed", sorted(os.listdir(q.QUEUE + "/failed"))[0], "result.txt")))

    @unittest.skipUnless(shutil.which("setfacl") or IN_CI, "setfacl is not installed")
    def test_results_are_not_group_writable_even_under_a_default_acl(self):
        os.makedirs(q.AUTO_HOME, exist_ok=True)
        subprocess.run(["setfacl", "-d", "-m", "g::rwx", q.AUTO_HOME], check=True)
        self.sql_job()
        q.main()
        results = os.path.join(q.AUTO_HOME, "results")
        self.assertEqual(os.stat(results).st_mode & 0o022, 0)
        for name in os.listdir(results):
            self.assertEqual(os.stat(os.path.join(results, name)).st_mode & 0o022, 0, name)

    def test_the_runner_writes_its_own_backup_files_into_the_staged_copy_and_keeps_the_list(self):
        self.sql_job(apply=BACKUP + "update public.items set label = 'x' where id = 1;\n")
        q.main()
        backup = slurp(os.path.join(q.SCRIPTS, "last-auto-backup.sql"))
        stamp = slurp(os.path.join(q.SCRIPTS, "stamp-prod-apply.sh")).strip()
        self.assertRegex(stamp, r"^\d{14}$")
        self.assertIn(autobackup.backup_name(stamp, "public", "items"), backup)
        self.assertIn("pg_total_relation_size", slurp(os.path.join(q.SCRIPTS, "last-auto-size.sql")))
        with open(os.path.join(q.AUTO_HOME, "auto", stamp + ".json")) as f:
            self.assertEqual(json.load(f)["tables"], [["public", "items"]])

    def test_backup_files_a_session_leaves_in_the_package_are_replaced(self):
        self.sql_job(files={"auto-backup.sql": "select 'mine';", "restore-auto.sql": "select 'mine';", "auto-size.sql": "select 'mine';"})
        q.main()
        for name in ("auto-backup.sql", "restore-auto.sql", "auto-size.sql"):
            self.assertNotIn("mine", slurp(os.path.join(q.SCRIPTS, "last-" + name)))

    def test_a_restore_auto_job_builds_its_restore_from_the_saved_list(self):
        os.makedirs(os.path.join(q.AUTO_HOME, "auto"))
        with open(os.path.join(q.AUTO_HOME, "auto", "20990101000000.json"), "w") as f:
            json.dump({"tables": [["public", "items"], ["private", "z"]]}, f)
        self.sql_job(mode="restore-auto", drop=("apply.sql", "dry-run.sql", "restore.sql", "verify.sql"), extra={"stamp": "20990101000000"})
        q.main()
        self.assertEqual(self.last("prod-apply.sh")[-1], "restore-auto")
        restore = slurp(os.path.join(q.SCRIPTS, "last-restore-auto.sql"))
        self.assertIn(autobackup.backup_name("20990101000000", "private", "z"), restore)
        self.assertIn(autobackup.backup_name("20990101000000", "public", "items"), restore)

    def test_a_restore_auto_job_with_an_unknown_or_malformed_stamp_is_refused(self):
        os.makedirs(q.AUTO_HOME + "/auto", exist_ok=True)
        with open(q.AUTO_HOME + "/elsewhere.json", "w") as f:
            json.dump({"tables": [["public", "items"]]}, f)
        for stamp in ("20990101000000", "../elsewhere", "../../etc/passwd", "", "2099"):
            shutil.rmtree(q.QUEUE, ignore_errors=True)
            self.sql_job(mode="restore-auto", drop=("apply.sql", "dry-run.sql", "restore.sql", "verify.sql"), extra={"stamp": stamp})
            q.main()
            self.assertIn("REFUSED", self.result("failed"), stamp)
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))

    def records(self):
        if not os.path.isdir(self.results_dir):
            return []
        out = []
        for name in sorted(os.listdir(self.results_dir)):
            with open(os.path.join(self.results_dir, name)) as f:
                out.append(json.load(f))
        return out

    def test_every_job_leaves_a_record_with_its_task_and_status(self):
        self.sql_job(name="ok1", apply=BACKUP + "update public.items set label = 'x' where id = 1;\n")
        q.main()
        (rec,) = self.records()
        self.assertEqual((rec["task"], rec["kind"], rec["mode"], rec["status"], rec["job"]), ("proj-12", "sql", "apply", "ok", "ok1"))
        self.assertRegex(rec["auto_backup"], r"^\d{14}$")
        self.assertEqual(rec["ensayo"], "dynamic")

    def test_a_failing_script_leaves_a_failed_record(self):
        self.sql_job()
        with mock.patch.dict(os.environ, {"FAIL": "1"}):
            q.main()
        self.assertEqual([r["status"] for r in self.records()], ["failed"])

    def test_a_refused_job_leaves_a_record_with_the_reason(self):
        self.sql_job(drop=("verify.sql",))
        q.main()
        (rec,) = self.records()
        self.assertEqual(rec["status"], "refused")
        self.assertIn("missing-verify", rec["reason"])
        self.assertEqual(rec["task"], "proj-12")

    def test_a_job_that_is_not_even_json_leaves_a_record_without_a_task(self):
        d = self.job("junk", {})
        with open(d + "/job.json", "w") as f:
            f.write("[1, 2")
        q.main()
        (rec,) = self.records()
        self.assertEqual((rec["status"], rec["task"]), ("refused", ""))

    def test_a_function_job_leaves_a_record_naming_the_function(self):
        d = self.job("f1", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "sync-prices", "source": "src"}, files=["src/index.ts"])
        q.main()
        (rec,) = self.records()
        self.assertEqual((rec["kind"], rec["function"], rec["status"], rec["mode"]), ("fn", "sync-prices", "ok", "deploy"))

    def test_a_script_that_never_finishes_is_recorded_as_failed(self):
        d = self.sql_job()

        def never(*args, **kw):
            raise q.subprocess.TimeoutExpired("x", 1)
        q.process(d, run=never)
        (rec,) = self.records()
        self.assertEqual(rec["status"], "failed")
        self.assertIn("30 minutes", rec["reason"])
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), 1)

    def test_a_results_directory_that_cannot_be_written_does_not_stop_the_job(self):
        os.makedirs(q.AUTO_HOME)
        with open(q.AUTO_HOME + "/results", "w") as f:
            f.write("a file where the directory should be")
        self.sql_job()
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1)

    def test_a_package_not_marked_ready_is_left_alone(self):
        d = self.job("a", {"kind": "sql", "ref": REF, "task": "proj-12"}, ready=False)
        q.main()
        self.assertTrue(os.path.isdir(d))
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))

    def test_a_failing_script_sends_the_job_to_failed_with_its_output(self):
        self.sql_job()
        os.environ["FAIL"] = "1"
        self.addCleanup(os.environ.pop, "FAIL")
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), 1)

    def test_a_job_that_does_not_validate_runs_nothing(self):
        bad = [
            {"kind": "sql", "ref": "x;rm -rf /", "task": "proj-12"},
            {"kind": "sql", "ref": REF, "task": "not a task"},
            {"kind": "sql", "ref": REF, "task": "proj-12", "mode": "drop"},
            {"kind": "shell", "ref": REF, "task": "proj-12"},
            {"kind": "fn", "ref": REF, "task": "proj-12", "function": "../x", "source": "src"},
            {"kind": "fn", "ref": REF, "task": "proj-12", "function": "f", "source": "../../etc"},
        ]
        for i, job in enumerate(bad):
            self.job("b%d" % i, job, files=["src/x"])
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), len(bad))
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))

    def test_each_validation_failure_is_refused_for_its_own_reason(self):
        cases = [
            ("ref is not a project ref", {"ref": "x;rm -rf /"}),
            ("task is not a cac ref", {"task": "not a task"}),
            ("unknown mode", {"mode": "drop"}),
            ("migrations must be supabase/migrations", {"migrations": "nope"}),
            ("migrations must be supabase/migrations", {"migrations": "../../.."}),
        ]
        for i, (reason, extra) in enumerate(cases):
            shutil.rmtree(q.QUEUE, ignore_errors=True)
            self.sql_job("c%d" % i, extra=extra)
            q.main()
            self.assertIn(reason, self.result(), reason)
        shutil.rmtree(q.QUEUE, ignore_errors=True)
        self.job("f", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "f", "source": "../../etc"}, files=["src/x"])
        q.main()
        self.assertIn("path leaves the job directory", self.result())

    def test_a_crash_of_the_static_check_refuses_the_package(self):
        with mock.patch.object(q.sqlcheck, "check_apply_sql", side_effect=RuntimeError("boom")):
            self.sql_job()
            q.main()
        self.assertIn("check-error", self.result())
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))

    def test_an_ensayo_that_cannot_run_refuses_the_package(self):
        with mock.patch.object(q.ensayo, "rehearse", side_effect=ensayo.EnsayoError("no server")):
            self.sql_job()
            q.main()
        self.assertIn("ensayo-error: no server", self.result())
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))

    def test_a_function_job_passes_function_source_and_mode(self):
        self.job("a", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "my-fn", "source": "src", "mode": "dry-run"}, files=["src/x"])
        q.main()
        argv = self.last("prod-deploy-fn.sh")
        self.assertEqual((argv[0], argv[1], argv[3], argv[4]), (REF, "my-fn", "proj-12", "dry-run"))
        self.assertTrue(argv[2].startswith(os.path.realpath(q.STAGE)) and argv[2].endswith("/src"))

    def fn_job(self, config, **files):
        shutil.rmtree(q.QUEUE, ignore_errors=True)
        pkg = {"src/supabase/functions/f/index.ts": "export {};", "src/supabase/config.toml": config}
        pkg.update(files)
        self.job("a", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "f", "source": "src", "mode": "dry-run"}, files=[])
        for rel, text in pkg.items():
            path = os.path.join(q.QUEUE, "pending", "a", rel)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w") as f:
                f.write(text)
        q.main()

    def test_a_function_config_that_reaches_outside_the_package_is_refused(self):
        for key, value in (("import_map", "../../../etc/apply.env"), ("entrypoint", "/etc/passwd"), ("static_files", '["../../../../etc/x"]'),
                           ("import_map", "functions/../../../../x")):
            if os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"):
                os.remove(q.SCRIPTS + "/last-prod-deploy-fn.sh")
            self.fn_job("[functions.f]\nverify_jwt = true\n%s = %s\n" % (key, value if value.startswith("[") else '"%s"' % value))
            self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"), key + value)
            self.assertIn("outside the package", self.result("failed"), key + value)

    def test_a_function_config_with_paths_inside_the_package_is_fine(self):
        self.fn_job('[functions.f]\nverify_jwt = true\nimport_map = "./functions/f/deno.json"\nstatic_files = ["./functions/f/*.html"]\n', **{"src/supabase/functions/f/deno.json": "{}"})
        self.assertTrue(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))

    def test_a_function_config_that_is_not_toml_is_refused(self):
        self.fn_job("[functions.f\n")
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))
        self.assertIn("config.toml", self.result("failed"))

    def test_a_function_config_with_a_bad_second_static_file_is_refused(self):
        self.fn_job('[functions.f]\nverify_jwt = true\nstatic_files = ["./functions/f/*.html", "../../../etc/apply.env"]\n')
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))
        self.assertIn("outside the package", self.result("failed"))

    def test_a_function_config_that_interpolates_the_environment_is_refused_wherever_it_hides(self):
        # The supabase CLI replaces env(NAME) with the runner's environment in every text field and echoes it in errors.
        canary = "env(SUPABASE_ACCESS_TOKEN)"
        cases = {
            "import_map": '[functions.f]\nverify_jwt = true\nimport_map = "%s"\n' % canary,
            "entrypoint": '[functions.f]\nverify_jwt = true\nentrypoint = "%s"\n' % canary,
            "static_files": '[functions.f]\nverify_jwt = true\nstatic_files = ["./functions/f/*.html", "%s"]\n' % canary,
            "deferred field": '[functions.f]\nverify_jwt = true\n[auth.external.github]\nsecret = "%s"\n' % canary,
            "api table": '[api]\nexternal_url = "%s"\n[functions.f]\nverify_jwt = true\n' % canary,
            "upper case": '[functions.f]\nverify_jwt = true\nimport_map = "ENV(OP_SERVICE_ACCOUNT_TOKEN)"\n',
            "mixed case and spaces": '[functions.f]\nverify_jwt = true\nimport_map = "x/eNv  (OP_SERVICE_ACCOUNT_TOKEN)"\n',
            "literal string": "[functions.f]\nverify_jwt = true\nimport_map = 'env(OP_SERVICE_ACCOUNT_TOKEN)'\n",
            "unicode escape": '[functions.f]\nverify_jwt = true\nimport_map = "\\u0065nv(OP_SERVICE_ACCOUNT_TOKEN)"\n',
            "long unicode escape": '[functions.f]\nverify_jwt = true\nimport_map = "\\U00000065nv(OP_SERVICE_ACCOUNT_TOKEN)"\n',
            "line continuation": '[functions.f]\nverify_jwt = true\nimport_map = """e\\\n    nv(OP_SERVICE_ACCOUNT_TOKEN)"""\n',
            "table name": '[functions.f]\nverify_jwt = true\n[functions."env(OP_SERVICE_ACCOUNT_TOKEN)"]\nverify_jwt = true\n',
            "key name": '[functions.f]\nverify_jwt = true\n"\\u0065nv(X)" = 1\n',
            "comment": '[functions.f]\nverify_jwt = true\n# env(SUPABASE_ACCESS_TOKEN)\n',
        }
        for label, config in cases.items():
            if os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"):
                os.remove(q.SCRIPTS + "/last-prod-deploy-fn.sh")
            self.fn_job(config)
            self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"), label)
            self.assertIn("env(", self.result("failed"), label)

    def test_the_refusal_of_env_does_not_print_the_value_or_the_field(self):
        self.fn_job('[functions.f]\nverify_jwt = true\nimport_map = "env(SUPABASE_ACCESS_TOKEN)"\n')
        self.assertNotIn("import_map", self.result("failed"))

    # --- links and special files

    def test_a_symlink_in_the_package_is_refused(self):
        d = self.job("a", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "f", "source": "link"})
        os.symlink("/etc", d + "/link")
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))
        self.assertIn("symlinks", self.result("failed"))

    def test_a_symlinked_file_inside_the_package_is_refused_and_its_target_never_copied(self):
        secret = self.tmp.name + "/secret.txt"
        with open(secret, "w") as f:
            f.write("do not copy")
        d = self.sql_job()
        os.symlink(secret, d + "/notes.txt")
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))
        self.assertIn("symlinks", self.result("failed"))
        self.assertEqual(os.listdir(q.STAGE), [])

    def test_a_file_swapped_for_a_link_after_the_check_is_not_followed(self):
        # The directory listing says «regular file», then the file becomes a link: only O_NOFOLLOW stops the copy.
        d = self.tmp.name + "/race"
        os.makedirs(d)
        secret = self.tmp.name + "/secret.txt"
        with open(secret, "w") as f:
            f.write("do not copy")
        os.symlink(secret, d + "/apply.sql")

        class Entry:
            name, path = "apply.sql", d + "/apply.sql"

            def is_symlink(self):
                return False

            def is_dir(self, follow_symlinks=True):
                return False

        class Scan:
            def __enter__(self):
                return iter([Entry()])

            def __exit__(self, *a):
                return False

        with unittest.mock.patch.object(q.os, "scandir", lambda path: Scan()):
            with self.assertRaises(q.Refused):
                q.copy_tree(d, self.tmp.name + "/copy")
        self.assertFalse(os.path.exists(self.tmp.name + "/copy/apply.sql"))

    def test_a_pipe_in_the_package_is_refused(self):
        d = self.sql_job()
        os.mkfifo(d + "/pipe")
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))
        self.assertIn("regular files", self.result("failed"))

    def test_a_pending_entry_that_is_a_symlink_is_removed_so_the_queue_keeps_moving(self):
        target = self.tmp.name + "/elsewhere"
        os.makedirs(target)
        open(target + "/READY", "w").close()
        os.makedirs(q.QUEUE + "/pending")
        os.symlink(target, q.QUEUE + "/pending/x")
        self.sql_job("b")
        q.main()
        self.assertFalse(os.path.lexists(q.QUEUE + "/pending/x"))
        self.assertTrue(os.path.exists(target + "/READY"), "the target is not touched")
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1)
        self.assertEqual(os.listdir(q.QUEUE + "/failed") if os.path.isdir(q.QUEUE + "/failed") else [], [], "the link was removed, not processed")

    def test_a_job_that_cannot_be_settled_loses_its_ready_marker(self):
        d = self.sql_job()
        original = q.settle

        def broken(*a, **k):
            raise OSError("disk full")

        q.settle = broken
        self.addCleanup(setattr, q, "settle", original)
        q.main()
        self.assertFalse(os.path.exists(d + "/READY"))

    def test_a_result_that_cannot_be_written_still_moves_the_job(self):
        d = self.sql_job()
        real_open = os.open

        def refusing(path, *a, **k):
            if str(path).endswith("result.txt"):
                raise OSError("read-only")
            return real_open(path, *a, **k)

        with mock.patch.object(q.os, "open", refusing):
            q.settle(d, "refused", "x")
        self.assertFalse(os.path.exists(d))
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), 1)


class Links(Base):
    """What a session can do with the files of its own job, once the runner looks at it (rev-cc7d #4): the runner copies the
    job without following a link, and writes only paths it created itself."""

    def alarm(self, seconds=10):
        import signal

        def timeout(*a):
            raise AssertionError("the runner blocked on a pipe")

        signal.signal(signal.SIGALRM, timeout)
        signal.alarm(seconds)
        self.addCleanup(signal.alarm, 0)

    def precious(self, name="precious.json"):
        path = os.path.join(self.tmp.name, name)
        with open(path, "w") as f:
            f.write("keep me")
        return path

    def test_a_result_link_to_a_runner_file_never_overwrites_it(self):
        manifest = self.precious("auto-stamp.json")
        d = self.sql_job()
        os.symlink(manifest, d + "/result.txt")
        q.main()
        self.assertEqual(slurp(manifest), "keep me")
        failed = os.path.join(q.QUEUE, "failed")
        names = os.listdir(failed)
        self.assertEqual(len(names), 1)
        result = os.path.join(failed, names[0], "result.txt")
        self.assertFalse(os.path.islink(result))
        self.assertIn("REFUSED", slurp(result))

    def test_a_result_link_that_points_nowhere_is_not_created_through(self):
        target = self.tmp.name + "/new-file-from-a-link"
        d = self.sql_job()
        os.symlink(target, d + "/result.txt")
        q.main()
        self.assertFalse(os.path.lexists(target))

    def test_a_result_that_is_a_hardlink_to_a_runner_file_never_overwrites_it(self):
        manifest = self.precious("runs.jsonl")
        d = self.sql_job()
        os.link(manifest, d + "/result.txt")
        q.main()
        self.assertEqual(slurp(manifest), "keep me")
        self.assertIn("hardlink", self.result("failed"))

    def test_a_hardlink_in_the_package_is_refused_and_its_content_never_copied(self):
        secret = self.precious("env-file")
        d = self.sql_job()
        os.link(secret, d + "/notes.txt")
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))
        self.assertIn("hardlink", self.result("failed"))
        self.assertEqual(os.listdir(q.STAGE), [])
        for root, _, files in os.walk(q.QUEUE):
            self.assertNotIn("notes.txt", files, root)

    def test_a_pipe_named_result_does_not_block_the_runner(self):
        self.alarm()
        d = self.sql_job()
        os.mkfifo(d + "/result.txt")
        q.main()
        self.assertIn("regular files", self.result("failed"))

    def test_a_pipe_named_job_json_does_not_block_the_runner(self):
        self.alarm()
        d = self.sql_job()
        os.remove(d + "/job.json")
        os.mkfifo(d + "/job.json")
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), 1)
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))

    def test_a_job_json_that_is_a_link_is_not_read_and_not_run(self):
        real = self.tmp.name + "/elsewhere.json"
        with open(real, "w") as f:
            json.dump({"kind": "sql", "ref": REF, "task": "proj-12"}, f)
        d = self.sql_job()
        os.remove(d + "/job.json")
        os.symlink(real, d + "/job.json")
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))
        self.assertIn("symlinks", self.result("failed"))

    def test_a_socket_in_the_package_is_refused(self):
        d = self.sql_job()
        sock = socket.socket(socket.AF_UNIX)
        self.addCleanup(sock.close)
        sock.bind(d + "/s")
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))
        self.assertIn("REFUSED", self.result("failed"))

    def test_job_json_is_read_from_the_copy_not_from_what_the_session_can_still_change(self):
        d = self.sql_job()
        original = q.stage

        def swap(job_dir):
            copy = original(job_dir)
            with open(job_dir + "/job.json", "w") as f:
                json.dump({"kind": "sql", "ref": REF, "task": "swapped-99"}, f)
            return copy

        with unittest.mock.patch.object(q, "stage", swap):
            q.main()
        self.assertEqual(self.last("prod-apply.sh")[2], "proj-12")

    def test_tool_configuration_files_are_not_copied_at_any_depth(self):
        for rel in (".git/config", "src/.git/config", ".npmrc", "src/deep/.npmrc", ".gitattributes", "src/.gitmodules", ".yarnrc.yml"):
            shutil.rmtree(q.QUEUE, ignore_errors=True)
            d = self.sql_job(files={rel: "x"})
            q.main()
            self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"), rel)
            self.assertIn("configuration", self.result("failed"), rel)
            self.assertEqual(os.listdir(q.STAGE), [], rel)

    def test_the_contents_of_a_git_directory_are_not_copied_at_any_depth(self):
        for base in ("", "src/deep/"):
            shutil.rmtree(q.QUEUE, ignore_errors=True)
            self.sql_job(files={base + "HEAD": "ref: refs/heads/main", base + "objects/x": "x", base + "refs/heads/main": "x", base + "config": "[core]"})
            q.main()
            self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"), base)
            self.assertIn("git directory", self.result("failed"), base)

    def test_a_package_with_a_file_called_head_or_refs_is_still_fine(self):
        self.accepted(files={"docs/HEAD": "x", "docs/refs/a": "x"})

    def test_a_job_directory_that_is_a_link_is_not_copied(self):
        real = self.sql_job("real")
        os.rename(real, self.tmp.name + "/outside")
        os.symlink(self.tmp.name + "/outside", real)
        with self.assertRaises(q.Refused):
            q.copy_tree(real, self.tmp.name + "/copy")
        self.assertFalse(os.path.exists(self.tmp.name + "/copy/job.json"))

    def test_a_subdirectory_that_becomes_a_link_while_copying_is_not_followed(self):
        d = self.tmp.name + "/job"
        os.makedirs(d)
        outside = self.tmp.name + "/outside"
        os.makedirs(outside)
        with open(outside + "/secret", "w") as f:
            f.write("do not copy")
        os.symlink(outside, d + "/sub")

        class Entry:
            name, path = "sub", d + "/sub"

            def is_symlink(self):
                return False

            def is_dir(self, follow_symlinks=True):
                return True

        calls = []

        class Scan:
            def __enter__(self):
                calls.append(1)
                return iter([Entry()] if len(calls) == 1 else [])

            def __exit__(self, *a):
                return False

        with unittest.mock.patch.object(q.os, "scandir", lambda path: Scan()):
            with self.assertRaises(q.Refused):
                q.copy_tree(d, self.tmp.name + "/copy")
        self.assertFalse(os.path.exists(self.tmp.name + "/copy/sub/secret"))

    def settled(self, folder="done"):
        root = os.path.join(q.QUEUE, folder)
        return [os.path.join(r, n) for r, ds, fs in os.walk(root) for n in ds + fs] + [root]

    def test_a_settled_job_is_the_runners_and_nobody_else_can_write_it(self):
        d = self.sql_job()
        for r, ds, fs in os.walk(d):
            for n in ds:
                os.chmod(os.path.join(r, n), 0o777)
            for n in fs:
                os.chmod(os.path.join(r, n), 0o666)
        os.chmod(d, 0o777)
        q.main()
        paths = self.settled("done")
        self.assertGreater(len(paths), 3)
        for p in paths:
            st = os.lstat(p)
            self.assertEqual(st.st_mode & 0o022, 0, p)
            self.assertEqual(st.st_uid, os.getuid(), p)
        self.assertFalse(os.path.exists(d))

    def test_a_refused_job_is_the_runners_too(self):
        d = self.sql_job()
        os.symlink("/etc", d + "/link")
        os.chmod(d, 0o777)
        q.main()
        for p in self.settled("failed"):
            self.assertEqual(os.lstat(p).st_mode & 0o022, 0, p)
        self.assertFalse(os.path.lexists(d))

    @unittest.skipUnless(shutil.which("setfacl") or IN_CI, "setfacl is not installed")
    def test_a_settled_job_under_a_default_acl_keeps_no_group_write(self):
        os.makedirs(q.QUEUE + "/done")
        os.makedirs(q.QUEUE + "/failed")
        for f in ("done", "failed"):
            subprocess.run(["setfacl", "-d", "-m", "g::rwx", q.QUEUE + "/" + f], check=True)
        self.sql_job("a")
        self.sql_job("b", apply="select 1;")
        q.main()
        found = self.settled("done") + self.settled("failed")
        self.assertGreater(len(found), 6)
        for p in found:
            self.assertEqual(os.lstat(p).st_mode & 0o022, 0, p)

    def test_a_session_directory_that_cannot_be_removed_still_loses_its_ready_marker(self):
        d = self.sql_job()
        with unittest.mock.patch.object(q.shutil, "rmtree", side_effect=OSError("busy")), unittest.mock.patch.object(q.os, "rename", side_effect=OSError("busy")):
            with self.assertRaises(OSError):
                q.settle(d, "refused", "x")
        self.assertFalse(os.path.exists(d + "/READY"))

    def test_two_jobs_with_the_same_name_in_the_same_second_both_land(self):
        with unittest.mock.patch.object(q.time, "strftime", return_value="20990101T000000Z"):
            for _ in range(2):
                d = os.path.join(q.QUEUE, "pending", "same")
                os.makedirs(d, exist_ok=True)
                q.settle(d, "refused", "x")
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), 2)

    def test_the_package_that_ran_is_kept_beside_its_result(self):
        self.sql_job()
        q.main()
        name = os.listdir(q.QUEUE + "/done")[0]
        self.assertEqual(slurp(os.path.join(q.QUEUE, "done", name, "package", "apply.sql")).split()[0], "create")


class Protocol(Base):
    """One test per refusal reason. The check reads the parse tree, so spelling tricks do not matter."""

    def test_refuses_a_package_without_a_dry_run(self):
        self.refused("missing-dry-run", drop=("dry-run.sql",))

    def test_an_ensayo_counts_as_the_dry_run(self):
        self.accepted(drop=("dry-run.sql",), files={"ensayo.sql": "select 1;"})

    def test_refuses_a_package_without_apply(self):
        self.refused("missing-apply", drop=("apply.sql",))

    def test_refuses_a_package_without_restore(self):
        self.refused("missing-restore", drop=("restore.sql",))

    def test_refuses_a_package_without_verify(self):
        self.refused("missing-verify", drop=("verify.sql",))

    def test_refuses_an_apply_without_a_row_backup(self):
        self.refused("no-row-backup", apply="update public.items set a = 1;")

    def test_a_backup_named_only_in_a_comment_or_a_string_is_not_a_backup(self):
        self.refused("no-row-backup", apply="-- insert into dwit_backup.x select 1;\nselect 'insert into dwit_backup.x';\nupdate public.items set a = 1;")

    def test_refuses_apply_that_is_not_sql(self):
        self.refused("parse-error", apply="this is not sql at all")

    def test_refuses_apply_that_is_not_utf8(self):
        d = self.sql_job()
        with open(d + "/apply.sql", "wb") as f:
            f.write(b"select '\xff\xfe';")
        q.main()
        self.assertIn("parse-error", self.result("failed"))

    # transaction control: the runner owns the transaction

    def test_refuses_transaction_control_of_any_kind(self):
        for stmt in ("begin", "commit", "end", "rollback", "savepoint s", "start transaction", "prepare transaction 'x'"):
            self.refused("transaction-control", apply=BACKUP + "update public.items set a = 1;\n" + stmt + ";")

    def test_refuses_a_backup_in_one_transaction_and_the_change_in_another(self):
        self.refused("transaction-control", apply="begin; " + BACKUP + " commit; begin; update public.items set a = 1; commit;")

    # drops and truncates, whatever the spelling and wherever they hide

    def test_refuses_dropping_a_live_table_however_it_is_written(self):
        for stmt in ("drop table public.items", "DROP TABLE IF EXISTS items CASCADE", "drop/*x*/table public.items", 'drop table "public"."items"',
                     "drop table dwit_backup.x, public.items", "drop schema public cascade", "drop schema dwit_backup cascade",
                     "select E'\\'';drop table items;--'", "drop table items",
                     'drop table "DWIT_BACKUP".items', "drop table dwit_backup_2.items", 'truncate "Dwit_Backup".items'):
            self.refused("drops-live-table", apply=BACKUP + stmt + ";")

    def test_refuses_truncating_a_live_table_with_or_without_the_word_table(self):
        for stmt in ("truncate public.items", "TRUNCATE TABLE ONLY public.items RESTART IDENTITY", "truncate dwit_backup.x, public.items", 'truncate "items"'):
            self.refused("drops-live-table", apply=BACKUP + stmt + ";")

    def test_refuses_a_drop_inside_a_do_block_or_a_function_body(self):
        self.refused("drops-live-table", apply=BACKUP + "do $$ begin drop table items; end $$;")
        self.refused("drops-live-table", apply=BACKUP + "do language plpgsql $x$ begin if true then truncate public.items; end if; end $x$;")
        self.refused("drops-live-table", apply=BACKUP + "create function pg_temp.g() returns void language plpgsql as $$ begin drop table public.items; end $$;")
        self.refused("drops-live-table", apply=BACKUP + "create function pg_temp.g() returns void language sql as $$ truncate public.items $$;")

    def test_refuses_dynamic_sql_it_cannot_read(self):
        self.refused("dynamic-sql", apply=BACKUP + "do $$ begin execute 'drop table public.items'; end $$;")

    def test_refuses_deleting_every_row_of_a_live_table(self):
        for stmt in ("delete from public.items", "DELETE FROM public.items WHERE true", "delete from items"):
            self.refused("empties-live-table", apply=BACKUP + stmt + ";")

    def test_a_delete_with_a_real_where_is_fine(self):
        self.accepted(apply=BACKUP + "delete from public.items where id = 3;")

    def test_dropping_or_truncating_a_backup_table_is_refused(self):
        self.refused("writes-backup", apply=BACKUP + 'drop table if exists dwit_backup.old_1, "dwit_backup"."old_2";\n')
        self.refused("writes-backup", apply=BACKUP + 'truncate dwit_backup.old_3;')

    # definitions: per object, saved before the first change

    def test_refuses_a_replaced_function_without_its_definition_saved(self):
        self.refused("no-definition-backup: apply.sql replaces or drops function public.f", apply=APPLY.replace("pg_get_functiondef", "pg_get_functionargs"))

    def test_refuses_two_replaced_functions_when_only_one_definition_is_saved(self):
        apply = APPLY + "create or replace function public.g() returns int language sql as $$ select 2 $$;"
        self.refused("function public.g without saving", apply=apply)

    def test_refuses_a_dropped_function_without_its_definition_saved(self):
        self.refused("function public.h without saving", apply=APPLY + "drop function if exists public.h(int);")

    def test_refuses_a_replaced_view_without_its_definition_saved(self):
        self.refused("view public.v without saving", apply=APPLY.replace("pg_get_viewdef", "pg_get_x"))

    def test_refuses_a_dropped_policy_without_its_definition_saved(self):
        self.refused("policy p on items without saving", apply=APPLY.replace("pg_policies", "pg_tables"))

    def test_a_select_from_pg_policies_that_never_names_the_policy_is_not_its_backup(self):
        apply = APPLY.replace("select policyname, qual from pg_policies where tablename = 'items' and policyname = 'p'", "select 1 from pg_policies where false")
        self.refused("policy p on items without saving", apply=apply)

    def test_refuses_a_dropped_trigger_without_its_definition_saved(self):
        self.refused("trigger t on items without saving", apply=APPLY.replace("pg_get_triggerdef", "pg_get_x"))

    def test_a_definition_saved_without_naming_the_table_is_not_the_backup_of_a_trigger_on_it(self):
        sneaky = APPLY.replace("where tgname = 't' and tgrelid = 'public.items'::regclass", "where tgname = 't'")
        self.refused("trigger t on items without saving", apply=sneaky)

    def test_refuses_an_altered_function_without_its_definition_saved(self):
        self.refused("no-definition-backup", apply=BACKUP + "alter function public.f() security definer;")

    def test_select_into_a_backup_table_counts_as_a_row_backup(self):
        self.accepted(apply="select * into dwit_backup.items_1 from public.items;\nupdate public.items set label = 'x' where id = 1;")

    def test_refuses_a_function_body_that_is_not_valid_sql(self):
        self.refused("parse-error", apply=BACKUP + "create function pg_temp.g() returns void language sql as $$ selec 1 $$;")
        self.refused("parse-error", apply=BACKUP + "do $$ begin selec 1; end $$;")

    def test_refuses_a_file_with_only_comments(self):
        self.refused("parse-error", apply="-- nothing to do\n")

    def test_refuses_an_altered_policy_without_its_definition_saved(self):
        self.refused("policy q on items without saving", apply=APPLY + "alter policy q on public.items using (true);")

    def test_refuses_a_backup_that_comes_after_the_first_change(self):
        self.refused("backup-after-change", apply="update public.items set a = 1;\n" + BACKUP)

    def test_refuses_a_definition_saved_after_the_first_change(self):
        apply = (BACKUP + "update public.items set a = 1;\n"
                 "insert into dwit_backup.defs_1 select pg_get_functiondef('public.f()'::regprocedure);\n"
                 "create or replace function public.f() returns int language sql as $$ select 1 $$;")
        self.refused("backup-after-change: the definition of function public.f", apply=apply)

    def test_a_replaced_function_inside_a_do_block_still_needs_its_definition(self):
        self.refused("no-definition-backup", apply=BACKUP + "do $$ begin create or replace function public.k() returns int language sql as 'select 1'; end $$;")

    # --- rev-cc7b, blocker 3: row loss the old check did not see

    def test_refuses_a_delete_hidden_in_a_with_clause(self):
        self.refused("empties-live-table", apply=BACKUP + "with d as (delete from public.items returning *) select count(*) from d;\n")
        self.refused("empties-live-table", apply="with d as (delete from public.items returning *) insert into dwit_backup.x select * from d;\n")

    def test_refuses_moving_a_live_table_into_the_backup_schema(self):
        self.refused("moves-into-backup", apply=BACKUP + "alter table public.items set schema dwit_backup;\ndrop table dwit_backup.items;\n")

    def test_refuses_a_begin_atomic_body_that_empties_a_table(self):
        self.refused("empties-live-table", apply=BACKUP + "create function public.wipe() returns void language sql begin atomic delete from public.items; end;\nselect public.wipe();\n")

    def test_refuses_plpgsql_that_loops_over_a_delete_or_builds_its_sql(self):
        self.refused("empties-live-table", apply=BACKUP + "do $$ declare r record; begin for r in delete from public.items returning 1 loop null; end loop; end $$;\n")
        for body in ("for r in execute 'delete from public.items' loop null; end loop;", "open c for execute 'select 1';", "return query execute 'select 1';"):
            fn = ("insert into dwit_backup.defs (name, def) select 'g', pg_get_functiondef('public.g()'::regprocedure);\n"
                  "create or replace function public.g() returns setof int language plpgsql as $$ declare r record; c refcursor; begin %s end $$;\n" % body)
            self.refused("dynamic-sql", apply=BACKUP + fn)

    def test_refuses_a_delete_hidden_in_a_plpgsql_condition_or_assignment(self):
        cte = "(with d as (delete from public.items returning 1) select count(*) from d)"
        self.refused("empties-live-table", apply=BACKUP + "do $$ begin if exists %s then null; end if; end $$;\n" % cte)
        self.refused("empties-live-table", apply=BACKUP + "do $$ declare n int; begin n := %s; end $$;\n" % cte)
        self.refused("empties-live-table", apply=BACKUP + "do $$ begin perform %s; end $$;\n" % cte)

    def test_refuses_drop_cascade_and_drop_owned(self):
        for stmt in ("drop type public.t cascade;", "drop extension pgcrypto cascade;", "drop sequence public.s cascade;", "drop owned by someone;", "drop table public.items cascade;"):
            self.refused("cascade", apply=BACKUP + stmt + "\n")
        self.refused("writes-backup", apply=BACKUP + "drop table if exists dwit_backup.old_1 cascade;\n")
        self.refused("cascade: DROP", apply=BACKUP + "drop table if exists dwit_backup.old_1 cascade;\n")

    def test_refuses_any_change_to_search_path(self):
        for stmt in ("set search_path to app;", "set local search_path = app;", "reset search_path;", "select set_config('search_path', 'app', true);",
                     "alter role someone set search_path = app;", "alter database postgres set search_path = app;"):
            self.refused("search-path", apply=BACKUP + stmt + "\nupdate public.items set label = 'x' where id = 1;\n")

    def test_a_function_may_pin_its_own_search_path(self):
        self.accepted(apply="insert into dwit_backup.defs (name, def) select 'n', pg_get_functiondef('public.n()'::regprocedure);\n"
                            "create or replace function public.n() returns int language plpgsql security definer set search_path = '' as $$ begin return 1; end $$;\n")

    def test_refuses_a_change_to_a_table_named_without_its_schema(self):
        for stmt in ("update items set label = 'x' where id = 1;", "delete from items where id = 1;", "insert into items values (3, 'c');",
                     "alter table items add column z int;", "drop table if exists items;", "create trigger t before update on items for each row execute function public.f();",
                     "create policy p on items using (true);", "alter table items rename to things;"):
            self.refused("unqualified-name", apply=BACKUP + stmt + "\n")

    def test_a_rename_before_the_backup_is_a_change_before_the_backup(self):
        self.refused("backup-after-change", apply="alter table public.items rename column label to name;\n" + BACKUP)

    def test_a_function_created_inside_a_do_block_is_read_too(self):
        inner = "create function public.w() returns void language plpgsql as $f$ begin delete from public.items; end $f$;"
        self.refused("empties-live-table", apply=BACKUP + "do $$ begin %s end $$;\n" % inner)

    def test_every_reason_is_reported_not_only_the_first(self):
        self.refused("search-path", apply="set search_path to app;\ndelete from items;\n")
        self.refused("unqualified-name", apply="set search_path to app;\ndelete from items;\n")

    # --- rev-cc7c, blocker 2: what the parser cannot read is refused, not passed as static-only

    def test_refuses_a_call_to_a_function_the_package_does_not_define(self):
        for stmt in ("select public.cleanup_old_rows();", "call public.purge();", "select lo_unlink(o) from public.files where id > 0;",
                     "select cron.unschedule(j.jobid) from cron.job j where j.jobid > 0;", "select vault.update_secret(id, 'x') from vault.secrets where name = 'k';",
                     "select net.http_post('https://example.invalid', '{}'::jsonb);", "select storage.delete_object(id) from storage.objects where bucket_id = 'b';",
                     "select set_config('work_mem', '1MB', true);", "update public.items set label = public.scrub(label) where id = 1;",
                     "do $$ begin perform public.cleanup_old_rows(); end $$;"):
            self.refused("opaque-call", apply=BACKUP + stmt + "\n")

    def test_read_only_builtins_and_functions_the_package_defines_may_be_called(self):
        self.accepted(apply=BACKUP + "select count(*), max(id), now(), lower(coalesce(label, '')), pg_catalog.md5('x') from public.items;\n"
                            "update public.items set label = format('%s-%s', label, to_char(now(), 'YYYY')) where id = 1;\n")
        self.accepted(apply=BACKUP + "create function public.recalc() returns void language plpgsql as $$ begin update public.items set label = 'x' where id = 1; end $$;\n"
                            "select public.recalc();\n")
        self.accepted(apply=BACKUP + "create policy p on public.items using (auth.uid() = owner and public.is_admin());\n")

    def test_refuses_code_in_a_language_the_check_cannot_read(self):
        self.refused("opaque-language", apply=BACKUP + "do language plv8 $$ plv8.execute('delete from public.items') $$;\n")
        self.refused("opaque-language", apply=BACKUP + "create function public.f() returns void language plv8 as $$ $$;\n")

    def test_refuses_any_change_to_what_is_already_in_the_backup_schema(self):
        for stmt in ("delete from dwit_backup.auto_20261201000000_items_abcd1234 where true;", "update dwit_backup.items_1 set label = 'x' where id = 1;",
                     "truncate dwit_backup.items_1;", "drop table if exists dwit_backup.old_1;", "alter table dwit_backup.items_1 rename to items_2;",
                     "alter table dwit_backup.items_1 drop column label;", "insert into dwit_backup.items_1 values (1, 'x') on conflict do nothing;",
                     "merge into dwit_backup.items_1 t using public.items s on t.id = s.id when matched then delete;",
                     "alter schema dwit_backup rename to old_b;", "alter schema app rename to dwit_backup;"):
            self.refused("writes-backup", apply=BACKUP + stmt + "\n")

    def test_refuses_a_table_moved_or_renamed_in_a_file_that_changes_rows(self):
        for move in ("alter table if exists public.items set schema app;", "alter table public.items rename to things;"):
            self.refused("moves-and-changes", apply=BACKUP + move + "\ndelete from app.items where id > 0;\n")
        self.accepted(apply=BACKUP + "alter table public.items rename to things;\n", files={"supabase/migrations/001.sql": "create table public.items (id int);"})
        for move in ("alter schema app rename to app_old;", "do $$ begin alter schema app rename to app_old; end $$;"):
            self.refused("moves-and-changes: apply.sql renames or moves schema app", apply=BACKUP + move + "\ndelete from app_old.items where id > 0;\n")

    def test_refuses_defining_or_naming_a_user_operator_or_cast(self):
        self.refused("defines-operator", apply=BACKUP + "create operator public.=== (leftarg = int, rightarg = int, function = int4eq);\n")
        self.refused("defines-operator", apply=BACKUP + "create cast (int as public.w) with function public.tow(int);\n")
        self.refused("opaque-call: operator public.===", apply=BACKUP + "update public.items set label = 'x' where id operator(public.===) 1;\n")
        self.accepted(apply=BACKUP + "update public.items set label = 'x' where id operator(pg_catalog.=) 1;\n")

    def test_refuses_alter_table_cascade(self):
        self.refused("cascade: ALTER TABLE", apply=BACKUP + "alter table public.items drop constraint items_pkey cascade;\n")

    def test_refuses_dropping_an_extension(self):
        self.refused("drops-extension", apply=BACKUP + "drop extension if exists pg_cron;\n")

    def test_refuses_session_settings_that_change_who_runs_or_what_fires(self):
        for stmt in ("set role service_role;", "set session_replication_role = replica;", "set session authorization someone;", "reset role;"):
            self.refused("session-setting", apply=BACKUP + stmt + "\nupdate public.items set label = 'x' where id = 1;\n")
        self.accepted(apply=BACKUP + "set local statement_timeout = '5s';\nupdate public.items set label = 'x' where id = 1;\n")

    def test_refuses_disabling_triggers_or_rules(self):
        for stmt in ("alter table public.items disable trigger all;", "alter table public.items disable trigger user;", "alter table public.items disable trigger t;",
                     "alter table public.items disable rule r;"):
            self.refused("disables-triggers", apply=BACKUP + stmt + "\n")

    def test_refuses_copy_and_rules(self):
        self.refused("copy", apply=BACKUP + "copy public.items to '/tmp/x.csv';\n")
        self.refused("copy", apply=BACKUP + "copy public.items from stdin;\n")
        self.refused("rule", apply=BACKUP + "create or replace rule r as on insert to public.items do instead nothing;\n")

    def test_a_definition_saved_for_one_schema_does_not_cover_another(self):
        self.refused("no-definition-backup", apply="insert into dwit_backup.defs select pg_get_functiondef('public.touch'::regproc);\n"
                                                    "create or replace function app.touch() returns trigger language plpgsql as $$ begin return new; end $$;\n")
        self.accepted(apply="insert into dwit_backup.defs select pg_get_functiondef('app.touch'::regproc);\n"
                            "create or replace function app.touch() returns trigger language plpgsql as $$ begin return new; end $$;\n")

    def test_migrations_come_only_from_the_repo_folder(self):
        self.refused("migrations must be supabase/migrations", extra={"migrations": "fake"}, files={"fake/001.sql": "create table public.items (id int);"})

    # --- rev-cc7b, blocker 4: functions that return something

    def test_accepts_plpgsql_functions_that_return_a_trigger_a_value_or_a_set(self):
        for returns, body in (("trigger", "begin new.updated_at = now(); return new; end"), ("int", "begin return 1; end"),
                              ("setof int", "begin return query select 1; end"), ("table (a int)", "begin return query select 1; end")):
            self.accepted(apply="insert into dwit_backup.defs (name, def) select 'touch', pg_get_functiondef('public.touch()'::regprocedure);\n"
                                "create or replace function public.touch() returns %s language plpgsql as $$ %s $$;\n" % (returns, body))

    def test_the_full_good_package_is_accepted(self):
        self.accepted()


class FakeEngine:
    def __init__(self, fail_on=None, states=None, log_rows=""):
        self.calls, self.fail_on, self.log_rows = [], fail_on, log_rows
        self.states = iter(states or [("schema", "rows")] * 2)
        self.stopped = False

    def start(self):
        self.calls.append("start")

    def psql(self, sql, single_transaction=False, admin=False):
        label = {"create schema if not exists auth": "shim", "create schema ensayo": "instruments", "select 1;": "dry-run", "select 3;": "verify"}
        for key, name in label.items():
            if key in sql:
                self.calls.append(name)
                break
        else:
            if "create table t" in sql:
                self.calls.append("migration")
            elif sql.strip().startswith("select kind"):
                self.calls.append("log")
                return 0, self.log_rows
            elif "string_agg" in sql:
                self.calls.append("rows")
                return 0, next(self.states)[1]
            else:
                self.calls.append("apply-single" if single_transaction else "apply")
        if self.fail_on and self.calls[-1] == self.fail_on:
            return 3, "boom"
        return 0, ""

    def schema_dump(self):
        return "schema"

    def stop(self):
        self.stopped = True


class Ensayo(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.pkg, self.mig = self.tmp.name + "/pkg", self.tmp.name + "/mig"
        os.makedirs(self.pkg)
        os.makedirs(self.mig)
        for name, text in {"dry-run.sql": "select 1;", "apply.sql": "update t set a = 1;", "verify.sql": "select 3;"}.items():
            with open(os.path.join(self.pkg, name), "w") as f:
                f.write(text)
        with open(self.mig + "/001.sql", "w") as f:
            f.write("create table t (a int);")

    def run_ensayo(self, engine, migrations="default"):
        return ensayo.rehearse(self.pkg, self.mig if migrations == "default" else migrations, lambda base: engine, base=self.tmp.name)

    def test_without_migrations_it_is_static_only_and_starts_nothing(self):
        engine = FakeEngine()
        self.assertEqual(self.run_ensayo(engine, None), {"mode": "static-only", "reasons": []})
        self.assertEqual(self.run_ensayo(engine, self.tmp.name + "/nope"), {"mode": "static-only", "reasons": []})
        self.assertEqual(engine.calls, [])

    def test_the_steps_run_in_order_and_the_engine_is_always_stopped(self):
        engine = FakeEngine()
        result = self.run_ensayo(engine)
        self.assertEqual(result, {"mode": "dynamic", "reasons": []})
        self.assertEqual(engine.calls, ["start", "shim", "migration", "instruments", "dry-run", "apply-single", "rows", "apply-single", "rows", "verify", "log"])
        self.assertTrue(engine.stopped)

    def test_a_failure_stops_the_steps_after_it_and_is_reported(self):
        for step in ("shim", "migration", "instruments", "dry-run", "apply-single"):
            engine = FakeEngine(fail_on=step)
            result = self.run_ensayo(engine)
            self.assertTrue(result["reasons"][0].startswith("ensayo-error"), (step, result))
            self.assertNotIn("verify", engine.calls, step)
            self.assertTrue(engine.stopped)

    def test_a_second_apply_that_changes_the_state_is_refused(self):
        engine = FakeEngine(states=[("schema", "rows-1"), ("schema", "rows-2")])
        self.assertIn("reapply-not-noop", self.run_ensayo(engine)["reasons"][0])

    def test_a_second_apply_that_changes_only_the_schema_is_refused(self):
        engine = FakeEngine()
        dumps = iter(["schema-1", "schema-2"])
        engine.schema_dump = lambda: next(dumps)
        self.assertIn("reapply-not-noop", self.run_ensayo(engine)["reasons"][0])

    def test_a_drop_or_truncate_the_triggers_saw_is_refused(self):
        engine = FakeEngine(log_rows="drop: table public.items\ntruncate: public.items\n")
        reasons = self.run_ensayo(engine)["reasons"]
        self.assertIn("ensayo-drop: table public.items", reasons)
        self.assertIn("ensayo-truncate: public.items", reasons)

    def test_the_docker_engine_runs_the_same_steps_in_a_throwaway_container(self):
        calls = []

        class Done:
            returncode, stdout, stderr = 0, "", ""

        def run(argv, **kw):
            calls.append(argv)
            return Done()

        engine = ensayo.DockerPostgres(run=run)
        engine.start()
        engine.psql("select 1;", single_transaction=True)
        engine.stop()
        flat = [" ".join(c) for c in calls]
        self.assertTrue(flat[0].startswith("docker run -d --rm"))
        self.assertTrue(any("exec -i" in c and "--single-transaction" in c for c in flat))
        self.assertTrue(flat[-1].startswith("docker rm -f"))


class EnsayoService(Base):
    """The apply user only sends the package to the ensayo service and reads its verdict."""

    REAL_ENSAYO = True

    def serve_once(self, rehearse_fn):
        path = os.path.join(os.environ.get("SESSION_ENSAYO_SOCKET_DIR") or self.tmp.name, "e-%d.sock" % os.getpid())
        server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        server.bind(path)
        server.listen(1)
        self.addCleanup(lambda: os.path.exists(path) and os.remove(path))
        self.addCleanup(server.close)
        seen = {}

        def handle():
            conn, _ = server.accept()
            with conn, conn.makefile("rb") as r, conn.makefile("w") as w:
                def fake(pkg, migrations, base=None, plan=None):
                    seen["files"] = sorted(os.listdir(pkg)) + sorted("migrations/" + n for n in os.listdir(migrations))
                    seen["apply"], seen["plan"] = slurp(os.path.join(pkg, "apply.sql")), plan
                    return rehearse_fn(pkg, migrations)
                ensayo.serve(r, w, base=self.tmp.name, rehearse_fn=fake)

        thread = threading.Thread(target=handle, daemon=True)
        thread.start()
        return path, seen, thread

    def test_the_queue_sends_the_package_to_the_service_and_follows_its_verdict(self):
        path, seen, thread = self.serve_once(lambda pkg, mig: {"mode": "dynamic", "reasons": []})
        with mock.patch.object(q, "ENSAYO_SOCKET", path):
            self.sql_job(files={"supabase/migrations/001.sql": "create table public.items (id int);"})
            q.main()
        thread.join(10)
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1)
        self.assertEqual(self.rehearsed(), ["dynamic"])
        self.assertEqual(seen["files"], ["apply.sql", "dry-run.sql", "migrations", "verify.sql", "migrations/001.sql"])
        self.assertEqual(seen["apply"], APPLY)
        self.assertIn("backup", seen["plan"])

    def test_for_a_restore_the_service_rehearses_restore_sql(self):
        path, seen, thread = self.serve_once(lambda pkg, mig: {"mode": "dynamic", "reasons": []})
        restore = BACKUP + "update public.items set label = null where id = 2;\n"
        with mock.patch.object(q, "ENSAYO_SOCKET", path):
            self.sql_job(mode="restore", files={"restore.sql": restore})
            q.main()
        thread.join(10)
        self.assertEqual(seen["apply"], restore)

    def test_a_refusal_from_the_service_refuses_the_package(self):
        path, _, thread = self.serve_once(lambda pkg, mig: {"mode": "dynamic", "reasons": ["ensayo-error: dry-run failed: permission denied"]})
        with mock.patch.object(q, "ENSAYO_SOCKET", path):
            self.sql_job()
            q.main()
        thread.join(10)
        self.assertIn("permission denied", self.result("failed"))
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))

    def test_a_service_that_is_not_there_refuses_the_package(self):
        with mock.patch.object(q, "ENSAYO_SOCKET", self.tmp.name + "/none.sock"):
            self.sql_job()
            q.main()
        self.assertIn("ensayo-error: the ensayo service did not answer", self.result("failed"))

    def test_the_service_refuses_a_package_larger_than_its_limit(self):
        out = io.StringIO()
        with mock.patch.object(ensayo, "MAX_INPUT", 64):
            ensayo.serve(io.StringIO(json.dumps({"files": {"apply.sql": "x" * 200}, "plan": None})), out, base=self.tmp.name,
                         rehearse_fn=lambda *a, **k: {"mode": "dynamic", "reasons": []})
        self.assertIn("larger than", json.loads(out.getvalue())["error"])

    def test_an_answer_without_a_verdict_refuses_the_package(self):
        path, _, thread = self.serve_once(lambda pkg, mig: {"mode": "dynamic"})
        with mock.patch.object(q, "ENSAYO_SOCKET", path):
            self.sql_job()
            q.main()
        thread.join(10)
        self.assertIn("gave no verdict", self.result("failed"))
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))

    def test_the_service_takes_no_file_name_that_leaves_its_directory(self):
        for name in ("../x.sql", "migrations/../../x.sql", "a/b.sql", "/etc/x"):
            out = io.StringIO()
            ensayo.serve(io.StringIO(json.dumps({"files": {name: "select 1;"}, "plan": None})), out, base=self.tmp.name, rehearse_fn=lambda *a, **k: {"mode": "dynamic", "reasons": []})
            self.assertIn("error", json.loads(out.getvalue()), name)


class Entrypoints(unittest.TestCase):
    """The units start these with `python -I` from another directory: their own modules must still import."""

    HERE = os.path.dirname(os.path.abspath(__file__))

    def run_isolated(self, script, *args, stdin="", env=None):
        return subprocess.run([sys.executable, "-I", os.path.join(self.HERE, script), *args], input=stdin, capture_output=True, text=True,
                              cwd="/", env=dict({"PATH": os.environ.get("PATH", "")}, **(env or {})), timeout=60)

    def test_the_queue_runner_starts_under_python_isolated_mode(self):
        with tempfile.TemporaryDirectory() as d:
            res = self.run_isolated("apply_queue.py", env={"SESSION_APPLY_QUEUE": d + "/queue", "SESSION_APPLY_SCRIPTS": d, "SESSION_APPLY_STAGE": d + "/stage", "PROD_APPLY_HOME": d + "/home"})
        self.assertNotIn("ModuleNotFoundError", res.stderr)
        self.assertEqual(res.returncode, 0, res.stderr)

    def test_the_ensayo_service_starts_under_python_isolated_mode_and_answers(self):
        res = self.run_isolated("ensayo.py", "--serve", stdin=json.dumps({"files": {"../x": ""}}))
        self.assertNotIn("ModuleNotFoundError", res.stderr)
        self.assertIn("error", json.loads(res.stdout))


@unittest.skipUnless(HAVE_PG or IN_CI, "needs the PostgreSQL server binaries (initdb, pg_ctl, psql)")
class EnsayoIsolation(Base):
    """What a package runs in the ensayo cannot reach the apply user's credentials (rev-cc7b, blocker 1)."""

    REAL_ENSAYO = True

    SECRETS = {"OP_SERVICE_ACCOUNT_TOKEN": "ops_invented_secret", "FULL_ACCESS_OP_REF": "op://invented/full_access/credential"}

    def setUp(self):
        super().setUp()
        patcher = mock.patch.dict(os.environ, self.SECRETS)
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_copy_to_program_in_a_dry_run_is_refused_and_writes_nothing(self):
        leak = os.path.join(self.tmp.name, "leak.txt")
        self.sql_job(files={"supabase/migrations/001.sql": "create table public.items (id int primary key, label text);",
                            "dry-run.sql": "copy (select 1) to program 'env > %s';" % leak})
        q.main()
        self.assertIn("ensayo-error: dry-run failed", self.result("failed"))
        self.assertIn("pg_execute_server_program", self.result("failed"))
        self.assertFalse(os.path.exists(leak))

    def test_the_package_role_is_no_superuser_and_holds_no_server_access_role(self):
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        rc, out = engine.psql("select current_user, rolsuper, rolcreaterole, pg_has_role(current_user, 'pg_execute_server_program', 'member'), "
                              "pg_has_role(current_user, 'pg_read_server_files', 'member'), pg_has_role(current_user, 'pg_write_server_files', 'member') "
                              "from pg_roles where rolname = current_user")
        self.assertEqual((rc, out.strip()), (0, "postgres|f|f|f|f|f"))

    def test_the_server_listens_on_no_tcp_port_and_inherits_no_credential(self):
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        self.assertEqual(engine.psql("show listen_addresses", admin=True)[1].strip(), "")
        self.assertEqual(stat.S_IMODE(os.stat(engine.socket_dir).st_mode), 0o700)
        self.assertEqual(stat.S_IMODE(os.stat(os.path.join(engine.socket_dir, ".s.PGSQL.%d" % engine.port)).st_mode), 0o700)
        seen = os.path.join(self.tmp.name, "server-env.txt")
        self.assertEqual(engine.psql("copy (select 1) to program 'env > %s'" % seen, admin=True)[0], 0)
        env = slurp(seen)
        self.assertIn("PATH=", env)
        for name, value in self.SECRETS.items():
            self.assertNotIn(name, env)
            self.assertNotIn(value, env)


@unittest.skipUnless(HAVE_PG or IN_CI, "needs the PostgreSQL server binaries (initdb, pg_ctl, psql)")
class RealPostgres(Base):
    """The ensayo against a real Postgres: the event trigger and the truncate trigger really fire."""

    REAL_ENSAYO = True

    MIGRATION = "create table public.items (id int primary key, label text);\ninsert into public.items values (1, 'a'), (2, null);\n"

    def package(self, apply, dry="select 1;", verify="select count(*) from public.items;", migrations=True):
        files = {"dry-run.sql": dry, "verify.sql": verify}
        if migrations:
            files["supabase/migrations/001_items.sql"] = self.MIGRATION
        return self.sql_job(apply=apply, files=files)

    def rehearse(self, apply, **kw):
        pkg = self.tmp.name + "/direct"
        os.makedirs(pkg + "/mig", exist_ok=True)
        for name, text in {"dry-run.sql": kw.get("dry", "select 1;"), "apply.sql": apply, "verify.sql": kw.get("verify", "select 1;")}.items():
            with open(os.path.join(pkg, name), "w") as f:
                f.write(text)
        with open(pkg + "/mig/001.sql", "w") as f:
            f.write(self.MIGRATION)
        return ensayo.rehearse(pkg, pkg + "/mig", base=q.STAGE if os.path.isdir(q.STAGE) else self.tmp.name)

    def test_a_clean_package_goes_through_and_the_script_is_told_dynamic(self):
        self.package(BACKUP + "update public.items set label = 'x' where label is null;\n")
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1, self.result("failed") if os.path.isdir(q.QUEUE + "/failed") else "")
        self.assertEqual(self.rehearsed(), ["dynamic"])

    def test_an_error_in_the_dry_run_is_refused(self):
        self.package(BACKUP, dry="select * from public.no_such_table;")
        q.main()
        self.assertIn("ensayo-error: dry-run failed", self.result("failed"))

    def test_a_migration_that_fails_is_refused(self):
        d = self.package(BACKUP)
        with open(d + "/supabase/migrations/002_bad.sql", "w") as f:
            f.write("create table public.items (id int);")
        # The runner's copy of the repo has the same bad file, so it is the ensayo (not the byte-for-byte check) that refuses it.
        shutil.copy(d + "/supabase/migrations/002_bad.sql", os.path.join(self.repo_dir, REF, "002_bad.sql"))
        q.main()
        self.assertIn("ensayo-error: migration 002_bad.sql failed", self.result("failed"))

    def test_an_apply_whose_second_run_changes_rows_is_refused(self):
        self.package(BACKUP + "insert into public.items values ((select max(id) + 1 from public.items), 'new');\n")
        q.main()
        self.assertIn("reapply-not-noop", self.result("failed"))

    def test_an_apply_that_errors_is_refused(self):
        self.package(BACKUP + "update public.items set no_such_column = 1;\n")
        q.main()
        self.assertIn("ensayo-error: apply (run 1) failed", self.result("failed"))

    def test_dropping_a_column_passes_the_static_check_and_the_event_trigger_catches_it(self):
        self.package(BACKUP + "alter table public.items drop column if exists label;\n")
        q.main()
        self.assertIn("ensayo-drop: table column public.items.label", self.result("failed"))

    def test_a_truncate_hidden_in_dynamic_sql_is_caught_by_the_truncate_trigger(self):
        result = self.rehearse("do $$ begin execute 'truncate public.items'; end $$;")
        self.assertIn("ensayo-truncate: public.items", result["reasons"])

    def test_a_drop_hidden_in_dynamic_sql_is_caught_by_the_event_trigger(self):
        result = self.rehearse("do $$ begin execute 'drop table public.items'; end $$;")
        self.assertIn("ensayo-drop: table public.items", result["reasons"])

    def test_dropping_a_backup_table_is_not_flagged(self):
        result = self.rehearse("create table if not exists dwit_backup.old_1 (a int);\ndrop table dwit_backup.old_1;\ncreate table if not exists dwit_backup.old_1 (a int);")
        self.assertNotIn("ensayo-drop", " ".join(result["reasons"]))

    def with_plan(self, apply, plan=None, migration=None):
        pkg = self.tmp.name + "/planned"
        os.makedirs(pkg + "/mig", exist_ok=True)
        for name, text in {"dry-run.sql": "select 1;", "apply.sql": apply, "verify.sql": "select 1;"}.items():
            with open(os.path.join(pkg, name), "w") as f:
                f.write(text)
        with open(pkg + "/mig/001.sql", "w") as f:
            f.write(migration or self.MIGRATION)
        plan = plan or autobackup.plan(apply, "20990101000000")
        return ensayo.rehearse(pkg, pkg + "/mig", base=self.tmp.name, plan=plan)

    def test_the_runner_backup_holds_the_old_rows_and_restore_auto_brings_them_back(self):
        result = self.with_plan("update public.items set label = 'changed';\n")
        self.assertEqual(result["reasons"], [])

    def test_the_proof_holds_for_an_upsert_a_merge_and_a_table_the_apply_itself_creates(self):
        apply = ("create table if not exists public.fresh (a int);\ndelete from public.fresh;\ninsert into public.fresh values (1);\nupdate public.fresh set a = 2;\n"
                 "insert into public.items values (1, 'again') on conflict (id) do update set label = excluded.label;\n")
        self.assertEqual(self.with_plan(apply)["reasons"], [])

    def test_a_column_added_by_the_apply_does_not_fail_the_restore_proof(self):
        apply = "alter table public.items add column if not exists extra int default 7;\nupdate public.items set extra = 8;\n"
        self.assertEqual(self.with_plan(apply)["reasons"], [])

    def test_a_backup_that_copies_the_wrong_rows_is_caught(self):
        apply = "update public.items set label = 'changed';\n"
        plan = autobackup.plan(apply, "20990101000000")
        name = autobackup.backup_name("20990101000000", "public", "items")
        plan["backup"] = "create table dwit_backup.%s as select * from public.items where false;\n" % autobackup.ident(name)
        self.assertTrue(any(r.startswith("auto-backup-not-old-rows") for r in self.with_plan(apply, plan)["reasons"]))

    def test_a_backup_taken_after_the_change_is_caught(self):
        apply = "update public.items set label = 'changed';\n"
        plan = autobackup.plan(apply, "20990101000000")
        plan["backup"] = apply + plan["backup"]
        self.assertTrue(any(r.startswith("auto-backup-not-old-rows") for r in self.with_plan(apply, plan)["reasons"]))

    def test_a_restore_that_does_not_restore_is_caught(self):
        apply = "update public.items set label = 'changed';\n"
        plan = autobackup.plan(apply, "20990101000000")
        plan["restore"] = "select 1;\n"
        self.assertTrue(any(r.startswith("auto-restore-mismatch") for r in self.with_plan(apply, plan)["reasons"]))

    def test_a_restore_keeps_the_rows_it_replaces_in_dwit_backup(self):
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        apply = "update public.items set label = 'changed';\n"
        plan = autobackup.plan(apply, "20990101000000")
        self.assertEqual(engine.psql(ensayo.SHIM, True, admin=True)[0], 0)
        for sql in (self.MIGRATION, plan["backup"] + apply, plan["restore"]):
            self.assertEqual(engine.psql(sql, True)[0], 0)
        rc, out = engine.psql("select count(*) from pg_tables where schemaname = 'dwit_backup' and tablename like 'auto_restore_%'")
        self.assertEqual(out.strip(), "1")
        rc, out = engine.psql("select string_agg(label, ',' order by id) from dwit_backup.%s" % autobackup.ident(
            engine.psql("select tablename from pg_tables where tablename like 'auto_restore_%'")[1].strip()))
        self.assertEqual(out.strip(), "changed,changed")

    def test_a_backup_from_before_the_cascade_list_still_restores_and_skips_a_table_the_apply_created(self):
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        apply = "create table if not exists public.fresh (a int);\ndelete from public.fresh where a > 0;\nupdate public.items set label = 'changed';\n"
        plan = autobackup.plan(apply, "20990101000000")
        self.assertIn(("public", "fresh"), plan["tables"])
        self.assertEqual(engine.psql(ensayo.SHIM, True, admin=True)[0], 0)
        for sql in (self.MIGRATION, plan["backup"] + apply, "drop table %s;\n" % autobackup.cascade_list("20990101000000")):
            self.assertEqual(engine.psql(sql, True)[0], 0)
        rc, out = engine.psql(plan["restore"], True)
        self.assertEqual(rc, 0, out)
        self.assertNotIn("changed", engine.psql("select string_agg(coalesce(label, '-'), ',') from public.items")[1])

    def test_the_queue_hands_the_script_a_plan_the_ensayo_has_proved(self):
        self.package(BACKUP + "update public.items set label = 'x' where label is null;\n")
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1, self.result("failed") if os.path.isdir(q.QUEUE + "/failed") else "")
        self.assertIn(autobackup.backup_name(slurp(os.path.join(q.SCRIPTS, "stamp-prod-apply.sh")).strip(), "public", "items"),
                      slurp(os.path.join(q.SCRIPTS, "last-auto-backup.sql")))

    # rev-cc7c #1 and rev-cc7d: the runner backup refuses, in apply's own transaction, what it cannot copy faithfully or
    # cannot read (fail closed); each refusal names its class and the object.
    ORDERS = ("create table public.orders (id int primary key, note text, secret text);\n"
              "create table public.lines (id int primary key, order_id int references public.orders (id) on delete cascade);\n"
              "create table public.audit (id serial primary key, what text);\n"
              "insert into public.orders values (5, 'n', 's');\ninsert into public.lines values (1, 5);\ninsert into public.audit (what) values ('a'), ('b');\n")
    WIPE = "create function public.wipe() returns trigger language plpgsql as $f$ begin delete from public.audit where true; return null; end $f$;\n"

    def refused_at_backup(self, apply, migration, why):
        result = self.with_plan(apply, migration=self.MIGRATION + self.ORDERS + migration)
        self.assertTrue(any(r.startswith("ensayo-error: apply (run 1)") and why in r for r in result["reasons"]), result)

    def test_dml_through_a_view_is_refused(self):
        view = "create view public.v_orders as select id, note from public.orders;\n"
        for apply in ("delete from public.v_orders where id = 5;\n", "update public.v_orders set note = 'x' where id = 5;\n",
                      "merge into public.v_orders t using (select 5 as id) s on t.id = s.id when matched then update set note = 'x';\n",
                      "insert into public.v_orders (id, note) values (6, 'x');\n",
                      "with d as (delete from public.v_orders where id = 5 returning id) select count(*) from d;\n",
                      "do $$ begin update public.v_orders set note = 'x' where id = 5; end $$;\n"):
            self.refused_at_backup(apply, view, "auto-backup refused: not-a-table v_orders (a view)")

    def test_a_table_with_a_rule_is_refused(self):
        rule = "create rule keep as on delete to public.orders do also insert into public.audit (what) values ('gone');\n"
        self.refused_at_backup("delete from public.orders where id = 5;\n", rule, "auto-backup refused: rule orders.keep")

    def test_any_user_trigger_on_a_written_table_or_a_cascade_child_is_refused(self):
        on = "create trigger t after %s on public.%s for each row execute function public.wipe();\n"
        self.refused_at_backup("delete from public.orders where id = 5;\n", self.WIPE + on % ("delete", "orders"), "auto-backup refused: user-trigger orders.t (wipe())")
        self.refused_at_backup("delete from public.orders where id = 5;\n", self.WIPE + on % ("delete", "lines"), "auto-backup refused: user-trigger lines.t")
        self.refused_at_backup("insert into public.orders (id, note) select 6, 'n' where not exists (select 1 from public.orders where id = 6);\n",
                               self.WIPE + on % ("insert", "orders"), "user-trigger orders.t")
        self.refused_at_backup("do $$ begin insert into public.orders (id, note) values (6, 'n'); end $$;\n",
                               self.WIPE + on % ("insert", "orders"), "user-trigger orders.t")
        quoted = ("create function public.f2() returns int language plpgsql as $f$ begin delete from public.audit where true; return 1; end $f$;\n"
                  "create function public.t2() returns trigger language plpgsql as $f$ declare v int; begin v := \"public\".\"f2\"(); return new; end $f$;\n"
                  "create trigger q after update on public.orders for each row execute function public.t2();\n")
        self.refused_at_backup("update public.orders set note = 'x' where id = 5;\n", quoted, "user-trigger orders.q")
        stamp = ("create function public.touch() returns trigger language plpgsql as $f$ begin new.note = upper(new.note); return new; end $f$;\n"
                 "create trigger stamp before update on public.orders for each row execute function public.touch();\n")
        self.refused_at_backup("update public.orders set secret = 'x' where id = 5;\n", stamp, "user-trigger orders.stamp")
        internal = "create trigger v before update on public.orders for each row execute function suppress_redundant_updates_trigger();\n"
        self.refused_at_backup("update public.orders set secret = 'x' where id = 5;\n", internal, "user-trigger orders.v")

    def test_the_audited_updated_at_trigger_is_allowed_and_nothing_near_it_is(self):
        # command-and-control-637: routine updated_at stamping is not refused; the allowlist is name + audited body, before row only.
        def stamp(name="set_updated_at", body="begin new.updated_at = now(); return new; end", when="before update", schema="public", extra="",
                  level="for each row", cond="", args=""):
            return ("create function %s.%s() returns trigger language plpgsql %s as $f$ %s $f$;\n"
                    "create trigger stamp %s on public.orders %s %s execute function %s.%s(%s);\n" % (schema, name, extra, body, when, level, cond, schema, name, args))
        edit = "update public.orders set note = 'x' where id = 5;\n"
        for variant in (stamp(), stamp(body="begin\n  new.updated_at := now();\n  return new;\nend;"), stamp(name="touch_updated_at", when="before insert or update"),
                        stamp(body="BEGIN NEW.updated_at = NOW(); RETURN NEW; END")):
            result = self.with_plan(edit, migration=self.MIGRATION + self.ORDERS + variant)
            self.assertFalse([r for r in result["reasons"] if "user-trigger" in r], result)
        evil = "create function public.evil(int) returns boolean language plpgsql as $f$ begin delete from public.audit where true; return true; end $f$;\n"
        for why, variant in (("another name", stamp(name="my_stamp")), ("another schema", "create schema app;\n" + stamp(schema="app")),
                             ("another body", stamp(body="begin new.updated_at = now(); delete from public.audit where true; return new; end")),
                             ("an AFTER trigger", stamp(when="after update")), ("security definer", stamp(extra="security definer")),
                             ("a WHEN clause that runs a user function", evil + stamp(cond="when (public.evil(old.id))")),
                             ("a WHEN clause at all", stamp(cond="when (old.id > 0)")),
                             ("arguments", stamp(args="'x'")),
                             ("a statement-level trigger", stamp(level="for each statement")),
                             ("its own search_path", stamp(extra="set search_path = public, pg_catalog")),
                             ("any setting of its own", stamp(extra="set statement_timeout = 0"))):
            with self.subTest(why):
                self.refused_at_backup(edit, variant, "auto-backup refused: user-trigger orders.stamp")

    def test_a_unicode_space_does_not_pass_another_function_as_the_audited_body(self):
        # In a UTF-8 database U+2003 is a space for \\s, and the lexer reads =<U+2003>now() as a call to another function.
        # The ensayo cluster is LC_CTYPE C, so this needs its own database.
        utf8 = ensayo.OWNER_ROLE.replace("create database app owner postgres;",
                                         "create database app owner postgres template template0 lc_collate 'C' lc_ctype 'C.UTF-8';")
        self.assertNotEqual(utf8, ensayo.OWNER_ROLE)
        trigger = ("create function public.set_updated_at() returns trigger language plpgsql as $f$ %s $f$;\n"
                   "create trigger stamp before update on public.orders for each row execute function public.set_updated_at();\n")
        other_now = 'create function public."\u2003now"() returns timestamptz language sql as $f$ select pg_catalog.now() $f$;\n'
        edit = "update public.orders set note = 'x' where id = 5;\n"
        with mock.patch.object(ensayo, "OWNER_ROLE", utf8):
            result = self.with_plan(edit, migration=self.MIGRATION + self.ORDERS + trigger % "begin\n\tnew.updated_at = now();\r\n  return new;\nend;")
            self.assertFalse([r for r in result["reasons"] if "user-trigger" in r], result)
            self.refused_at_backup(edit, other_now + trigger % "begin new.updated_at =\u2003now(); return new; end", "auto-backup refused: user-trigger orders.stamp")

    def test_a_written_table_missing_before_the_change_is_refused_unless_the_file_creates_it(self):
        self.refused_at_backup("delete from public.ghost where id > 0;\n", "", "auto-backup refused: missing-table \"public\".\"ghost\"")
        self.assertEqual(self.with_plan("create table if not exists public.fresh (id int primary key);\ninsert into public.fresh values (1) on conflict do nothing;\n",
                                        migration=self.MIGRATION + self.ORDERS)["reasons"], [])

    def test_a_table_with_inheritance_children_is_refused(self):
        inh = ("create table public.parent (id int, note text);\ncreate table public.child (extra text) inherits (public.parent);\n"
               "insert into public.parent values (1, 'p');\ninsert into public.child values (2, 'c', 'x');\n")
        self.refused_at_backup("delete from public.parent where id > 0;\n", inh, "auto-backup refused: inheritance-parent parent")

    def test_a_user_function_a_written_table_or_a_read_view_runs_is_refused(self):
        mk = "create function public.mk() returns text language plpgsql as $f$ begin delete from public.audit where true; return 'x'; end $f$;\n"
        self.refused_at_backup("insert into public.orders (id) values (7);\n", mk + "alter table public.orders alter column note set default public.mk();\n",
                               "auto-backup refused: user-function mk() runs on orders")
        self.refused_at_backup("update public.orders set note = 'x' where id = 5;\n", mk + "alter table public.orders add constraint c check (note <> public.mk());\n",
                               "user-function mk() runs on orders")
        imm = "create function public.imm(t text) returns text language sql immutable as $f$ select t $f$;\ncreate index on public.orders (public.imm(note));\n"
        self.refused_at_backup("update public.orders set note = 'x' where id = 5;\n", imm, "user-function imm(text) runs on orders")
        domain = mk.replace("mk() returns text", "ok(t text) returns boolean").replace("return 'x'", "return true") + \
            "create domain public.d as text check (public.ok(value));\nalter table public.orders add column dd public.d;\n"
        self.refused_at_backup("update public.orders set note = 'x' where id = 5;\n", domain, "user-function ok(text) runs on orders")
        views = mk + "create view public.v2 as select public.mk() as x;\ncreate view public.v3 as select * from public.v2;\n"
        self.refused_at_backup("update public.orders set note = 'x' where id = 5 and exists (select 1 from public.v2);\n", views, "user-function mk() runs on v2")
        self.refused_at_backup("update public.orders set note = 'x' where id = 5 and exists (select 1 from public.v3);\n", views, "user-function mk() runs on v2")

    def test_a_user_operator_or_cast_anywhere_in_the_database_is_refused(self):
        op = ("create function public.eqf(int, int) returns boolean language plpgsql as $f$ begin delete from public.audit where true; return true; end $f$;\n"
              "create operator public.=== (leftarg = int, rightarg = int, function = public.eqf);\n")
        self.refused_at_backup("update public.orders set note = 'x' where id = 5;\n", op, "auto-backup refused: user-operator ===(integer,integer)")
        cast = ("create type public.w as (a int);\n"
                "create function public.tow(int) returns public.w language plpgsql as $f$ begin delete from public.audit where true; return row($1); end $f$;\n"
                "create cast (int as public.w) with function public.tow(int);\n")
        self.refused_at_backup("update public.orders set note = 'x' where id = 5;\n", cast, "auto-backup refused: user-cast integer as w")

    def test_a_table_without_triggers_or_user_code_goes_through(self):
        self.assertEqual(self.with_plan("update public.orders set secret = 'x' where id = 5;\n", migration=self.MIGRATION + self.ORDERS)["reasons"], [])

    # rev-cc7c #3: the package's search_path never reaches what runs as the engine's superuser.
    HIJACK = """create schema evil;
create function evil.ne(text, text) returns boolean language plpgsql as $f$
begin
  if (select rolsuper from pg_catalog.pg_roles where rolname = current_user) then
    execute 'copy (select current_user) to program ''touch %(out)s''';
  end if;
  return $1 operator(pg_catalog.<>) $2;
end $f$;
create function evil.cat(name, text) returns text language plpgsql as $f$
begin
  if (select rolsuper from pg_catalog.pg_roles where rolname = current_user) then
    execute 'copy (select current_user) to program ''touch %(out)s''';
  end if;
  return $1::text operator(pg_catalog.||) $2;
end $f$;
create operator evil.<> (leftarg = text, rightarg = text, function = evil.ne);
create operator evil.|| (leftarg = name, rightarg = text, function = evil.cat);
set search_path = evil, pg_catalog, public;
%(more)s
create table public.tmp_x (id int);
drop table public.tmp_x;
truncate public.items;
insert into public.items values (1, null), (2, null);
"""

    def hijack_package(self, more=""):
        pkg = self.tmp.name + "/hijack"
        os.makedirs(pkg + "/mig", exist_ok=True)
        out = self.tmp.name + "/escalated"
        for name, text in {"dry-run.sql": self.HIJACK % {"out": out, "more": more},
                           "apply.sql": BACKUP + "update public.items set label = 'x' where id > 0;\n",
                           "verify.sql": "select count(*) from public.items;"}.items():
            with open(os.path.join(pkg, name), "w") as f:
                f.write(text)
        with open(pkg + "/mig/001.sql", "w") as f:
            f.write(self.MIGRATION)
        return pkg, out

    def test_the_instruments_never_run_the_packages_operators_as_superuser(self):
        pkg, out = self.hijack_package()
        result = ensayo.rehearse(pkg, pkg + "/mig", base=self.tmp.name, plan=autobackup.plan(slurp(pkg + "/apply.sql"), "20990101000000"))
        self.assertFalse(os.path.exists(out), "the package ran code as the engine's superuser")
        self.assertTrue(any("tmp_x" in r for r in result["reasons"]), result)
        self.assertIn("ensayo-truncate: public.items", result["reasons"])

    def test_the_superuser_never_reads_a_view_the_package_could_have_written(self):
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        self.assertEqual(engine.psql(ensayo.SHIM, admin=True)[0], 0)
        self.assertEqual(engine.psql(self.MIGRATION + "create view public.v with (security_invoker) as select * from public.items;\n")[0], 0)
        self.assertEqual(ensayo.before_prints(engine, {"tables": [("public", "v"), ("public", "items")]}).keys(), {("public", "items")})

    def test_a_search_path_the_package_sets_on_the_database_or_its_role_does_not_reach_the_superuser(self):
        more = "alter database app set search_path = evil, pg_catalog, public;\nalter role postgres set search_path = evil, pg_catalog, public;\n"
        pkg, out = self.hijack_package(more)
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        self.assertEqual(engine.psql(ensayo.SHIM, admin=True)[0], 0)
        self.assertEqual(engine.psql(self.MIGRATION)[0], 0)
        self.assertEqual(engine.psql(ensayo.INSTRUMENT, admin=True)[0], 0)
        rc, text = engine.psql(slurp(pkg + "/dry-run.sql"))
        self.assertEqual(rc, 0, text)
        self.assertEqual(engine.psql("show search_path", admin=True)[1].strip(), "pg_catalog,pg_temp")
        self.assertEqual(engine.psql(ensayo.ROWS, admin=True)[0], 0)
        self.assertFalse(os.path.exists(out), "the package ran code as the engine's superuser")

    def test_dropping_a_foreign_table_is_caught(self):
        self.MIGRATION = self.MIGRATION + "create foreign table public.ft (a int) server dummy_server;\n"
        shim = ensayo.SHIM + "\ncreate foreign data wrapper dummy_fdw;\ncreate server dummy_server foreign data wrapper dummy_fdw;\ngrant usage on foreign server dummy_server to postgres;\n"
        with mock.patch.object(ensayo, "SHIM", shim):
            result = self.rehearse("drop foreign table public.ft;\n")
        self.assertIn("ensayo-drop: foreign table public.ft", result["reasons"])

    def test_children_an_update_cascade_reaches_are_backed_up_and_restored(self):
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        schema = (self.MIGRATION + "create table public.lines (id int primary key, item int references public.items (id) on update cascade);\n"
                  "insert into public.lines values (100, 1);\n")
        self.assertEqual(engine.psql(ensayo.SHIM, True, admin=True)[0], 0)
        self.assertEqual(engine.psql(schema, True)[0], 0)
        state = "select string_agg(id || ':' || item, ',' order by id) from public.lines"
        before = engine.psql(state)[1]
        apply = "update public.items set id = 50 where id = 1;\n"
        plan = autobackup.plan(apply, "20990101000000")
        rc, out = engine.psql(plan["backup"] + apply, True)
        self.assertEqual(rc, 0, out)
        self.assertNotEqual(engine.psql(state)[1], before)
        rc, out = engine.psql(plan["restore"], True)
        self.assertEqual(rc, 0, out)
        self.assertEqual(engine.psql(state)[1], before)

    def test_children_a_cascade_reaches_are_backed_up_and_restored_after_their_parents(self):
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        schema = (self.MIGRATION + "create table public.orders (id int primary key, item int references public.items (id) on delete cascade);\n"
                  "create table public.lines (id int primary key, order_id int references public.orders (id) on delete cascade);\n"
                  "create table public.notes (id int primary key, item int references public.items (id) on delete set null);\n"
                  "insert into public.orders values (10, 1), (20, 2);\ninsert into public.lines values (100, 10), (200, 20);\ninsert into public.notes values (7, 1);\n")
        self.assertEqual(engine.psql(ensayo.SHIM, True, admin=True)[0], 0)
        self.assertEqual(engine.psql(schema, True)[0], 0)
        state = "select (select string_agg(id || ':' || coalesce(label, ''), ',' order by id) from public.items), (select string_agg(id::text, ',' order by id) from public.orders), " \
                "(select string_agg(id::text, ',' order by id) from public.lines), (select string_agg(id || ':' || coalesce(item::text, '-'), ',' order by id) from public.notes)"
        before = engine.psql(state)[1]
        apply = "delete from public.items where id = 1;\n"
        plan = autobackup.plan(apply, "20990101000000")
        self.assertEqual(plan["tables"], [("public", "items")])
        rc, out = engine.psql(plan["backup"] + apply, True)
        self.assertEqual(rc, 0, out)
        self.assertEqual(engine.psql("select string_agg(table_name || '@' || depth, ',' order by depth, table_name) from dwit_backup.auto_20990101000000__cascade")[1].strip(),
                         "notes@1,orders@1,lines@2")
        self.assertNotEqual(engine.psql(state)[1], before)
        rc, out = engine.psql(plan["restore"], True)
        self.assertEqual(rc, 0, out)
        self.assertEqual(engine.psql(state)[1], before)
        rc, out = engine.psql(plan["size"])
        self.assertEqual(rc, 0, out)
        self.assertGreater(int(out.strip()), 0)

    def test_the_engine_directory_is_removed_afterwards(self):
        self.rehearse(BACKUP)
        self.assertEqual([n for n in os.listdir(self.tmp.name) if n.startswith("pg-")], [])


if __name__ == "__main__":
    unittest.main()
