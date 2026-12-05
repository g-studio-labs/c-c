"""Backups the runner takes itself, so a package cannot lose rows by forgetting its own.

For every table apply.sql updates, deletes from, merges into, alters, renames or upserts into (read on the parse tree,
bodies of DO blocks and functions included), the runner copies the whole table into dwit_backup.auto_<stamp>_<table>
in the same transaction as the first apply (and again, under the stamp's "_r2" names, in the re-apply's), before the package's first statement. restore-auto.sql, built from the
same list, puts those rows back and first keeps the rows it replaces in another dwit_backup table: nothing is ever
overwritten without a copy.

Tables a foreign key with ON DELETE/UPDATE CASCADE, SET NULL or SET DEFAULT ties to those (at any depth) lose or
change rows too without being named in apply.sql. The backup finds them in pg_constraint, in the same transaction,
copies each into dwit_backup.auto_<stamp>_c_<hash> and lists it in dwit_backup.auto_<stamp>__cascade; restore-auto
puts the named tables back first and those children after them, nearest first, so a cascade fired by the restore is
undone too.

The ensayo proves both on the disposable Postgres: the backup holds the rows the table had before apply (not the ones
after), and running restore-auto.sql returns the table to them. A copy bigger than MAX_BYTES is refused before anything
runs. Row backups say nothing about schema changes: those come back with the package's own restore.sql.
"""
import hashlib
import os
import re

import pglast
from pglast import ast
from pglast.enums import ObjectType

import sqlcheck

MAX_BYTES = int(os.environ.get("PROD_APPLY_BACKUP_MAX_BYTES", 256 * 1024 * 1024))
DEFAULT_SCHEMA = "public"
ROW_CHANGING_RENAMES = {ObjectType.OBJECT_TABLE, ObjectType.OBJECT_COLUMN}
STAMP = re.compile(r"\d{14}")
REAPPLY_SUFFIX = "_r2"  # dwit_backup.auto_<stamp>_r2_<table>: the second run's own copy, never the first's


def ident(name):
    return '"%s"' % name.replace('"', '""')


def literal(text):
    return "'%s'" % text.replace("'", "''")


def qualified(schema, table):
    return "%s.%s" % (ident(schema), ident(table))


def touched_tables(sql):
    """Tables outside dwit_backup whose existing rows apply.sql can change, as a sorted list of (schema, table)."""
    top = [r.stmt for r in pglast.parse_sql(sql)]
    every, _ = sqlcheck.expand(top)
    found = set()
    for stmt in every:
        rels = []
        if isinstance(stmt, (ast.UpdateStmt, ast.DeleteStmt)):
            rels = [stmt.relation]
        elif isinstance(stmt, ast.MergeStmt):
            rels = [stmt.relation]
        elif isinstance(stmt, ast.InsertStmt) and stmt.onConflictClause is not None:
            rels = [stmt.relation]
        elif isinstance(stmt, ast.AlterTableStmt) and stmt.objtype == ObjectType.OBJECT_TABLE:
            rels = [stmt.relation]
        elif isinstance(stmt, ast.RenameStmt) and stmt.renameType in ROW_CHANGING_RENAMES:
            rels = [stmt.relation]
        elif isinstance(stmt, ast.TruncateStmt):
            rels = list(stmt.relations)
        for rel in rels:
            if rel is not None and not sqlcheck.in_backup(rel):
                found.add((rel.schemaname or DEFAULT_SCHEMA, rel.relname))
    return sorted(found)


def relations(sql):
    """(written, read, created): the tables outside dwit_backup whose rows any statement writes (a plain INSERT, a CTE or DO body
    included), and every other relation outside dwit_backup it names, as sorted lists of (schema, table)."""
    every, _ = sqlcheck.expand([r.stmt for r in pglast.parse_sql(sql)])
    written, named, created = [], [], []
    for stmt in every:
        if isinstance(stmt, ast.CreateStmt):
            created.append(stmt.relation)
        elif isinstance(stmt, ast.CreateTableAsStmt):
            created.append(stmt.into.rel)
        elif isinstance(stmt, ast.SelectStmt) and stmt.intoClause is not None:
            created.append(stmt.intoClause.rel)
        if isinstance(stmt, sqlcheck.DML + (ast.AlterTableStmt,)) and stmt.relation is not None:
            written.append(stmt.relation)
        elif isinstance(stmt, ast.TruncateStmt):
            written.extend(stmt.relations)
        named.extend(n for n in sqlcheck.walk(stmt) if isinstance(n, ast.RangeVar))
    keys = lambda rels: {(r.schemaname or DEFAULT_SCHEMA, r.relname) for r in rels if not sqlcheck.in_backup(r)}
    w = keys(written)
    return sorted(w), sorted(keys(named) - w), sorted(keys(created))


def backup_name(stamp, schema, table):
    digest = hashlib.md5(("%s.%s" % (schema, table)).encode()).hexdigest()[:8]
    return "auto_%s_%s_%s" % (stamp, re.sub(r"[^a-z0-9]", "_", table.lower())[:24], digest)


def roots_sql(tables):
    names = ", ".join(literal(qualified(s, t)) for s, t in tables) or "null"
    return "array(select to_regclass(x)::oid from unnest(array[%s]::text[]) as x where to_regclass(x) is not null)" % names


# Tables a foreign key with a cascading action ties to the roots, at any depth, with the depth they are first reached.
CHILDREN = """with recursive kids(rel, depth) as (
    select c.conrelid, 1 from pg_constraint c
     where c.contype = 'f' and c.confrelid = any(%(roots)s)
       and (c.confdeltype in ('c', 'n', 'd') or c.confupdtype in ('c', 'n', 'd'))
    union
    select c.conrelid, k.depth + 1 from pg_constraint c join kids k on c.confrelid = k.rel
     where c.contype = 'f' and k.depth < 16
       and (c.confdeltype in ('c', 'n', 'd') or c.confupdtype in ('c', 'n', 'd'))
  )
  select n.nspname as schema_name, cl.relname as table_name, min(k.depth) as depth
    from kids k join pg_class cl on cl.oid = k.rel join pg_namespace n on n.oid = cl.relnamespace
   where k.rel <> all(%(roots)s) and n.nspname <> '%(backup)s'
   group by n.nspname, cl.relname"""


def cascade_list(stamp):
    return "%s.%s" % (sqlcheck.BACKUP_SCHEMA, ident("auto_%s__cascade" % stamp))


# What the copy cannot carry faithfully, or code it cannot read, is refused in apply's own transaction before anything
# changes (fail closed). Each refusal names its class and the object, so the change can go another way:
#   missing-table      DML on a table that does not exist when the backup is taken and that apply.sql does not create
#                      (it got there under another name: a renamed schema, say, whose rows the copy cannot see)
#   not-a-table        DML on a view, materialized view or foreign table (the copy would hold the wrong columns)
#   inheritance-parent DML on a table with inheritance children (the copy folds their rows into the parent)
#   rule               a rule on a written table (it turns the change into others)
#   user-trigger       any trigger on a written table or a cascade child but the ensayo's own instruments
#   user-function      a function outside pg_catalog and extensions that a written table (default, check, index, domain,
#                      forced policy) or a relation apply.sql reads (a view, also through other views) runs
#   user-operator      an operator outside pg_catalog and extensions anywhere in the database
#   user-cast          a cast with a function outside pg_catalog and extensions anywhere in the database
# The one exception, audited (command-and-control-637): a BEFORE ROW trigger whose function is plpgsql, not security
# definer, without settings of its own (a search_path could turn now() into a user function), named and bodied exactly
# as in AUDITED_TRIGGERS below, on a trigger without WHEN (it runs any function) or arguments. Anything else is refused.
# Known limit: function defaults that call user functions are refused until they are audited too.
# Audited trigger functions: schema.name:md5 of the body, lowercased, whitespace collapsed, trimmed of spaces and ';'.
# Only the plain «stamp updated_at» bodies, which read and write nothing but NEW. Adding one means reading its body.
# prosrc is a catalog column, so its collation is C: \s and lower() see ASCII only, whatever the database locale.
STAMP_NAMES = ("set_updated_at", "touch_updated_at", "handle_updated_at", "update_updated_at_column", "trigger_set_updated_at")
STAMP_BODIES = ("begin new.updated_at = now(); return new; end", "begin new.updated_at := now(); return new; end",
                "begin new.updated_at = current_timestamp; return new; end", "begin new.updated_at := current_timestamp; return new; end")
AUDITED_TRIGGERS = sorted("public.%s:%s" % (n, hashlib.md5(b.encode()).hexdigest()) for n in STAMP_NAMES for b in STAMP_BODIES)
GUARD = r"""do $auto$
declare r record; writes oid[]; reads oid[];
begin
  for r in select c.oid::regclass as x, c.relkind from unnest(%(written)s) as x join pg_class c on c.oid = to_regclass(x)
           where c.relkind not in ('r', 'p') loop
    raise exception 'auto-backup refused: not-a-table %% (a %%); change its base table by name', r.x,
      case r.relkind when 'v' then 'view' when 'm' then 'materialized view' when 'f' then 'foreign table' else 'relation of kind ' || r.relkind::text end;
  end loop;
  for r in select x from unnest(%(written)s) as x where to_regclass(x) is null and x <> all(%(created)s) loop
    raise exception 'auto-backup refused: missing-table %%; apply.sql changes it but it does not exist before, nor does apply.sql create it', r.x;
  end loop;
  writes := array(select to_regclass(x)::oid from unnest(%(written)s) as x where to_regclass(x) is not null)
            || array(select format('%%I.%%I', k.schema_name, k.table_name)::regclass::oid from (%(children)s) k);
  with recursive v(oid) as (
      select to_regclass(x)::oid from unnest(%(read)s) as x where to_regclass(x) is not null
      union
      select d.refobjid from pg_depend d join pg_rewrite rw on d.classid = 'pg_rewrite'::regclass and rw.oid = d.objid
        join v on rw.ev_class = v.oid
       where d.refclassid = 'pg_class'::regclass and d.refobjid <> v.oid)
  select array_agg(oid) into reads from v;
  reads := coalesce(reads, '{}');
  for r in select i.inhparent::regclass as tbl from pg_inherits i join pg_class c on c.oid = i.inhparent
            where i.inhparent = any(writes) and c.relkind = 'r' loop
    raise exception 'auto-backup refused: inheritance-parent %%; the copy would fold its children''s rows into it', r.tbl;
  end loop;
  for r in select ru.rulename, ru.ev_class::regclass as tbl from pg_rewrite ru where ru.ev_class = any(writes) and ru.rulename <> '_RETURN' loop
    raise exception 'auto-backup refused: rule %%.%%; it turns the change into others the runner backup cannot follow', r.tbl, r.rulename;
  end loop;
  for r in select t.tgname, t.tgrelid::regclass as tbl, t.tgfoid::regprocedure as fn from pg_trigger t
            where t.tgrelid = any(writes) and not t.tgisinternal and t.tgenabled <> 'D' and t.tgfoid <> all(%(instruments)s)
              and not (t.tgtype & 3 = 3 and t.tgqual is null and t.tgnargs = 0 and exists (select 1 from pg_proc p join pg_language l on l.oid = p.prolang
                         where p.oid = t.tgfoid and l.lanname = 'plpgsql' and not p.prosecdef and p.proconfig is null
                           and p.pronamespace::regnamespace::text || '.' || p.proname || ':' ||
                               md5(btrim(regexp_replace(lower(p.prosrc), '\s+', ' ', 'g'), ' ;')) = any(%(audited)s))) loop
    raise exception 'auto-backup refused: user-trigger %%.%% (%%); the runner backup cannot follow what it runs', r.tbl, r.tgname, r.fn;
  end loop;
  for r in select distinct p.oid::regprocedure as fn, rel.oid::regclass as tbl from pg_depend d
             join pg_proc p on p.oid = d.refobjid
             join lateral (
               select ad.adrelid from pg_attrdef ad where d.classid = 'pg_attrdef'::regclass and ad.oid = d.objid
               union all select co.conrelid from pg_constraint co where d.classid = 'pg_constraint'::regclass and co.oid = d.objid and co.conrelid <> 0
               union all select a.attrelid from pg_constraint co join pg_attribute a on a.atttypid = co.contypid
                          where d.classid = 'pg_constraint'::regclass and co.oid = d.objid and co.contypid <> 0 and a.attnum > 0
               union all select i.indrelid from pg_index i where d.classid = 'pg_class'::regclass and i.indexrelid = d.objid
               union all select rw.ev_class from pg_rewrite rw where d.classid = 'pg_rewrite'::regclass and rw.oid = d.objid
               union all select po.polrelid from pg_policy po join pg_class pc on pc.oid = po.polrelid
                          where d.classid = 'pg_policy'::regclass and po.oid = d.objid and pc.relforcerowsecurity
             ) rel(oid) on true
            where d.refclassid = 'pg_proc'::regclass and rel.oid = any(writes || reads) and p.oid >= 16384
              and p.pronamespace::regnamespace::text || '.' || p.proname <> all(%(trusted)s)
              and not exists (select 1 from pg_depend e where e.classid = 'pg_proc'::regclass and e.objid = p.oid and e.deptype = 'e') loop
    raise exception 'auto-backup refused: user-function %% runs on %%; the runner backup cannot follow it', r.fn, r.tbl;
  end loop;
  for r in select o.oid::regoperator as op from pg_operator o
            where o.oid >= 16384 and not exists (select 1 from pg_depend e where e.classid = 'pg_operator'::regclass and e.objid = o.oid and e.deptype = 'e') loop
    raise exception 'auto-backup refused: user-operator %%; any expression may run it', r.op;
  end loop;
  for r in select c.castsource::regtype as s, c.casttarget::regtype as t from pg_cast c
            where c.oid >= 16384 and c.castfunc <> 0
              and not exists (select 1 from pg_depend e where e.classid = 'pg_cast'::regclass and e.objid = c.oid and e.deptype = 'e') loop
    raise exception 'auto-backup refused: user-cast %% as %%; any expression may run it', r.s, r.t;
  end loop;
end $auto$;"""



def skip_sql(instruments):
    return "array[%s]::oid[]" % ", ".join("%d" % int(oid) for oid in instruments)


# For the ensayo only: the same backup, with the oids of its own instrument trigger functions (which exist only in its
# throwaway database, in a schema the package cannot use) left out of the trigger check.
def with_instruments(backup, instruments):
    return backup.replace("<> all(%s)" % skip_sql(()), "<> all(%s)" % skip_sql(instruments), 1)


def names_array(pairs):
    return "array[%s]::text[]" % ", ".join(literal(qualified(s, t)) for s, t in pairs)


def guard_sql(tables, written=None, read=(), created=()):
    """written: every table apply.sql changes rows of, a plain INSERT's too (its triggers fire); read: every other
    relation it names."""
    written = sorted(set(tables) | set(written or ()))
    return GUARD % dict(written=names_array(written), read=names_array(read), created=names_array(created), instruments=skip_sql(()), audited="array[%s]::text[]" % ", ".join(literal(a) for a in AUDITED_TRIGGERS),
                        trusted="array[%s]::text[]" % ", ".join(literal(w) for w in sorted(sqlcheck.SUPABASE_READ_ONLY)),
                        children=CHILDREN % dict(roots=roots_sql(tables), backup=sqlcheck.BACKUP_SCHEMA))


def backup_sql(tables, stamp, written=None, read=(), created=()):
    out = ["create schema if not exists %s;" % sqlcheck.BACKUP_SCHEMA, guard_sql(tables, written, read, created)]
    for schema, table in tables:
        name = backup_name(stamp, schema, table)
        out.append(
            "do $auto$ begin if to_regclass(%s) is not null then create table %s.%s as select * from %s; end if; end $auto$;"
            % (literal(qualified(schema, table)), sqlcheck.BACKUP_SCHEMA, ident(name), qualified(schema, table)))
    out.append("""do $auto$
declare r record; saved text;
begin
  create table %(list)s (schema_name text, table_name text, depth int, backup text);
  for r in %(children)s loop
    saved := 'auto_%(stamp)s_c_' || substr(md5(r.schema_name || '.' || r.table_name), 1, 8);
    execute format('create table %(backup)s.%%I as select * from %%I.%%I', saved, r.schema_name, r.table_name);
    insert into %(list)s values (r.schema_name, r.table_name, r.depth, saved);
  end loop;
end $auto$;""" % dict(list=cascade_list(stamp), children=CHILDREN % dict(roots=roots_sql(tables), backup=sqlcheck.BACKUP_SCHEMA),
                      stamp=stamp, backup=sqlcheck.BACKUP_SCHEMA))
    return "\n".join(out) + "\n"


def size_sql(tables):
    return ("select coalesce(sum(pg_total_relation_size(c)), 0)::bigint as bytes from ("
            "select unnest(%(roots)s)::regclass as c union "
            "select format('%%I.%%I', schema_name, table_name)::regclass from (%(children)s) k) s;\n"
            % dict(roots=roots_sql(tables), children=CHILDREN % dict(roots=roots_sql(tables), backup=sqlcheck.BACKUP_SCHEMA)))


# Every (live, saved) pair of the restore: the named tables first, then the cascade children nearest first.
PAIRS = """select live, saved from (
  select 0 as depth, live, saved, ord from unnest(%(named)s) with ordinality as t(live, saved, ord)
  union all
  select depth, format('%%I.%%I', schema_name, table_name), format('%(backup)s.%%I', backup), 0 from %(list)s
   where to_regclass(%(list_lit)s) is not null
) p where to_regclass(saved) is not null order by depth, ord"""


def restore_sql(tables, stamp):
    """Puts each table back as the automatic backup has it: the named tables, then the children a cascade reached.
    Columns come from the backup, so a column added since stays null. Every table being replaced is copied to
    dwit_backup before any of them is touched (a cascade from a parent must not lose a child's current rows)."""
    lives = ", ".join(literal(qualified(s, t)) for s, t in tables)
    saveds = ", ".join(literal("%s.%s" % (sqlcheck.BACKUP_SCHEMA, ident(backup_name(stamp, s, t)))) for s, t in tables)
    named = "array[%s]::text[], array[%s]::text[]" % (lives, saveds)
    pairs = PAIRS % dict(named=named, backup=sqlcheck.BACKUP_SCHEMA, list=cascade_list(stamp), list_lit=literal(cascade_list(stamp)))
    # The cascade list may not exist (a backup taken before it was kept): the query reads it only through EXECUTE.
    return """create schema if not exists %(backup)s;
do $auto$
declare r record; cols text; keep text; pairs text; lives text[] := '{}'; saveds text[] := '{}';
begin
  pairs := case when to_regclass(%(list_lit)s) is null then %(named_only)s else %(pairs_lit)s end;
  for r in execute pairs loop
    if to_regclass(r.live) is null then
      raise exception 'cannot restore %%: the table is gone', r.live;
    end if;
    keep := 'auto_restore_' || to_char(clock_timestamp(), 'YYYYMMDDHH24MISSUS') || '_' || substr(md5(r.saved), 1, 8);
    execute format('create table %(backup)s.%%I as select * from %%s', keep, r.live);
  end loop;
  for r in execute pairs loop
    lives := lives || r.live::text;
    saveds := saveds || r.saved::text;
  end loop;
  -- Children first, so a key that only cascades on update does not block emptying its parent.
  for i in reverse coalesce(array_length(lives, 1), 0) .. 1 loop
    execute 'delete from ' || lives[i];
  end loop;
  for i in 1 .. coalesce(array_length(lives, 1), 0) loop
    select string_agg(format('%%I', attname), ', ' order by attnum) into cols from pg_attribute
     where attrelid = saveds[i]::regclass and attnum > 0 and not attisdropped;
    execute format('insert into %%s (%%s) overriding system value select %%s from %%s', lives[i], cols, cols, saveds[i]);
  end loop;
end $auto$;
""" % dict(backup=sqlcheck.BACKUP_SCHEMA, list_lit=literal(cascade_list(stamp)), pairs_lit=literal(pairs),
           named_only=literal("select live, saved from unnest(%s) with ordinality as t(live, saved, ord) where to_regclass(saved) is not null order by ord" % named))


def second_stamp(stamp):
    """The stamp of the second run's own backup: another 14 digits, so its dwit_backup tables never collide with the first's."""
    return "%014d" % (int(hashlib.sha256(("second-run-" + stamp).encode()).hexdigest(), 16) % 10 ** 14)


def plan(apply_sql, stamp):
    tables = touched_tables(apply_sql)
    written, read, created = relations(apply_sql)
    stamp2 = second_stamp(stamp)
    return {
        "stamp": stamp,
        "stamp2": stamp2,
        "tables": tables,
        "backup": backup_sql(tables, stamp, written, read, created),
        "backup2": backup_sql(tables, stamp2, written, read, created),
        # The re-apply is a change too: traffic between the two runs can alter rows apply.sql touches again.
        "backup2": backup_sql(tables, stamp + REAPPLY_SUFFIX, written, read, created),
        "restore": restore_sql(tables, stamp),
        "size": size_sql(tables),
    }


def manifest_plan(tables, stamp):
    """The same plan from a saved list of tables (restore-auto jobs): the apply.sql is gone by then."""
    tables = sorted((str(s), str(t)) for s, t in tables)
    return {"stamp": stamp, "tables": tables, "backup": backup_sql(tables, stamp), "restore": restore_sql(tables, stamp),
            "size": size_sql(tables)}
