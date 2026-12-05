"""Static check of an apply.sql with the real Postgres parser (pglast, libpg_query). No regex on SQL text.

The runner wraps the file in one transaction, so apply.sql carries none of its own. What it must not do, and what
it must have saved first, is decided on the parse tree: every statement, the data-changing statements nested in it
(WITH ... DELETE), the bodies of DO blocks and functions (BEGIN ATOMIC, plpgsql FOR loops, PERFORM, conditions):

  transaction-control    BEGIN, COMMIT, END, ROLLBACK, SAVEPOINT, RELEASE, PREPARE TRANSACTION
  drops-live-table       DROP TABLE / DROP SCHEMA / TRUNCATE of anything outside dwit_backup
  empties-live-table     DELETE without a WHERE (or WHERE true) on a table outside dwit_backup
  cascade                DROP ... CASCADE or DROP OWNED: what goes with it is not in the file
  moves-into-backup      ALTER ... SET SCHEMA dwit_backup of a live object (then dropping it looks like a backup)
  search-path            SET/RESET search_path, set_config('search_path', ...), ALTER ROLE/DATABASE ... SET search_path
  unqualified-name       a table changed, emptied, altered or dropped without its schema
  dynamic-sql            EXECUTE (or FOR ... IN EXECUTE, OPEN ... FOR EXECUTE, RETURN QUERY EXECUTE) inside a DO
                         block or function body: it cannot be checked
  no-row-backup          nothing is written into dwit_backup.*
  no-definition-backup   a function, view, policy or trigger is replaced or dropped and that very object's previous
                         definition is not saved into dwit_backup.* (pg_get_functiondef, pg_get_viewdef,
                         pg_get_triggerdef, a read of pg_policies)
  backup-after-change    a backup comes after the first statement that changes something
  opaque-call            a call to a function that is neither a read-only built-in nor defined in this file: what it
                         does cannot be read (cron, vault, storage, net, lo_unlink, an existing public.f() ...)
  opaque-language        a DO block or function in a language other than sql or plpgsql
  writes-backup          anything but adding to dwit_backup: update, delete, merge, upsert, truncate, drop, alter or
                         rename of what is there, or renaming a schema to or from dwit_backup
  drops-extension        DROP EXTENSION: its tables go with it
  session-setting        SET/RESET other than timeouts and memory (role, session authorization, replication role)
  disables-triggers      ALTER TABLE ... DISABLE TRIGGER/RULE or ENABLE REPLICA
  copy                   COPY
  rule                   CREATE RULE
  defines-operator       CREATE OPERATOR or CREATE CAST
  moves-and-changes      a table or schema renamed or moved (RENAME, SET SCHEMA) in a file that also changes rows
  parse-error            the file is not valid SQL

What the parser cannot see is refused, not guessed: views, rules and triggers on the tables a package changes are
checked by the runner backup in production, in the package's own transaction (autobackup.py).

The threat model is a well-meaning model's mistakes, not an adversary: the real barrier is the apply user and its
credentials, not this check.
"""
import re

import pglast
from pglast import ast
from pglast.enums import AlterTableType, DropBehavior, ObjectType, TransactionStmtKind, VariableSetKind
from pglast.stream import RawStream

BACKUP_SCHEMA = "dwit_backup"
DEFINITION_FUNCTIONS = {"function": "pg_get_functiondef", "view": "pg_get_viewdef", "trigger": "pg_get_triggerdef"}
POLICY_CATALOGS = {"pg_policies", "pg_policy"}
DML = (ast.InsertStmt, ast.UpdateStmt, ast.DeleteStmt, ast.MergeStmt)
# Statements that change no schema: a package made only of these may skip the dynamic ensayo.
NO_SCHEMA_CHANGE = DML + (ast.SelectStmt, ast.DoStmt)
DYNAMIC_PLPGSQL = ("PLpgSQL_stmt_dynexecute", "PLpgSQL_stmt_dynfors")
NAMED_DROPS = {ObjectType.OBJECT_TABLE, ObjectType.OBJECT_VIEW, ObjectType.OBJECT_MATVIEW, ObjectType.OBJECT_SEQUENCE,
               ObjectType.OBJECT_FOREIGN_TABLE, ObjectType.OBJECT_TYPE, ObjectType.OBJECT_DOMAIN}
# Built-ins that read and compute only; a call to anything else must be defined in the same file, where its body is read.
READ_ONLY_FUNCTIONS = frozenset("""
abs age array_agg array_append array_cat array_length array_position array_remove array_to_string avg bool_and bool_or
btrim ceil ceiling char_length coalesce concat concat_ws count current_date current_setting date_part date_trunc
dense_rank every exists extract first_value floor format format_type gen_random_uuid generate_series greatest
initcap jsonb_agg jsonb_array_elements jsonb_array_elements_text jsonb_array_length jsonb_build_array
jsonb_build_object jsonb_each jsonb_each_text jsonb_extract_path jsonb_extract_path_text jsonb_object_agg
jsonb_object_keys jsonb_set jsonb_strip_nulls jsonb_typeof json_agg json_build_array json_build_object lag last_value
lead least left length localtimestamp lower lpad ltrim make_date make_interval make_timestamp max md5 min mod now
nextval currval nullif num_nulls num_nonnulls percentile_cont percentile_disc pg_get_constraintdef
pg_get_functiondef pg_get_indexdef pg_get_ruledef pg_get_triggerdef pg_get_viewdef pg_notify pg_relation_size
pg_total_relation_size position power quote_ident quote_literal quote_nullable random rank regexp_match
regexp_matches regexp_replace regexp_split_to_array regexp_split_to_table repeat replace reverse right round
row_number row_to_json rpad rtrim sign split_part sqrt starts_with statement_timestamp string_agg string_to_array
strpos substr substring sum timezone to_char to_date to_json to_jsonb to_number to_regclass to_regproc
to_regprocedure to_regtype to_timestamp translate trim trunc unnest upper uuid_generate_v4 clock_timestamp
transaction_timestamp
""".split())
SUPABASE_READ_ONLY = frozenset({"auth.uid", "auth.role", "auth.jwt", "auth.email"})
# Statements that only store an expression for later (a policy, a view, a default): their calls do not run now.
STORES_EXPRESSIONS = (ast.CreatePolicyStmt, ast.AlterPolicyStmt, ast.ViewStmt, ast.CreateStmt, ast.IndexStmt,
                      ast.CreateTrigStmt, ast.CreateFunctionStmt, ast.CommentStmt)
SESSION_SETTINGS = frozenset({"statement_timeout", "lock_timeout", "idle_in_transaction_session_timeout", "work_mem",
                              "maintenance_work_mem", "client_min_messages", "timezone", "datestyle", "search_path"})
SWITCHES_OFF = {AlterTableType.AT_DisableTrig, AlterTableType.AT_DisableTrigAll, AlterTableType.AT_DisableTrigUser,
                AlterTableType.AT_DisableRule, AlterTableType.AT_EnableReplicaTrig, AlterTableType.AT_EnableReplicaRule}
DROP_KINDS = {
    ObjectType.OBJECT_FUNCTION: "function", ObjectType.OBJECT_PROCEDURE: "function",
    ObjectType.OBJECT_VIEW: "view", ObjectType.OBJECT_MATVIEW: "view",
    ObjectType.OBJECT_POLICY: "policy", ObjectType.OBJECT_TRIGGER: "trigger",
}


def names(parts):
    out = []
    for part in parts or ():
        out.append(part.sval if isinstance(part, ast.String) else str(part))
    return out


def in_backup(relation):
    return relation is not None and relation.schemaname == BACKUP_SCHEMA


def children(node):
    if isinstance(node, ast.Node):
        for slot in node.__slots__:
            yield getattr(node, slot, None)
    elif isinstance(node, (list, tuple)):
        yield from node


def walk(node):
    """Every node of the tree, depth first."""
    stack = [node]
    while stack:
        current = stack.pop()
        if isinstance(current, ast.Node):
            yield current
        for child in children(current):
            if isinstance(child, (ast.Node, list, tuple)):
                stack.append(child)


def plpgsql_sources(tree):
    """SQL text of every query a plpgsql body runs or evaluates, and whether any of them is built at run time."""
    found, dynamic = [], False
    for item in walk_json(tree):
        if any(key in item for key in DYNAMIC_PLPGSQL) or "dynquery" in item:
            dynamic = True
        expr = item.get("PLpgSQL_expr")
        if isinstance(expr, dict) and "query" in expr:
            query, mode = expr["query"], expr.get("parseMode", 0)
            if mode == 0:
                found.append(query)
            elif mode == 3:
                found.append("select " + re.split(r":?=", query, maxsplit=1)[-1])
            else:
                found.append("select " + query)
    return found, dynamic


def bodies(stmt):
    """Parse trees of the code inside a statement: DO blocks and function bodies (plpgsql and sql), and whether any of
    it is SQL built at run time. A function is parsed as written, so its return type (trigger, int...) holds."""
    if isinstance(stmt, ast.DoStmt):
        language, body = "plpgsql", None
        for arg in stmt.args or ():
            if arg.defname == "language":
                language = arg.arg.sval.lower()
            elif arg.defname == "as":
                body = arg.arg.sval
        if body is None:
            return [], False
        if language == "plpgsql":
            return plpgsql_sources(pglast.parse_plpgsql("create function pg_temp.f() returns void as $body$%s$body$ language plpgsql" % body))
        return ([body] if language == "sql" else []), False
    if isinstance(stmt, ast.CreateFunctionStmt):
        language, body = "sql", None
        for opt in stmt.options or ():
            if opt.defname == "language":
                language = opt.arg.sval.lower()
            elif opt.defname == "as":
                body = opt.arg[0].sval if isinstance(opt.arg, (list, tuple)) else opt.arg.sval
        if body is None:
            return [], False
        if language == "plpgsql":
            return plpgsql_sources(pglast.parse_plpgsql(RawStream()(stmt)))
        return ([body] if language == "sql" else []), False
    return [], False


def walk_json(value):
    if isinstance(value, dict):
        yield value
        for v in value.values():
            yield from walk_json(v)
    elif isinstance(value, list):
        for v in value:
            yield from walk_json(v)


def nested_dml(stmt):
    """Data-changing statements inside another one (WITH d AS (DELETE ...), a BEGIN ATOMIC body), deepest first."""
    found = [node for node in walk(stmt) if isinstance(node, DML) and node is not stmt]
    return found[::-1]


def expand(statements, depth=0):
    """Top-level statements plus, flattened, the statements nested in them and those their bodies run. A nested
    statement comes before the one that holds it. Returns (statements, dynamic)."""
    out, dynamic = [], False
    for stmt in statements:
        out.extend(nested_dml(stmt))
        out.append(stmt)
        inner, dyn = bodies(stmt)
        dynamic = dynamic or dyn
        if depth < 4:
            for source in inner:
                sub, dyn = expand([r.stmt for r in pglast.parse_sql(source)], depth + 1)
                out += sub
                dynamic = dynamic or dyn
    return out, dynamic


def is_true_constant(expr):
    return isinstance(expr, ast.A_Const) and getattr(expr.val, "boolval", None) is True


def kind_of_change(stmt):
    """(kind, object name, table) of a function, view, policy or trigger the statement replaces or drops."""
    if isinstance(stmt, ast.CreateFunctionStmt) and stmt.replace:
        return [("function", ".".join(names(stmt.funcname)), None)]
    if isinstance(stmt, ast.ViewStmt) and stmt.replace:
        return [("view", ".".join(p for p in (stmt.view.schemaname, stmt.view.relname) if p), None)]
    if isinstance(stmt, ast.CreateTrigStmt) and stmt.replace:
        return [("trigger", stmt.trigname, stmt.relation.relname)]
    if isinstance(stmt, ast.AlterPolicyStmt):
        return [("policy", stmt.policy_name, stmt.table.relname)]
    if isinstance(stmt, ast.AlterFunctionStmt):
        return [("function", ".".join(names(stmt.func.objname)), None)]
    if isinstance(stmt, ast.DropStmt) and stmt.removeType in DROP_KINDS:
        kind = DROP_KINDS[stmt.removeType]
        out = []
        for obj in stmt.objects or ():
            if isinstance(obj, ast.ObjectWithArgs):
                out.append((kind, ".".join(names(obj.objname)), None))
            else:
                parts = names(obj if isinstance(obj, (list, tuple)) else [obj])
                if kind in ("policy", "trigger"):
                    out.append((kind, parts[-1], parts[-2] if len(parts) > 1 else None))
                else:
                    out.append((kind, ".".join(parts), None))
        return out
    return []


def writes_backup(stmt):
    if isinstance(stmt, ast.InsertStmt):
        return in_backup(stmt.relation)
    if isinstance(stmt, ast.CreateTableAsStmt):
        return in_backup(stmt.into.rel)
    if isinstance(stmt, ast.SelectStmt) and stmt.intoClause is not None:
        return in_backup(stmt.intoClause.rel)
    return False


def backup_facts(stmt):
    """What a backup statement reads: the function calls it makes, the catalogs it selects from, and its text."""
    calls, catalogs = set(), set()
    for node in walk(stmt):
        if isinstance(node, ast.FuncCall):
            calls.add(names(node.funcname)[-1].lower())
        elif isinstance(node, ast.RangeVar):
            catalogs.add((node.relname or "").lower())
    return calls, catalogs, RawStream()(stmt).lower()


def mentions(text, word):
    return re.search(r"(?<![\w$])%s(?![\w$])" % re.escape(word.lower()), text) is not None


def changes_something(stmt):
    if writes_backup(stmt):
        return False
    if isinstance(stmt, (ast.UpdateStmt, ast.DeleteStmt)):
        return not in_backup(stmt.relation)
    if isinstance(stmt, ast.TruncateStmt):
        return any(not in_backup(r) for r in stmt.relations)
    if isinstance(stmt, ast.DropStmt):
        return not (stmt.removeType == ObjectType.OBJECT_TABLE and all(len(names(o)) > 1 and names(o)[0] == BACKUP_SCHEMA for o in stmt.objects))
    return bool(kind_of_change(stmt)) or isinstance(stmt, (ast.DoStmt, ast.RenameStmt)) or type(stmt).__name__.startswith("Alter")


def qualified_targets(stmt):
    """Names of the tables a statement changes, empties, alters or drops, as written (None for a missing schema)."""
    if isinstance(stmt, DML) or isinstance(stmt, (ast.AlterTableStmt, ast.CreateTrigStmt)):
        return [(stmt.relation.schemaname, stmt.relation.relname)] if stmt.relation is not None else []
    if isinstance(stmt, ast.TruncateStmt):
        return [(r.schemaname, r.relname) for r in stmt.relations]
    if isinstance(stmt, (ast.RenameStmt, ast.AlterObjectSchemaStmt)) and stmt.relation is not None:
        return [(stmt.relation.schemaname, stmt.relation.relname)]
    if isinstance(stmt, (ast.CreatePolicyStmt, ast.AlterPolicyStmt)):
        return [(stmt.table.schemaname, stmt.table.relname)]
    if isinstance(stmt, ast.DropStmt) and stmt.removeType in NAMED_DROPS:
        out = []
        for obj in stmt.objects or ():
            parts = names(obj if isinstance(obj, (list, tuple)) else [obj]) if not isinstance(obj, ast.TypeName) else names(obj.names)
            out.append((parts[-2] if len(parts) > 1 else None, parts[-1]))
        return out
    return []


def language_of(stmt):
    """The language of a DO block or function, lowercase; None for any other statement."""
    if isinstance(stmt, ast.DoStmt):
        for arg in stmt.args or ():
            if arg.defname == "language":
                return arg.arg.sval.lower()
        return "plpgsql"
    if isinstance(stmt, ast.CreateFunctionStmt):
        for opt in stmt.options or ():
            if opt.defname == "language":
                return opt.arg.sval.lower()
        return "sql"
    return None


def defined_functions(statements):
    return {".".join(names(s.funcname)).lower() for s in statements if isinstance(s, ast.CreateFunctionStmt)}


def opaque_calls(stmt, defined):
    """Functions the statement runs now that are neither read-only built-ins nor defined in the file."""
    if isinstance(stmt, STORES_EXPRESSIONS):
        return []
    found = []
    for node in walk(stmt):
        if isinstance(node, ast.FuncCall):
            parts = [p.lower() for p in names(node.funcname)]
            name = ".".join(parts)
            if len(parts) == 1 and parts[0] in READ_ONLY_FUNCTIONS or parts[0] == "pg_catalog" and parts[-1] in READ_ONLY_FUNCTIONS:
                continue
            if name in SUPABASE_READ_ONLY or name in defined:
                continue
            found.append(name)
    return found


def writes_existing_backup(stmt):
    """Anything that changes what dwit_backup already holds (adding to it is how backups are taken)."""
    if isinstance(stmt, (ast.UpdateStmt, ast.DeleteStmt, ast.MergeStmt, ast.AlterTableStmt)):
        return in_backup(stmt.relation)
    if isinstance(stmt, ast.InsertStmt):
        return in_backup(stmt.relation) and stmt.onConflictClause is not None
    if isinstance(stmt, ast.TruncateStmt):
        return any(in_backup(r) for r in stmt.relations)
    if isinstance(stmt, ast.DropStmt):
        if stmt.removeType == ObjectType.OBJECT_SCHEMA:
            return any(names(o if isinstance(o, (list, tuple)) else [o])[-1] == BACKUP_SCHEMA for o in stmt.objects)
        return any(not isinstance(o, ast.TypeName) and len(names(o.objname if isinstance(o, ast.ObjectWithArgs) else o if isinstance(o, (list, tuple)) else [o])) > 1
                   and names(o.objname if isinstance(o, ast.ObjectWithArgs) else o if isinstance(o, (list, tuple)) else [o])[0] == BACKUP_SCHEMA for o in stmt.objects)
    if isinstance(stmt, ast.RenameStmt):
        if stmt.renameType == ObjectType.OBJECT_SCHEMA:
            return BACKUP_SCHEMA in (stmt.subname, stmt.newname)
        return in_backup(stmt.relation) or object_in_backup(stmt.object)
    if isinstance(stmt, ast.AlterObjectSchemaStmt):
        return in_backup(stmt.relation) or object_in_backup(stmt.object)
    if isinstance(stmt, ast.AlterOwnerStmt):
        return object_in_backup(stmt.object, stmt.objectType)
    return False


def object_in_backup(obj, object_type=None):
    """An object named by a name list rather than a relation (function, type, domain...) that lives in dwit_backup."""
    if obj is None:
        return False
    if isinstance(obj, ast.String):
        return object_type == ObjectType.OBJECT_SCHEMA and obj.sval == BACKUP_SCHEMA
    parts = names(obj.objname if isinstance(obj, ast.ObjectWithArgs) else obj if isinstance(obj, (list, tuple)) else [obj])
    return len(parts) > 1 and parts[-2] == BACKUP_SCHEMA  # [db.]schema.name: the schema is the part before the name


def sets_search_path(stmt):
    if isinstance(stmt, ast.VariableSetStmt) and (stmt.name or "").lower() == "search_path":
        return True
    if isinstance(stmt, (ast.AlterRoleSetStmt, ast.AlterDatabaseSetStmt)):
        return any(isinstance(n, ast.VariableSetStmt) and (n.name or "").lower() == "search_path" for n in walk(stmt))
    for node in walk(stmt):
        if isinstance(node, ast.FuncCall) and names(node.funcname)[-1].lower() == "set_config" and node.args:
            first = node.args[0]
            if isinstance(first, ast.A_Const) and getattr(first.val, "sval", "").lower() == "search_path":
                return True
    return False


def needs_ensayo(text):
    """Whether apply.sql changes the schema (anything but rows and the backup schema): then only the dynamic ensayo,
    on the repo's migrations, sees what it does to the objects around it."""
    every, _ = expand([r.stmt for r in pglast.parse_sql(text)])
    for stmt in every:
        if isinstance(stmt, NO_SCHEMA_CHANGE) or writes_backup(stmt):
            continue
        if isinstance(stmt, ast.CreateSchemaStmt) and stmt.schemaname == BACKUP_SCHEMA:
            continue
        if isinstance(stmt, ast.CreateStmt) and in_backup(stmt.relation):
            continue
        return True
    return False


def check_apply_sql(text):
    """Reasons apply.sql breaks the production protocol; empty when it is fine."""
    try:
        top = [r.stmt for r in pglast.parse_sql(text)]
    except pglast.parser.ParseError as err:
        return ["parse-error: %s" % err]
    if not top:
        return ["parse-error: apply.sql has no statements"]
    try:
        every, dynamic = expand(top)
    except pglast.parser.ParseError as err:
        return ["parse-error: inside a function or DO body: %s" % err]
    reasons = []
    if dynamic:
        reasons.append("dynamic-sql: EXECUTE inside a DO block or function body cannot be checked; write the statements out")
    defined = defined_functions(every)
    moved = []
    for stmt in every:
        if isinstance(stmt, ast.RenameStmt) and stmt.renameType == ObjectType.OBJECT_SCHEMA:
            moved.append("schema %s" % stmt.subname)
        elif isinstance(stmt, (ast.RenameStmt, ast.AlterObjectSchemaStmt)) and stmt.relation is not None \
                and getattr(stmt, "renameType", getattr(stmt, "objectType", None)) in (ObjectType.OBJECT_TABLE, ObjectType.OBJECT_FOREIGN_TABLE):
            moved.append(".".join(p for p in (stmt.relation.schemaname, stmt.relation.relname) if p))
    if moved and any(isinstance(stmt, DML) and not in_backup(stmt.relation) or isinstance(stmt, ast.TruncateStmt) for stmt in every):
        reasons.append("moves-and-changes: apply.sql renames or moves %s and also changes rows; the runner backup reads tables by "
                       "the names they have before it, so do the move in its own package" % ", ".join(moved))
    for stmt in every:
        for name in opaque_calls(stmt, defined):
            reasons.append("opaque-call: %s() is not a read-only built-in nor defined in this file, so what it does cannot be read; "
                           "write its statements out" % name)
        if language_of(stmt) not in (None, "sql", "plpgsql"):
            reasons.append("opaque-language: code in %s cannot be read; write it in sql or plpgsql" % language_of(stmt))
        if writes_existing_backup(stmt):
            reasons.append("writes-backup: apply.sql may only add to %s, never change, empty, drop or rename what is there" % BACKUP_SCHEMA)
        if isinstance(stmt, ast.DropStmt) and stmt.removeType == ObjectType.OBJECT_EXTENSION:
            reasons.append("drops-extension: DROP EXTENSION takes its tables with it")
        if isinstance(stmt, ast.VariableSetStmt) and (stmt.kind == VariableSetKind.VAR_RESET_ALL or (stmt.name or "").lower() not in SESSION_SETTINGS):
            reasons.append("session-setting: SET/RESET %s changes who runs the change or what fires; only timeouts and memory may be set" % (stmt.name or "ALL"))
        if isinstance(stmt, ast.AlterTableStmt) and any(isinstance(c, ast.AlterTableCmd) and c.subtype in SWITCHES_OFF for c in stmt.cmds or ()):
            reasons.append("disables-triggers: switching triggers or rules off skips what keeps other tables right")
        if isinstance(stmt, ast.CopyStmt):
            reasons.append("copy: COPY reads or writes outside the database; use INSERT ... SELECT")
        if isinstance(stmt, ast.RuleStmt):
            reasons.append("rule: a rule turns one change into others the check cannot see")
        if isinstance(stmt, ast.CreateCastStmt) or isinstance(stmt, ast.DefineStmt) and stmt.kind == ObjectType.OBJECT_OPERATOR:
            reasons.append("defines-operator: an operator or cast runs a function wherever an expression uses it; define it in a migration")
        for node in walk(stmt):
            if isinstance(node, ast.A_Expr) and len(names(node.name)) > 1 and names(node.name)[0].lower() != "pg_catalog":
                reasons.append("opaque-call: operator %s is not a built-in, so what it runs cannot be read" % ".".join(names(node.name)))
        if isinstance(stmt, ast.AlterTableStmt) and any(isinstance(c, ast.AlterTableCmd) and c.behavior == DropBehavior.DROP_CASCADE for c in stmt.cmds or ()):
            reasons.append("cascade: ALTER TABLE ... CASCADE drops what is not in the file; drop each object by name")
        for schema, table in qualified_targets(stmt):
            if not schema:
                reasons.append("unqualified-name: %s is written without its schema; name it schema.%s" % (table, table))
        if sets_search_path(stmt):
            reasons.append("search-path: apply.sql must not change search_path; write every name with its schema")
        if isinstance(stmt, ast.DropOwnedStmt):
            reasons.append("cascade: DROP OWNED drops what is not in the file")
        elif isinstance(stmt, ast.DropStmt) and stmt.behavior == DropBehavior.DROP_CASCADE:
            reasons.append("cascade: DROP ... CASCADE drops what is not in the file; drop each object by name")
        if isinstance(stmt, ast.AlterObjectSchemaStmt) and stmt.newschema == BACKUP_SCHEMA:
            reasons.append("moves-into-backup: ALTER ... SET SCHEMA %s of a live object; copy it into %s instead" % (BACKUP_SCHEMA, BACKUP_SCHEMA))
        if isinstance(stmt, ast.TransactionStmt):
            reasons.append("transaction-control: the runner wraps apply.sql in one transaction; remove %s" % TransactionStmtKind(stmt.kind).name)
        elif isinstance(stmt, ast.DropStmt) and stmt.removeType == ObjectType.OBJECT_SCHEMA:
            reasons.append("drops-live-table: DROP SCHEMA %s" % ", ".join(".".join(names(o if isinstance(o, (list, tuple)) else [o])) for o in stmt.objects))
        elif isinstance(stmt, ast.DropStmt) and stmt.removeType == ObjectType.OBJECT_TABLE:
            for obj in stmt.objects:
                parts = names(obj)
                if len(parts) < 2 or parts[0] != BACKUP_SCHEMA:
                    reasons.append("drops-live-table: DROP TABLE %s" % ".".join(parts))
        elif isinstance(stmt, ast.TruncateStmt):
            for rel in stmt.relations:
                if not in_backup(rel):
                    reasons.append("drops-live-table: TRUNCATE %s" % ".".join(p for p in (rel.schemaname, rel.relname) if p))
        elif isinstance(stmt, ast.DeleteStmt) and not in_backup(stmt.relation):
            if stmt.whereClause is None or is_true_constant(stmt.whereClause):
                reasons.append("empties-live-table: DELETE FROM %s without a real WHERE" % stmt.relation.relname)
    backups = [(i, backup_facts(s)) for i, s in enumerate(every) if writes_backup(s)]
    if not backups:
        reasons.append("no-row-backup: apply.sql saves nothing into dwit_backup.*")
    first_change = next((i for i, s in enumerate(every) if changes_something(s)), None)
    if backups and first_change is not None and min(i for i, _ in backups) > first_change:
        reasons.append("backup-after-change: the first backup comes after the first change")
    needed = {}
    for stmt in every:
        for kind, name, table in kind_of_change(stmt):
            needed[(kind, name.lower(), (table or "").lower())] = True
    for kind, name, table in needed:
        saved = []
        for i, (calls, catalogs, rendered) in backups:
            reads = (DEFINITION_FUNCTIONS[kind] in calls) if kind in DEFINITION_FUNCTIONS else bool(catalogs & POLICY_CATALOGS)
            if reads and mentions(rendered, name) and (not table or mentions(rendered, table)):
                saved.append(i)
        label = "%s %s" % (kind, "%s on %s" % (name, table) if table else name)
        if not saved:
            reasons.append("no-definition-backup: apply.sql replaces or drops %s without saving its previous definition into dwit_backup.*" % label)
        elif first_change is not None and min(saved) > first_change:
            reasons.append("backup-after-change: the definition of %s is saved after the first change" % label)
    seen = set()
    return [r for r in reasons if not (r in seen or seen.add(r))]
