"""The ensayo (rehearsal) of an sql package, on a disposable Postgres that never sees production.

With the package's migrations (supabase/migrations, or job["migrations"]) it builds the schema from scratch, installs
a sql_drop event trigger and a statement-level TRUNCATE trigger on every table, then runs dry-run.sql, apply.sql
twice and verify.sql, and refuses when anything outside dwit_backup is dropped (a table, a schema or a column) or
truncated, when any of them errors, or when the second apply changes the schema or a row. Without migrations there
is nothing to rehearse on: the static check is all there is and the answer says «static-only».

Isolation: the package's SQL is code from a session. It runs as `postgres`, a role that is not a superuser (as on
Supabase), so COPY ... PROGRAM and server files are out of reach; only the instruments run as the engine's own
superuser, and the superuser never reads a package's tables (a cast, a policy or an index expression there would run the
package's code with its rights): the fingerprints are read as the package's own role. The server listens on a unix socket in a 0700 directory, never on TCP, and it and every client start with
an environment of PATH and locale only. On a host the ensayo runs in its own service (`--serve` on a socket,
DynamicUser, PrivateNetwork, no credentials file); the apply user only sends the package and reads the verdict.

Engines: `local` runs the PostgreSQL binaries as the calling user in a private directory; `docker` runs the same
steps in a throwaway container without a network.
"""
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

# The units run `python -I`, which leaves the script's own directory (root-owned) off sys.path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import autobackup  # noqa: E402
import sqlcheck  # noqa: E402

TIMEOUT = 600
ADMIN = "ensayo_admin"
OWNER = "postgres"
DATABASE = "app"
MAX_INPUT = 64 * 1024 * 1024
OWNER_ROLE = """
create role postgres login nosuperuser nocreatedb nocreaterole noreplication nobypassrls;
create database app owner postgres;
"""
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
grant usage, create on schema auth, extensions to postgres;
alter schema dwit_backup owner to postgres;
"""
INSTRUMENT = """
create schema ensayo;
create table ensayo.log (at timestamptz default now(), kind text, object text);
create function ensayo.on_drop() returns event_trigger language plpgsql security definer set search_path = pg_catalog, pg_temp as $$
declare r record;
begin
  for r in select * from pg_catalog.pg_event_trigger_dropped_objects() loop
    if r.object_type operator(pg_catalog.=) any (array['table', 'foreign table', 'schema', 'table column']::text[])
       and coalesce(r.schema_name, '') operator(pg_catalog.<>) 'dwit_backup'::text
       and r.object_identity operator(pg_catalog.<>) 'dwit_backup'::text
       and not r.is_temporary then
      insert into ensayo.log (kind, object) values ('drop', pg_catalog.concat_ws(' ', r.object_type, r.object_identity));
    end if;
    if r.object_type operator(pg_catalog.=) 'trigger'::text and r.object_identity operator(pg_catalog.~~) 'ensayo\\_truncate on %'::text then
      insert into ensayo.log (kind, object) values ('truncate-trigger-dropped', r.object_identity);
    end if;
  end loop;
end $$;
create event trigger ensayo_drop on sql_drop execute function ensayo.on_drop();
create function ensayo.on_truncate() returns trigger language plpgsql security definer set search_path = pg_catalog, pg_temp as $$
begin
  insert into ensayo.log (kind, object) values ('truncate', pg_catalog.concat_ws('.', tg_table_schema, tg_table_name));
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
INSTRUMENT_OIDS = "select oid from pg_catalog.pg_proc where oid operator(pg_catalog.=) 'ensayo.on_truncate()'::pg_catalog.regprocedure"
# The fingerprints read the package's tables, and reading runs package code: a cast on the row type, an immutable
# function in an index expression or a check constraint (the planner folds it), a policy. So they run as the package's
# own role and never as the superuser, under settings the package cannot move: row security off (a policy that would
# filter the read is an error, not a smaller answer), no index scans (an index is not the data), and a fixed search_path.
# Every column is named from the catalog and the row is the anonymous record of that list, so the text is what each
# column's own output function gives. Generated columns are left out (derived from the others).
READ = "set search_path = pg_catalog, pg_temp; set row_security = off; set extra_float_digits = 1; set enable_indexscan = off; set enable_indexonlyscan = off; set enable_bitmapscan = off;\n"
LOG = """select kind || ': ' || object from ensayo.log
union all select 'truncate-trigger-disabled: ' || t.tgrelid::pg_catalog.regclass::pg_catalog.text from pg_catalog.pg_trigger t
 where t.tgname operator(pg_catalog.=) 'ensayo_truncate'::name and t.tgenabled operator(pg_catalog.<>) 'O'::"char"
"""
ROWS = READ + """select coalesce(string_agg(t, '|' order by t), '') from (
  select n.nspname || '.' || c.relname || ':' ||
         (xpath('/row/c/text()', query_to_xml(format('select md5(coalesce(string_agg(r::text, %L order by r::text), %L)) as c from (select %s from %I.%I) r', ',', '',
            (select coalesce(string_agg(format('%I', a.attname), ', ' order by a.attnum), '') from pg_attribute a
              where a.attrelid = c.oid and a.attnum > 0 and not a.attisdropped and a.attgenerated = ''), n.nspname, c.relname), false, true, '')))[1]::text as t
  from pg_class c join pg_namespace n on n.oid = c.relnamespace
  where c.relkind in ('r', 'p') and n.nspname not in ('pg_catalog', 'information_schema', 'dwit_backup', 'ensayo')
) s
"""


# The column list comes from the catalog, read as the superuser, only for a plain or partitioned table.
COLUMNS = """select coalesce(string_agg(format('%%I', attname), ', ' order by attnum), '') from pg_attribute a
 join pg_class c on c.oid = a.attrelid and c.relkind in ('r', 'p')
 where a.attrelid = to_regclass(%s) and attnum > 0 and not attisdropped and attgenerated = ''"""
PRINT = READ + "select md5(coalesce(string_agg(r::text, ',' order by r::text), '')) from (select %s from %s) r"


class EnsayoError(Exception):
    pass


def stable(dump):
    """pg_dump writes a random \\restrict token on every run."""
    return "\n".join(l for l in dump.splitlines() if not l.startswith(("\\restrict", "\\unrestrict")))


def clean_env():
    """What the server and its clients inherit: nothing of the caller's (an apply user's credentials least of all)."""
    return {"PATH": os.environ.get("PATH") or "/usr/bin:/bin", "LC_ALL": "C", "LANG": "C"}


def options(admin):
    """The superuser's search_path is pinned at connect time, above any the package set on the database or its role, so
    no function or operator the package created can stand in for a catalog one in what the instruments run."""
    pinned = " -c search_path=pg_catalog,pg_temp"
    return "-c client_min_messages=warning" + (pinned if admin else "")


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
        # A unix socket path holds at most 107 bytes, so the socket may live in a shorter private directory.
        self.socket_dir = tempfile.mkdtemp(prefix="pgs-", dir=os.environ.get("SESSION_ENSAYO_SOCKET_DIR") or base)
        if len(self.socket_dir) > 80:
            shutil.rmtree(self.socket_dir, ignore_errors=True)
            shutil.rmtree(self.dir, ignore_errors=True)
            raise EnsayoError("the socket directory %s is too long for a unix socket: set SESSION_ENSAYO_SOCKET_DIR" % self.socket_dir)
        self.port = 5432
        self.database = "postgres"
        self.started = False

    def tool(self, name):
        return find_bin(name, self.bin_dir)

    def cmd(self, name, *args, admin=False):
        return [self.tool(name), "-h", self.socket_dir, "-p", str(self.port), "-U", ADMIN if admin else OWNER, "-d", self.database, *args]

    def start(self):
        data = os.path.join(self.dir, "data")
        res = self.run([self.tool("initdb"), "-D", data, "-U", ADMIN, "-A", "trust", "-E", "UTF8", "--locale=C", "--no-sync"],
                       capture_output=True, text=True, timeout=TIMEOUT, env=clean_env())
        if res.returncode != 0:
            raise EnsayoError("initdb failed: %s" % res.stderr.strip()[-300:])
        opts = "-c listen_addresses='' -p %d -c fsync=off -c unix_socket_directories=%s -c unix_socket_permissions=0700" % (self.port, self.socket_dir)
        res = self.run([self.tool("pg_ctl"), "-D", data, "-o", opts, "-w", "-l", os.path.join(self.dir, "log"), "start"],
                       capture_output=True, text=True, timeout=TIMEOUT, env=clean_env())
        if res.returncode != 0:
            raise EnsayoError("pg_ctl start failed: %s" % res.stderr.strip()[-300:])
        self.started = True
        rc, out = self.psql(OWNER_ROLE, admin=True)
        if rc != 0:
            raise EnsayoError("the owner role could not be made: %s" % out.strip()[-300:])
        self.database = DATABASE

    def psql(self, sql, single_transaction=False, admin=False):
        args = ["-X", "-q", "-v", "ON_ERROR_STOP=1", "-tA", "-f", "-"] + (["--single-transaction"] if single_transaction else [])
        res = self.run(self.cmd("psql", *args, admin=admin), input=sql, capture_output=True, text=True, timeout=TIMEOUT,
                       env=dict(clean_env(), PGOPTIONS=options(admin)))
        return res.returncode, (res.stdout + res.stderr)

    def schema_dump(self):
        res = self.run(self.cmd("pg_dump", "--schema-only", "--no-owner", "--exclude-schema=dwit_backup", "--exclude-schema=ensayo"),
                       capture_output=True, text=True, timeout=TIMEOUT, env=clean_env())
        if res.returncode != 0:
            raise EnsayoError("pg_dump failed: %s" % res.stderr.strip()[-300:])
        return stable(res.stdout)

    def stop(self):
        if self.started:
            self.run([self.tool("pg_ctl"), "-D", os.path.join(self.dir, "data"), "-m", "immediate", "-w", "stop"], capture_output=True, text=True, timeout=120, env=clean_env())
        shutil.rmtree(self.dir, ignore_errors=True)
        shutil.rmtree(self.socket_dir, ignore_errors=True)


class DockerPostgres:
    IMAGE = "postgres:17-alpine"

    def __init__(self, base=None, run=subprocess.run):
        self.run, self.name = run, "ensayo-%d-%d" % (os.getpid(), int(time.time()))

    def start(self):
        res = self.run(["docker", "run", "-d", "--rm", "--network", "none", "--name", self.name, "-e", "POSTGRES_HOST_AUTH_METHOD=trust",
                        "-e", "POSTGRES_USER=" + ADMIN, "-e", "POSTGRES_DB=postgres", self.IMAGE], capture_output=True, text=True, timeout=TIMEOUT)
        if res.returncode != 0:
            raise EnsayoError("docker run failed: %s" % res.stderr.strip()[-300:])
        for _ in range(60):
            if self.run(["docker", "exec", self.name, "pg_isready", "-U", ADMIN, "-q"], capture_output=True, timeout=30).returncode == 0:
                rc, out = self.psql(OWNER_ROLE, admin=True, database="postgres")
                if rc != 0:
                    raise EnsayoError("the owner role could not be made: %s" % out.strip()[-300:])
                return
            time.sleep(1)
        raise EnsayoError("the container never became ready")

    def psql(self, sql, single_transaction=False, admin=False, database=DATABASE):
        args = ["-X", "-q", "-v", "ON_ERROR_STOP=1", "-tA", "-U", ADMIN if admin else OWNER, "-d", database, "-f", "-"] + (["--single-transaction"] if single_transaction else [])
        res = self.run(["docker", "exec", "-i", "-e", "PGOPTIONS=" + options(admin), self.name, "psql", *args], input=sql, capture_output=True, text=True, timeout=TIMEOUT)
        return res.returncode, (res.stdout + res.stderr)

    def schema_dump(self):
        res = self.run(["docker", "exec", self.name, "pg_dump", "-U", OWNER, "-d", DATABASE, "--schema-only", "--no-owner", "--exclude-schema=dwit_backup", "--exclude-schema=ensayo"], capture_output=True, text=True, timeout=TIMEOUT)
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
    if rc != 0:
        raise EnsayoError("a fingerprint of %s could not be read: %s" % (live, out.strip()[-120:]))
    return out.strip()


def table_exists(engine, live):
    rc, out = engine.psql("select to_regclass(%s) is not null" % autobackup.literal(live), admin=True)
    return rc == 0 and out.strip() == "t"


def before_prints(engine, plan):
    """{(schema, table): (columns, fingerprint)} of the tables the automatic backup will copy, as they are now."""
    found = {}
    for schema, table in plan["tables"]:
        live = autobackup.qualified(schema, table)
        rc, cols = engine.psql(COLUMNS % autobackup.literal(live), admin=True)
        if rc == 0 and cols.strip():
            found[(schema, table)] = (cols.strip(), table_print(engine, live, cols.strip()))
    return found


def rehearse(pkg, migrations, engine_factory=make_engine, base=None, plan=None, change="apply.sql"):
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

        def step(label, sql, single=False, admin=False):
            rc, out = engine.psql(sql, single, admin=admin)
            if rc != 0:
                reasons.append("ensayo-error: %s failed: %s" % (label, out.strip()[-300:]))
            return rc == 0, out

        ok, _ = step("the supabase shim", SHIM, admin=True)
        for name in files:
            if not ok:
                break
            ok, _ = step("migration %s" % name, read(os.path.join(migrations, name)))
        if not ok:
            return {"mode": "dynamic", "reasons": reasons}
        ok, _ = step("the instruments", INSTRUMENT, admin=True)
        if ok:
            ok, _ = step("dry-run", read(next(os.path.join(pkg, n) for n in ("dry-run.sql", "ensayo.sql") if os.path.isfile(os.path.join(pkg, n)))))
        apply_sql = read(os.path.join(pkg, change))
        instruments = engine.psql(INSTRUMENT_OIDS, admin=True)[1].split() if plan and ok else []
        before = before_prints(engine, plan) if plan and ok else {}
        states = []
        for n in (1, 2):
            if not ok:
                break
            backup = autobackup.with_instruments(plan["backup"], instruments) if plan and n == 1 else ""
            ok, _ = step("apply (run %d)" % n, (backup + "\n" + apply_sql) if backup else apply_sql, single=True)
            if ok and n == 1:
                for (schema, table), (cols, was) in before.items():
                    saved = "%s.%s" % (sqlcheck.BACKUP_SCHEMA, autobackup.ident(autobackup.backup_name(plan["stamp"], schema, table)))
                    if not table_exists(engine, saved) or table_print(engine, saved, cols) != was:
                        reasons.append("auto-backup-not-old-rows: the backup of %s.%s does not hold the rows it had before apply" % (schema, table))
            if ok:
                rc, rows = engine.psql(ROWS)
                if rc != 0:
                    reasons.append("ensayo-error: the row fingerprint could not be read: %s" % rows.strip()[-300:])
                    ok = False
                    break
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
        rc, out = engine.psql(LOG, admin=True)
        if rc != 0:
            reasons.append("ensayo-error: the log of drops and truncates could not be read: %s" % out.strip()[-120:])
        else:
            for line in sorted(set(l for l in out.splitlines() if l.strip())):
                reasons.append("ensayo-%s: %s" % (line.split(":", 1)[0], line.split(":", 1)[1].strip()) if line.split(":", 1)[0] in ("drop", "truncate") else "ensayo: %s" % line)
        return {"mode": "dynamic", "reasons": reasons}
    finally:
        engine.stop()


# The ensayo as a service. The apply user sends the package's files over a unix socket and reads the verdict; the
# ensayo runs in a unit of its own (no credentials file, no network), so nothing the package runs can reach the apply
# user's environment or files.
NAME = re.compile(r"^(?:[A-Za-z0-9_.-]+|migrations/[A-Za-z0-9_.-]+)$")
PACKAGE_FILES = ("dry-run.sql", "ensayo.sql", "apply.sql", "verify.sql")


def pack(pkg, migrations, plan, change="apply.sql"):
    """The service always rehearses its apply.sql: for a restore that is the package's restore.sql."""
    files = {}
    for name in PACKAGE_FILES:
        path = os.path.join(pkg, change if name == "apply.sql" else name)
        if os.path.isfile(path):
            files[name] = read(path)
    if migrations and os.path.isdir(migrations):
        for name in sorted(os.listdir(migrations)):
            if name.endswith(".sql") and os.path.isfile(os.path.join(migrations, name)):
                files["migrations/" + name] = read(os.path.join(migrations, name))
    return {"files": files, "plan": plan}


def unpack(request, base):
    pkg = tempfile.mkdtemp(prefix="pkg-", dir=base)
    os.mkdir(os.path.join(pkg, "migrations"))
    for name, text in request["files"].items():
        if not NAME.match(name) or ".." in name:
            raise EnsayoError("a file name the ensayo does not take: %r" % name)
        with open(os.path.join(pkg, name), "w", encoding="utf-8") as f:
            f.write(text)
    return pkg


def serve(stdin, stdout, base=None, rehearse_fn=None):
    raw = stdin.buffer.read(MAX_INPUT + 1) if hasattr(stdin, "buffer") else stdin.read(MAX_INPUT + 1)
    try:
        if len(raw) > MAX_INPUT:
            raise EnsayoError("the package is larger than %d bytes" % MAX_INPUT)
        request = json.loads(raw)
        base = base or tempfile.mkdtemp(prefix="ensayo-")
        pkg = unpack(request, base)
        try:
            result = (rehearse_fn or rehearse)(pkg, os.path.join(pkg, "migrations"), base=base, plan=request.get("plan"))
        finally:
            shutil.rmtree(pkg, ignore_errors=True)
    except (EnsayoError, ValueError, KeyError, TypeError, OSError) as err:
        result = {"error": "%s: %s" % (type(err).__name__, str(err)[:300])}
    stdout.write(json.dumps(result))
    stdout.flush()


def rehearse_via(socket_path, pkg, migrations, plan=None, change="apply.sql", timeout=TIMEOUT * 3):
    """The ensayo by its service. Same answer as rehearse(); an ensayo that cannot run raises EnsayoError."""
    payload = json.dumps(pack(pkg, migrations, plan, change)).encode()
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(timeout)
            s.connect(socket_path)
            s.sendall(payload)
            s.shutdown(socket.SHUT_WR)
            chunks = []
            while True:
                chunk = s.recv(65536)
                if not chunk:
                    break
                chunks.append(chunk)
        answer = json.loads(b"".join(chunks) or b"{}")
    except (OSError, ValueError) as err:
        raise EnsayoError("the ensayo service did not answer: %s" % err)
    if "error" in answer or "reasons" not in answer:
        raise EnsayoError(answer.get("error") or "the ensayo service gave no verdict")
    return answer


if __name__ == "__main__" and sys.argv[1:] == ["--serve"]:
    serve(sys.stdin, sys.stdout)
