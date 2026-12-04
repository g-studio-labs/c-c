"""The ensayo (rehearsal) of an sql package, on a disposable Postgres that never sees production.

With the package's migrations (supabase/migrations, or job["migrations"]) it builds the schema from scratch, installs
a sql_drop event trigger and a statement-level TRUNCATE trigger on every table, then runs dry-run.sql, apply.sql
twice and verify.sql, and refuses when anything outside dwit_backup is dropped (a table, a schema or a column) or
truncated, when any of them errors, or when the second apply changes the schema or a row. Without migrations there
is nothing to rehearse on: the static check is all there is and the answer says «static-only».

Engines: `local` runs the PostgreSQL binaries as the calling user in a private directory (the apply user has no
user manager, so no rootless docker of its own); `docker` runs the same steps in a throwaway container.
"""
import os
import shutil
import socket
import subprocess
import tempfile
import time

import autobackup
import sqlcheck

TIMEOUT = 600
SHIM = """
do $$ begin
  if not exists (select from pg_roles where rolname = 'anon') then create role anon nologin; end if;
  if not exists (select from pg_roles where rolname = 'authenticated') then create role authenticated nologin; end if;
  if not exists (select from pg_roles where rolname = 'service_role') then create role service_role nologin bypassrls; end if;
end $$;
create schema if not exists auth;
create schema if not exists extensions;
create schema if not exists dwit_backup;
create or replace function auth.uid() returns uuid language sql stable as $$ select null::uuid $$;
create or replace function auth.role() returns text language sql stable as $$ select null::text $$;
create or replace function auth.jwt() returns jsonb language sql stable as $$ select '{}'::jsonb $$;
"""
INSTRUMENT = """
create schema ensayo;
create table ensayo.log (at timestamptz default now(), kind text, object text);
create function ensayo.on_drop() returns event_trigger language plpgsql as $$
declare r record;
begin
  for r in select * from pg_event_trigger_dropped_objects() loop
    if r.object_type in ('table', 'foreign table', 'schema', 'table column')
       and coalesce(r.schema_name, '') <> 'dwit_backup'
       and r.object_identity <> 'dwit_backup'
       and not r.is_temporary then
      insert into ensayo.log (kind, object) values ('drop', r.object_type || ' ' || coalesce(r.object_identity, ''));
    end if;
  end loop;
end $$;
create event trigger ensayo_drop on sql_drop execute function ensayo.on_drop();
create function ensayo.on_truncate() returns trigger language plpgsql as $$
begin
  insert into ensayo.log (kind, object) values ('truncate', tg_table_schema || '.' || tg_table_name);
  return null;
end $$;
do $$
declare r record;
begin
  for r in select schemaname, tablename from pg_tables
           where schemaname not in ('pg_catalog', 'information_schema', 'dwit_backup', 'ensayo') loop
    execute format('create trigger ensayo_truncate before truncate on %I.%I for each statement execute function ensayo.on_truncate()', r.schemaname, r.tablename);
  end loop;
end $$;
"""
ROWS = """
select coalesce(string_agg(t, '|' order by t), '') from (
  select schemaname || '.' || tablename || ':' ||
         (xpath('/row/c/text()', query_to_xml(format('select md5(coalesce(string_agg(x::text, %L order by x::text), %L)) as c from %I.%I x', ',', '', schemaname, tablename), false, true, '')))[1]::text as t
  from pg_tables where schemaname not in ('pg_catalog', 'information_schema', 'dwit_backup', 'ensayo')
) s
"""


COLUMNS = """select coalesce(string_agg(format('%%I', attname), ', ' order by attnum), '') from pg_attribute
 where attrelid = to_regclass(%s) and attnum > 0 and not attisdropped and attgenerated = ''"""
PRINT = "select md5(coalesce(string_agg(r::text, ',' order by r::text), '')) from (select %s from %s) r"


class EnsayoError(Exception):
    pass


def stable(dump):
    """pg_dump writes a random \\restrict token on every run."""
    return "\n".join(l for l in dump.splitlines() if not l.startswith(("\\restrict", "\\unrestrict")))


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def find_bin(name, bin_dir=None):
    for d in ([bin_dir] if bin_dir else []) + ([os.environ["SESSION_PG_BIN"]] if os.environ.get("SESSION_PG_BIN") else []):
        if os.path.exists(os.path.join(d, name)):
            return os.path.join(d, name)
    found = shutil.which(name)
    if not found:
        raise EnsayoError("%s not found: install the PostgreSQL server package or set SESSION_PG_BIN" % name)
    return found


class LocalPostgres:
    def __init__(self, base, bin_dir=None, run=subprocess.run):
        self.base, self.bin_dir, self.run = base, bin_dir, run
        self.dir = tempfile.mkdtemp(prefix="pg-", dir=base)
        self.port = free_port()
        self.started = False

    def tool(self, name):
        return find_bin(name, self.bin_dir)

    def cmd(self, name, *args):
        return [self.tool(name), "-h", "127.0.0.1", "-p", str(self.port), "-U", "postgres", *args]

    def start(self):
        data = os.path.join(self.dir, "data")
        res = self.run([self.tool("initdb"), "-D", data, "-U", "postgres", "--auth=trust", "-E", "UTF8", "--no-sync", "-A", "trust"], capture_output=True, text=True, timeout=TIMEOUT)
        if res.returncode != 0:
            raise EnsayoError("initdb failed: %s" % res.stderr.strip()[-300:])
        opts = "-c listen_addresses=127.0.0.1 -p %d -c fsync=off -c unix_socket_directories=" % self.port
        res = self.run([self.tool("pg_ctl"), "-D", data, "-o", opts, "-w", "-l", os.path.join(self.dir, "log"), "start"], capture_output=True, text=True, timeout=TIMEOUT)
        if res.returncode != 0:
            raise EnsayoError("pg_ctl start failed: %s" % res.stderr.strip()[-300:])
        self.started = True

    def psql(self, sql, single_transaction=False):
        args = ["-X", "-q", "-v", "ON_ERROR_STOP=1", "-tA", "-f", "-"] + (["--single-transaction"] if single_transaction else [])
        res = self.run(self.cmd("psql", *args), input=sql, capture_output=True, text=True, timeout=TIMEOUT,
                       env=dict(os.environ, PGOPTIONS="-c client_min_messages=warning"))
        return res.returncode, (res.stdout + res.stderr)

    def schema_dump(self):
        res = self.run(self.cmd("pg_dump", "--schema-only", "--no-owner", "--exclude-schema=dwit_backup", "--exclude-schema=ensayo"), capture_output=True, text=True, timeout=TIMEOUT)
        if res.returncode != 0:
            raise EnsayoError("pg_dump failed: %s" % res.stderr.strip()[-300:])
        return stable(res.stdout)

    def stop(self):
        if self.started:
            self.run([self.tool("pg_ctl"), "-D", os.path.join(self.dir, "data"), "-m", "immediate", "-w", "stop"], capture_output=True, text=True, timeout=120)
        shutil.rmtree(self.dir, ignore_errors=True)


class DockerPostgres:
    IMAGE = "postgres:17-alpine"

    def __init__(self, base=None, run=subprocess.run):
        self.run, self.name = run, "ensayo-%d-%d" % (os.getpid(), int(time.time()))

    def start(self):
        res = self.run(["docker", "run", "-d", "--rm", "--name", self.name, "-e", "POSTGRES_HOST_AUTH_METHOD=trust", self.IMAGE], capture_output=True, text=True, timeout=TIMEOUT)
        if res.returncode != 0:
            raise EnsayoError("docker run failed: %s" % res.stderr.strip()[-300:])
        for _ in range(60):
            if self.run(["docker", "exec", self.name, "pg_isready", "-U", "postgres", "-q"], capture_output=True, timeout=30).returncode == 0:
                return
            time.sleep(1)
        raise EnsayoError("the container never became ready")

    def psql(self, sql, single_transaction=False):
        args = ["-X", "-q", "-v", "ON_ERROR_STOP=1", "-tA", "-U", "postgres", "-f", "-"] + (["--single-transaction"] if single_transaction else [])
        res = self.run(["docker", "exec", "-i", "-e", "PGOPTIONS=-c client_min_messages=warning", self.name, "psql", *args], input=sql, capture_output=True, text=True, timeout=TIMEOUT)
        return res.returncode, (res.stdout + res.stderr)

    def schema_dump(self):
        res = self.run(["docker", "exec", self.name, "pg_dump", "-U", "postgres", "--schema-only", "--no-owner", "--exclude-schema=dwit_backup", "--exclude-schema=ensayo"], capture_output=True, text=True, timeout=TIMEOUT)
        if res.returncode != 0:
            raise EnsayoError("pg_dump failed: %s" % res.stderr.strip()[-300:])
        return stable(res.stdout)

    def stop(self):
        self.run(["docker", "rm", "-f", self.name], capture_output=True, timeout=60)


def make_engine(base):
    if os.environ.get("SESSION_ENSAYO_ENGINE", "local") == "docker":
        return DockerPostgres(base)
    return LocalPostgres(base)


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def table_print(engine, live, cols):
    rc, out = engine.psql(PRINT % (cols, live))
    return out.strip() if rc == 0 else "error: " + out.strip()[-120:]


def before_prints(engine, plan):
    """{(schema, table): (columns, fingerprint)} of the tables the automatic backup will copy, as they are now."""
    found = {}
    for schema, table in plan["tables"]:
        live = autobackup.qualified(schema, table)
        rc, cols = engine.psql(COLUMNS % autobackup.literal(live))
        if rc == 0 and cols.strip():
            found[(schema, table)] = (cols.strip(), table_print(engine, live, cols.strip()))
    return found


def rehearse(pkg, migrations, engine_factory=make_engine, base=None, plan=None):
    """Runs the ensayo. Returns {"mode": "dynamic" | "static-only", "reasons": [...]}. With a plan from
    autobackup.plan, the first apply runs after the runner's backup and the ensayo proves that backup holds the rows
    the tables had before it, and that restore-auto.sql brings them back."""
    if not migrations or not os.path.isdir(migrations):
        return {"mode": "static-only", "reasons": []}
    files = sorted(f for f in os.listdir(migrations) if f.endswith(".sql") and os.path.isfile(os.path.join(migrations, f)))
    if not files:
        return {"mode": "static-only", "reasons": []}
    base = base or tempfile.gettempdir()
    os.makedirs(base, exist_ok=True)
    engine = engine_factory(base)
    reasons = []
    try:
        engine.start()

        def step(label, sql, single=False):
            rc, out = engine.psql(sql, single)
            if rc != 0:
                reasons.append("ensayo-error: %s failed: %s" % (label, out.strip()[-300:]))
            return rc == 0, out

        ok, _ = step("the supabase shim", SHIM)
        for name in files:
            if not ok:
                break
            ok, _ = step("migration %s" % name, read(os.path.join(migrations, name)))
        if not ok:
            return {"mode": "dynamic", "reasons": reasons}
        ok, _ = step("the instruments", INSTRUMENT)
        if ok:
            ok, _ = step("dry-run", read(next(os.path.join(pkg, n) for n in ("dry-run.sql", "ensayo.sql") if os.path.isfile(os.path.join(pkg, n)))))
        apply_sql = read(os.path.join(pkg, "apply.sql"))
        before = before_prints(engine, plan) if plan and ok else {}
        states = []
        for n in (1, 2):
            if not ok:
                break
            ok, _ = step("apply (run %d)" % n, (plan["backup"] + "\n" + apply_sql) if plan and n == 1 else apply_sql, single=True)
            if ok and n == 1:
                for (schema, table), (cols, was) in before.items():
                    saved = "%s.%s" % (sqlcheck.BACKUP_SCHEMA, autobackup.ident(autobackup.backup_name(plan["stamp"], schema, table)))
                    if table_print(engine, saved, cols) != was:
                        reasons.append("auto-backup-not-old-rows: the backup of %s.%s does not hold the rows it had before apply" % (schema, table))
            if ok:
                _, rows = engine.psql(ROWS)
                states.append((engine.schema_dump(), rows.strip()))
        if ok and states[0] != states[1]:
            reasons.append("reapply-not-noop: the second apply changed the schema or a row outside dwit_backup")
        if ok:
            step("verify", read(os.path.join(pkg, "verify.sql")))
        if ok and plan:
            if step("restore-auto", plan["restore"], single=True)[0]:
                for (schema, table), (cols, was) in before.items():
                    if table_print(engine, autobackup.qualified(schema, table), cols) != was:
                        reasons.append("auto-restore-mismatch: restore-auto.sql does not bring %s.%s back to its rows before apply" % (schema, table))
        rc, out = engine.psql("select kind || ': ' || object from ensayo.log order by at, object")
        if rc == 0:
            for line in sorted(set(l for l in out.splitlines() if l.strip())):
                reasons.append("ensayo-%s: %s" % (line.split(":", 1)[0], line.split(":", 1)[1].strip()) if line.split(":", 1)[0] in ("drop", "truncate") else "ensayo: %s" % line)
        return {"mode": "dynamic", "reasons": reasons}
    finally:
        engine.stop()
