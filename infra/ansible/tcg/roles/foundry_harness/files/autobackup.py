"""Backups the runner takes itself, so a package cannot lose rows by forgetting its own.

For every table apply.sql updates, deletes from, merges into, alters, renames or upserts into (read on the parse tree,
bodies of DO blocks and functions included), the runner copies the whole table into dwit_backup.auto_<stamp>_<table>
in the same transaction as the first apply, before the package's first statement. restore-auto.sql, built from the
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


# Words a trigger function may put before "(" that are not calls: plpgsql and SQL keywords, and type modifiers.
NOT_CALLS = frozenset("""
if elsif while for in exists and or not when then else return values case on using any all some filter over array
row numeric decimal varchar char character timestamp timestamptz time interval bit varbit float""".split())

# What the copy cannot carry faithfully is refused, in apply's own transaction and before anything changes: DML on a
# view (the copy would hold the view's columns, not the table's), a rule (it turns the change into others) and a
# trigger on a named table or a cascade child whose function may write elsewhere (it is not followed). A trigger may
# only compute on its own row: plpgsql or sql, no INSERT/UPDATE/DELETE/TRUNCATE/MERGE/EXECUTE/PERFORM/CALL/COPY, and
# no call but read-only built-ins.
GUARD = r"""do $auto$
declare r record; m text[]; src text; roots oid[] := %(roots)s; rels oid[];
begin
  for r in select x, c.relkind from unnest(%(named)s) as x join pg_class c on c.oid = to_regclass(x)
           where c.relkind not in ('r', 'p') loop
    raise exception 'auto-backup: %% is a %%, not a table; change its base table by name', r.x,
      case r.relkind when 'v' then 'view' when 'm' then 'materialized view' when 'f' then 'foreign table' else 'relation of kind ' || r.relkind::text end;
  end loop;
  rels := roots || array(select format('%%I.%%I', k.schema_name, k.table_name)::regclass::oid from (%(children)s) k);
  for r in select ru.rulename, ru.ev_class::regclass as tbl from pg_rewrite ru where ru.ev_class = any(rels) and ru.rulename <> '_RETURN' loop
    raise exception 'auto-backup: rule %% on %% turns the change into others the runner backup cannot follow', r.rulename, r.tbl;
  end loop;
  for r in select t.tgname, t.tgrelid::regclass as tbl, l.lanname, p.prosrc, p.oid::regprocedure as fn
             from pg_trigger t join pg_proc p on p.oid = t.tgfoid join pg_language l on l.oid = p.prolang
            where t.tgrelid = any(rels) and not t.tgisinternal and t.tgenabled <> 'D' and t.tgfoid <> all(%(instruments)s) loop
    src := lower(regexp_replace(regexp_replace(r.prosrc, $re$'([^']|'')*'$re$, ' ', 'g'), $re$--[^\n]*|/\*.*?\*/$re$, ' ', 'g'));
    if r.lanname not in ('plpgsql', 'sql') or src ~ $re$\m(insert|update|delete|truncate|merge|execute|perform|call|copy)\M$re$ then
      raise exception 'auto-backup: trigger %% on %% (%%) may change other tables, and the runner backup cannot follow it', r.tgname, r.tbl, r.fn;
    end if;
    for m in select regexp_matches(src, $re$([a-z_][a-z0-9_$]*(\.[a-z_][a-z0-9_$]*)?)\s*\($re$, 'g') loop
      if not regexp_replace(m[1], '^pg_catalog\.', '') = any(%(allowed)s) then
        raise exception 'auto-backup: trigger %% on %% (%%) calls %%(), which may change other tables', r.tgname, r.tbl, r.fn, m[1];
      end if;
    end loop;
  end loop;
end $auto$;"""


def skip_sql(instruments):
    return "array[%s]::oid[]" % ", ".join("%d" % int(oid) for oid in instruments)


# For the ensayo only: the same backup, with the oids of its own instrument trigger functions (which exist only in its
# throwaway database, in a schema the package cannot use) left out of the trigger check.
def with_instruments(backup, instruments):
    return backup.replace("<> all(%s)" % skip_sql(()), "<> all(%s)" % skip_sql(instruments), 1)


def guard_sql(tables):
    named = "array[%s]::text[]" % ", ".join(literal(qualified(s, t)) for s, t in tables)
    allowed = "array[%s]::text[]" % ", ".join(literal(w) for w in sorted(sqlcheck.READ_ONLY_FUNCTIONS | sqlcheck.SUPABASE_READ_ONLY | NOT_CALLS))
    return GUARD % dict(roots=roots_sql(tables), named=named, allowed=allowed, instruments=skip_sql(()),
                        children=CHILDREN % dict(roots=roots_sql(tables), backup=sqlcheck.BACKUP_SCHEMA))


def backup_sql(tables, stamp):
    out = ["create schema if not exists %s;" % sqlcheck.BACKUP_SCHEMA, guard_sql(tables)]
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


def plan(apply_sql, stamp):
    tables = touched_tables(apply_sql)
    return {
        "stamp": stamp,
        "tables": tables,
        "backup": backup_sql(tables, stamp),
        "restore": restore_sql(tables, stamp),
        "size": size_sql(tables),
    }


def manifest_plan(tables, stamp):
    """The same plan from a saved list of tables (restore-auto jobs): the apply.sql is gone by then."""
    tables = sorted((str(s), str(t)) for s, t in tables)
    return {"stamp": stamp, "tables": tables, "backup": backup_sql(tables, stamp), "restore": restore_sql(tables, stamp),
            "size": size_sql(tables)}
