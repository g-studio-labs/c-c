"""Backups the runner takes itself, so a package cannot lose rows by forgetting its own.

For every table apply.sql updates, deletes from, merges into, alters, renames or upserts into (read on the parse tree,
bodies of DO blocks and functions included), the runner copies the whole table into dwit_backup.auto_<stamp>_<table>
in the same transaction as the first apply, before the package's first statement. restore-auto.sql, built from the
same list, puts those rows back and first keeps the rows it replaces in another dwit_backup table: nothing is ever
overwritten without a copy.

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


def backup_sql(tables, stamp):
    out = ["create schema if not exists %s;" % sqlcheck.BACKUP_SCHEMA]
    for schema, table in tables:
        name = backup_name(stamp, schema, table)
        out.append(
            "do $auto$ begin if to_regclass(%s) is not null then create table %s.%s as select * from %s; end if; end $auto$;"
            % (literal(qualified(schema, table)), sqlcheck.BACKUP_SCHEMA, ident(name), qualified(schema, table)))
    return "\n".join(out) + "\n"


def size_sql(tables):
    names = ", ".join(literal(qualified(s, t)) for s, t in tables) or "null"
    return ("select coalesce(sum(pg_total_relation_size(c)), 0)::bigint as bytes from "
            "(select to_regclass(x) as c from unnest(array[%s]::text[]) as x) s;\n" % names)


def restore_sql(tables, stamp):
    """Puts each table back as the automatic backup has it. Columns come from the backup, so a column added since stays
    null; the rows being replaced are copied to dwit_backup first."""
    out = ["create schema if not exists %s;" % sqlcheck.BACKUP_SCHEMA]
    for schema, table in tables:
        name = backup_name(stamp, schema, table)
        live, saved = qualified(schema, table), "%s.%s" % (sqlcheck.BACKUP_SCHEMA, ident(name))
        out.append("""do $auto$
declare cols text; keep text;
begin
  if to_regclass(%(saved_lit)s) is null then
    return;
  end if;
  if to_regclass(%(live_lit)s) is null then
    raise exception 'cannot restore %%: the table is gone', %(live_lit)s;
  end if;
  keep := format('%%I', 'auto_restore_' || to_char(clock_timestamp(), 'YYYYMMDDHH24MISSUS') || '_' || %(digest)s);
  execute format('create table %(schema)s.%%s as select * from %%s', keep, %(live_lit)s);
  select string_agg(format('%%I', attname), ', ' order by attnum) into cols from pg_attribute
   where attrelid = %(saved_lit)s::regclass and attnum > 0 and not attisdropped;
  execute 'delete from ' || %(live_lit)s;
  execute format('insert into %%s (%%s) overriding system value select %%s from %%s', %(live_lit)s, cols, cols, %(saved_lit)s);
end $auto$;""" % dict(saved_lit=literal(saved), live_lit=literal(live), schema=sqlcheck.BACKUP_SCHEMA,
                      digest=literal(hashlib.md5(name.encode()).hexdigest()[:8])))
    return "\n".join(out) + "\n"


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
