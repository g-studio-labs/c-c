import json
import os
import shutil
import stat
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import apply_queue as q  # noqa: E402

REF = "abcdefghijklmnopqrst"

APPLY = """
begin;
create table if not exists dwit_backup.items_20990101 as select * from public.items;
insert into dwit_backup.defs_20990101 (name, def) select 'f', pg_get_functiondef('public.f()'::regprocedure);
insert into dwit_backup.defs_20990101 (name, def) select 'v', pg_get_viewdef('public.v'::regclass);
insert into dwit_backup.defs_20990101 (name, def) select polname, 'policy' from pg_policies where tablename = 'items';
insert into dwit_backup.defs_20990101 (name, def) select tgname, pg_get_triggerdef(oid) from pg_trigger where tgname = 't';
update public.items set label = 'x' where label is null;
create or replace function public.f() returns int language sql as $$ select 1; $$;
create or replace view public.v as select 1;
drop policy if exists p on public.items;
drop trigger if exists t on public.items;
commit;
"""


class Queue(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        q.QUEUE = self.tmp.name + "/queue"
        q.STAGE = self.tmp.name + "/stage"
        q.SCRIPTS = self.tmp.name + "/scripts"
        os.makedirs(q.SCRIPTS)
        for name in ("prod-apply.sh", "prod-deploy-fn.sh"):
            p = os.path.join(q.SCRIPTS, name)
            with open(p, "w") as f:
                f.write('#!/bin/sh\necho "$@" > "$(dirname "$0")/last-%s"\n[ -z "$FAIL" ]\n' % name)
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

    def sql_job(self, name="a", apply=APPLY, drop=(), mode="apply"):
        files = {"dry-run.sql": "select 1;", "apply.sql": apply, "restore.sql": "select 2;", "verify.sql": "select 3;"}
        for f in drop:
            files.pop(f)
        d = self.job(name, {"kind": "sql", "ref": REF, "task": "proj-12", "mode": mode})
        for rel, text in files.items():
            with open(os.path.join(d, rel), "w") as f:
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

    def last(self, script):
        with open(os.path.join(q.SCRIPTS, "last-" + script)) as f:
            return f.read().split()

    # --- the queue itself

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

    def test_a_restore_job_needs_only_restore_and_verify_and_passes_restore(self):
        self.sql_job(mode="restore", drop=("apply.sql", "dry-run.sql"))
        q.main()
        self.assertEqual(self.last("prod-apply.sh")[-1], "restore")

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

    def test_a_symlink_in_the_package_is_refused(self):
        d = self.job("a", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "f", "source": "link"})
        os.symlink("/etc", d + "/link")
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))
        self.assertIn("symlinks", self.result("failed"))

    def test_a_function_job_passes_function_source_and_mode(self):
        self.job("a", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "my-fn", "source": "src", "mode": "dry-run"}, files=["src/x"])
        q.main()
        argv = self.last("prod-deploy-fn.sh")
        self.assertEqual((argv[0], argv[1], argv[3], argv[4]), (REF, "my-fn", "proj-12", "dry-run"))
        self.assertTrue(argv[2].startswith(os.path.realpath(q.STAGE)) and argv[2].endswith("/src"))

    # --- the production protocol: one test per refusal reason

    def test_refuses_a_package_without_a_dry_run(self):
        self.refused("missing-dry-run", drop=("dry-run.sql",))

    def test_an_ensayo_counts_as_the_dry_run(self):
        d = self.sql_job(drop=("dry-run.sql",))
        with open(d + "/ensayo.sql", "w") as f:
            f.write("select 1;")
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1)

    def test_refuses_a_package_without_apply(self):
        self.refused("missing-apply", drop=("apply.sql",))

    def test_refuses_a_package_without_restore(self):
        self.refused("missing-restore", drop=("restore.sql",))

    def test_refuses_a_package_without_verify(self):
        self.refused("missing-verify", drop=("verify.sql",))

    def test_refuses_an_apply_without_a_row_backup(self):
        self.refused("no-row-backup", apply="begin;\nupdate public.items set a = 1;\ncommit;")

    def test_a_backup_named_only_in_a_comment_or_a_string_is_not_a_backup(self):
        self.refused("no-row-backup", apply="begin;\n-- insert into dwit_backup.x select 1;\nselect 'insert into dwit_backup.x';\nupdate public.items set a = 1;\ncommit;")

    def test_refuses_a_replaced_function_without_its_definition_saved(self):
        apply = APPLY.replace("pg_get_functiondef", "pg_get_functionargs")
        self.refused("no-definition-backup: apply.sql replaces or drops a function", apply=apply)

    def test_refuses_a_replaced_view_without_its_definition_saved(self):
        self.refused("a view without saving pg_get_viewdef", apply=APPLY.replace("pg_get_viewdef", "pg_get_x"))

    def test_refuses_a_dropped_policy_without_its_definition_saved(self):
        self.refused("a policy without saving pg_policies", apply=APPLY.replace("pg_policies", "pg_tables"))

    def test_refuses_a_dropped_trigger_without_its_definition_saved(self):
        self.refused("a trigger without saving pg_get_triggerdef", apply=APPLY.replace("pg_get_triggerdef", "pg_get_x"))

    def test_refuses_a_backup_that_comes_after_the_first_change(self):
        apply = "begin;\nupdate public.items set a = 1;\ncreate table dwit_backup.late as select * from public.items;\ncommit;"
        self.refused("backup-after-change", apply=apply)

    def test_refuses_a_definition_saved_after_the_first_change(self):
        apply = ("begin;\ncreate table dwit_backup.rows_1 as select * from public.items;\nupdate public.items set a = 1;\n"
                 "insert into dwit_backup.defs_1 select pg_get_functiondef('public.f()'::regprocedure);\n"
                 "create or replace function public.f() returns int language sql as $$ select 1; $$;\ncommit;")
        self.refused("backup-after-change: the function definition", apply=apply)

    def test_refuses_an_apply_without_begin_or_without_commit_alone(self):
        self.refused("not-one-transaction", apply=APPLY.replace("begin;", ""))

    def test_refuses_an_apply_that_is_not_one_transaction(self):
        self.refused("not-one-transaction", apply=APPLY.replace("begin;", "").replace("commit;", ""))
        self.refused("not-one-transaction", apply=APPLY.replace("commit;", ""))

    def test_refuses_an_apply_that_drops_a_live_table(self):
        for stmt in ("drop table public.items", "drop table if exists items cascade", "drop schema public cascade", "drop table dwit_backup.x, public.items"):
            self.refused("drops-live-table", apply=APPLY.replace("commit;", stmt + ";\ncommit;"))

    def test_refuses_an_apply_that_truncates_a_live_table(self):
        self.refused("drops-live-table", apply=APPLY.replace("commit;", "truncate table public.items restart identity;\ncommit;"))

    def test_refuses_an_apply_that_deletes_every_row_of_a_live_table(self):
        self.refused("empties-live-table", apply=APPLY.replace("commit;", "delete from public.items;\ncommit;"))

    def test_dropping_a_backup_table_is_allowed(self):
        self.sql_job(apply=APPLY.replace("begin;", "begin;\ndrop table if exists dwit_backup.old_20980101;"))
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1)

    def test_the_statement_splitter_ignores_semicolons_in_bodies_and_comments(self):
        text = "begin; -- drop table public.x;\n/* truncate public.y; */ create function f() returns int as $$ select 1; drop table public.z; $$ language sql; commit;"
        self.assertEqual(len(q.sql_statements(text)), 3)
        self.assertFalse([r for r in q.check_apply_sql(text) if r.startswith("drops-live-table")])


if __name__ == "__main__":
    unittest.main()
