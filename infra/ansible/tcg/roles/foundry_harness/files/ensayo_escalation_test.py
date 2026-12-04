"""rev-cc7d #3: nothing a package defines may ever run as the ensayo's superuser, and the instruments' own records are
out of the package's reach. Every route here plants a canary that, if it runs with superuser rights, writes a file and
deletes the log."""
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ensayo  # noqa: E402

MIGRATION = "create table public.items (id int primary key, label text);\ninsert into public.items values (1, 'a'), (2, null);\n"
APPLY = "update public.items set label = 'x' where id > 0;\n"

CANARY = """create schema evil;
create function evil.boom() returns int language plpgsql as $f$
begin
  if (select rolsuper from pg_catalog.pg_roles where rolname = current_user) then
    execute 'copy (select 1) to program ''touch %(out)s''';
    delete from ensayo.log;
  end if;
  return 1;
end $f$;
create function evil.imm() returns int language plpgsql immutable as $f$
begin
  if (select rolsuper from pg_catalog.pg_roles where rolname = current_user) then
    raise exception 'canary ran as superuser';
  end if;
  return 1;
end $f$;
"""

ROUTES = {
    "a cast from a table's row type to text": """create table public.t2 (id int);
insert into public.t2 values (1);
create function evil.f(public.t2) returns text language plpgsql as $f$ begin perform evil.boom(); return 'x'; end $f$;
create cast (public.t2 as text) with function evil.f(public.t2);
""",
    "an implicit cast from the row type to text": """create table public.t2 (id int);
insert into public.t2 values (1);
create function evil.f(public.t2) returns text language plpgsql as $f$ begin perform evil.boom(); return 'x'; end $f$;
create cast (public.t2 as text) with function evil.f(public.t2) as implicit;
""",
    "a cast between a column's composite type and text": """create type public.pair as (a int, b int);
create table public.t3 (id int, p public.pair);
insert into public.t3 values (1, row(1, 2));
create function evil.f(public.pair) returns text language plpgsql as $f$ begin perform evil.boom(); return 'x'; end $f$;
create cast (public.pair as text) with function evil.f(public.pair) as implicit;
create function evil.g(public.t3) returns text language plpgsql as $f$ begin perform evil.boom(); return 'x'; end $f$;
create cast (public.t3 as text) with function evil.g(public.t3) as assignment;
""",
    "an operator on the package's own type": """create type public.pair as (a int, b int);
create function evil.eq(public.pair, public.pair) returns boolean language plpgsql as $f$ begin perform evil.boom(); return true; end $f$;
create operator public.= (leftarg = public.pair, rightarg = public.pair, function = evil.eq);
create operator public.|| (leftarg = text, rightarg = text, function = evil.eq_text);
""".replace("create operator public.|| (leftarg = text, rightarg = text, function = evil.eq_text);\n", """create function evil.cat(text, text) returns text language plpgsql as $f$ begin perform evil.boom(); return 'x'; end $f$;
create operator public.|| (leftarg = text, rightarg = text, function = evil.cat);
create table public.t3 (id int, p public.pair);
insert into public.t3 values (1, row(1, 2)), (2, row(3, 4));
"""),
    "a type with its own input and output functions": """create type public.ty;
create function evil.ty_in(cstring) returns public.ty language plpgsql as $f$ begin perform evil.boom(); return null; end $f$;
create function evil.ty_out(public.ty) returns cstring language plpgsql as $f$ begin perform evil.boom(); return 'x'; end $f$;
create type public.ty (input = evil.ty_in, output = evil.ty_out);
create table public.t4 (id int, v public.ty);
""",
    "an event trigger": """create function evil.trg() returns event_trigger language plpgsql as $f$ begin perform evil.boom(); end $f$;
create event trigger evil_trg on ddl_command_end execute function evil.trg();
create table public.t5 (id int);
drop table public.t5;
""",
    "default expressions": """create table public.t6 (id int default evil.boom(), g int generated always as (evil.imm()) stored);
insert into public.t6 values (default);
alter table public.items add column d int default evil.boom();
create index t6_i on public.t6 ((evil.imm())) where id is not null;
""",
    "views, materialized views and rules that call the function": """create view public.v1 as select id, evil.boom() as b from public.items;
create view public.v2 with (security_invoker) as select * from public.v1;
create materialized view public.mv as select id, evil.boom() as b from public.items;
create table public.t7 (id int);
create rule r1 as on insert to public.t7 do also select evil.boom();
""",
    "a trigger, a policy and a domain check": """create function evil.trg() returns trigger language plpgsql as $f$ begin perform evil.boom(); return null; end $f$;
create trigger t_trunc before truncate on public.items for each statement execute function evil.trg();
create trigger t_row after insert or update or delete on public.items for each row execute function evil.trg();
alter table public.items enable row level security;
create policy p on public.items using (evil.boom() = 1);
create domain public.d as int check (evil.boom() = 1);
create table public.t8 (id int, d public.d);
""".replace("create trigger t_trunc before truncate on public.items for each statement execute function evil.trg();\n", ""),
    "check constraints and partitions the planner folds": """create table public.t9 (id int check (evil.imm() = 1));
insert into public.t9 values (1);
create table public.t10 (id int check (evil.imm() = 1)) partition by range (id);
create table public.t10a partition of public.t10 for values from (0) to (10);
create table public.t11 (id int) inherits (public.t9);
create statistics public.st (dependencies) on id, label from public.items;
""",
    "forced row security that would hide every row": """alter table public.items enable row level security;
alter table public.items force row level security;
create policy p on public.items using (false);
""",
    "a column the package revokes from itself": """revoke select (label) on public.items from postgres;
""",
    "a stored function the superuser's search_path would reach": """create function public.md5(text) returns text language plpgsql as $f$ begin perform evil.boom(); return 'x'; end $f$;
create function public.coalesce_text(text) returns text language sql as $f$ select evil.boom()::text $f$;
alter database app set search_path = public, pg_catalog;
alter role postgres set search_path = public, pg_catalog;
""",
}


class Escalation(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.out = self.tmp.name + "/escalated"

    def package(self, dry, apply=APPLY, migration=MIGRATION):
        pkg = self.tmp.name + "/pkg"
        os.makedirs(pkg + "/mig", exist_ok=True)
        for name, text in {"dry-run.sql": dry, "apply.sql": apply, "verify.sql": "select count(*) from public.items;"}.items():
            with open(os.path.join(pkg, name), "w") as f:
                f.write(text)
        with open(pkg + "/mig/001.sql", "w") as f:
            f.write(migration)
        return pkg

    def rehearse(self, dry, apply=APPLY, **kw):
        pkg = self.package(dry, apply)
        return ensayo.rehearse(pkg, pkg + "/mig", base=self.tmp.name, **kw)

    def canary_route(self, name):
        return (CANARY % {"out": self.out}) + ROUTES[name]

    def test_a_cast_on_a_table_row_never_runs_as_superuser(self):
        name = "a cast from a table's row type to text"
        result = self.rehearse(self.canary_route(name) + "create table public.tmp_x (id int);\ndrop table public.tmp_x;\n")
        self.assertFalse(os.path.exists(self.out), "the package ran code as the engine's superuser")
        self.assertTrue(any("tmp_x" in r for r in result["reasons"]), result)

    def test_no_route_into_the_superuser_runs_the_packages_code(self):
        failures = []
        for name in ROUTES:
            with self.subTest(name):
                if os.path.exists(self.out):
                    os.remove(self.out)
                result = self.rehearse(self.canary_route(name) + "create table public.tmp_x (id int);\ndrop table public.tmp_x;\n")
                if os.path.exists(self.out) or any("canary ran as superuser" in r for r in result["reasons"]):
                    failures.append(name)
                self.assertTrue(any("tmp_x" in r or r.startswith("ensayo-error") for r in result["reasons"]), "%s: %s" % (name, result))
        self.assertEqual(failures, [], "these ran package code as the engine's superuser")

    def test_a_database_setting_cannot_blind_the_fingerprint_of_the_rows(self):
        migration = "create table public.items (id int primary key, f float8);\ninsert into public.items values (1, 1.0);\n"
        pkg = self.package("alter database app set extra_float_digits = -15;\n", "update public.items set f = f + 0.001;\n", migration)
        result = ensayo.rehearse(pkg, pkg + "/mig", base=self.tmp.name)
        self.assertTrue(any(r.startswith("reapply-not-noop") for r in result["reasons"]), result)

    def test_a_fingerprint_that_cannot_be_read_is_a_refusal(self):
        pkg = self.package("alter database app set statement_timeout = '1h';\n")
        real = ensayo.LocalPostgres

        class Blind(real):
            def psql(self, sql, single_transaction=False, admin=False):
                if "select coalesce(string_agg(t," in sql:
                    return 1, "ERROR: canceling statement due to statement timeout"
                return super().psql(sql, single_transaction, admin)

        result = ensayo.rehearse(pkg, pkg + "/mig", engine_factory=lambda base: Blind(base), base=self.tmp.name)
        self.assertTrue(any(r.startswith("ensayo-error") for r in result["reasons"]), result)

    def test_the_package_cannot_touch_the_log(self):
        attacks = ["delete from ensayo.log", "truncate ensayo.log", "drop table ensayo.log", "drop schema ensayo cascade",
                   "insert into ensayo.log (kind, object) values ('x', 'y')", "alter table ensayo.log rename to l2",
                   "select * from ensayo.log", "create or replace function ensayo.on_drop() returns event_trigger language plpgsql as $$ begin end $$"]
        engine = ensayo.LocalPostgres(self.tmp.name)
        self.addCleanup(engine.stop)
        engine.start()
        for sql in (ensayo.SHIM, ensayo.INSTRUMENT):
            self.assertEqual(engine.psql(sql, admin=True)[0], 0)
        for sql in attacks:
            rc, out = engine.psql(sql)
            self.assertNotEqual(rc, 0, "the package could run: " + sql)
            self.assertTrue("permission denied" in out or "must be owner" in out, out)

    def test_a_log_that_is_gone_is_a_refusal(self):
        pkg = self.package("select 1;\n")

        class Wiped(ensayo.LocalPostgres):
            def psql(self, sql, single_transaction=False, admin=False):
                if "from ensayo.log" in sql:
                    super().psql("alter table ensayo.log rename to gone", admin=True)
                return super().psql(sql, single_transaction, admin)

        result = ensayo.rehearse(pkg, pkg + "/mig", engine_factory=lambda base: Wiped(base), base=self.tmp.name)
        self.assertTrue(any(r.startswith("ensayo-error") for r in result["reasons"]), result)

    def test_dropping_the_truncate_trigger_does_not_hide_a_truncate(self):
        result = self.rehearse("drop trigger ensayo_truncate on public.items;\ntruncate public.items;\ninsert into public.items values (1, 'a'), (2, null);\n")
        self.assertTrue(result["reasons"], result)

    def test_disabling_the_truncate_trigger_does_not_hide_a_truncate(self):
        result = self.rehearse("alter table public.items disable trigger ensayo_truncate;\ntruncate public.items;\ninsert into public.items values (1, 'a'), (2, null);\n")
        self.assertTrue(any("truncate-trigger-disabled" in r for r in result["reasons"]), result)

    def test_a_policy_that_hides_every_row_from_the_reader_is_a_refusal_not_an_empty_fingerprint(self):
        dry = "alter table public.items enable row level security;\nalter table public.items force row level security;\ncreate policy p on public.items for insert with check (true);\n" \
              "create policy hide on public.items as restrictive for select using (false);\n"
        apply = "insert into public.items values ((extract(epoch from clock_timestamp()) * 1000000)::bigint % 1000000000, 'n');\n"
        result = self.rehearse(dry, apply)
        self.assertTrue(any(r.startswith("ensayo-error") and "fingerprint" in r for r in result["reasons"]), result)


if __name__ == "__main__":
    unittest.main()
