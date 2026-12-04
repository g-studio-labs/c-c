#!/usr/bin/env python3
"""Mutation check of the role's guards: breaks each check on purpose and expects its tests to go red.

  python3 tests/mutate.py            run every mutation
  python3 tests/mutate.py apply      only those whose name contains «apply»

Each file is restored from the text read before the mutation, in a finally block (never with git).
Exit 1 if a mutation survives (its tests stayed green) or does not apply (the text to break is gone).
"""
import os
import subprocess
import sys

ROLE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PYTHON = sys.executable
FILES = os.path.join(ROLE, "files")
TEMPLATES = os.path.join(ROLE, "templates")
PLAYBOOKS = os.path.join(ROLE, "..", "..", "playbooks")

# (name, directory, file, text to break, replacement, test module)
M = [
    ('sqlcheck: transaction control allowed', FILES, 'sqlcheck.py', 'if isinstance(stmt, ast.TransactionStmt):', 'if False:', 'apply_queue_test'),
    ('sqlcheck: DROP SCHEMA allowed', FILES, 'sqlcheck.py', 'elif isinstance(stmt, ast.DropStmt) and stmt.removeType == ObjectType.OBJECT_SCHEMA:', 'elif False:', 'apply_queue_test'),
    ('sqlcheck: DROP TABLE of a live table allowed', FILES, 'sqlcheck.py', 'if len(parts) < 2 or parts[0] != BACKUP_SCHEMA:', 'if False:', 'apply_queue_test'),
    ('sqlcheck: backup schema matched without case (drop)', FILES, 'sqlcheck.py', 'if len(parts) < 2 or parts[0] != BACKUP_SCHEMA:', 'if len(parts) < 2 or parts[0].lower() != BACKUP_SCHEMA:', 'apply_queue_test'),
    ('sqlcheck: backup schema matched without case (truncate, delete)', FILES, 'sqlcheck.py', 'relation.schemaname == BACKUP_SCHEMA', '(relation.schemaname or "").lower() == BACKUP_SCHEMA', 'apply_queue_test'),
    ('sqlcheck: TRUNCATE of a live table allowed', FILES, 'sqlcheck.py', '                if not in_backup(rel):\n', '                if False:\n', 'apply_queue_test'),
    ('sqlcheck: DELETE without WHERE allowed', FILES, 'sqlcheck.py', 'if stmt.whereClause is None or is_true_constant(stmt.whereClause):', 'if False:', 'apply_queue_test'),
    ('sqlcheck: WHERE true counts as a real where', FILES, 'sqlcheck.py', 'if stmt.whereClause is None or is_true_constant(stmt.whereClause):', 'if stmt.whereClause is None:', 'apply_queue_test'),
    ('sqlcheck: dynamic SQL allowed', FILES, 'sqlcheck.py', 'if "PLpgSQL_stmt_dynexecute" in item:', 'if False:', 'apply_queue_test'),
    ('sqlcheck: bodies are not read', FILES, 'sqlcheck.py', 'if depth < 4:', 'if False:', 'apply_queue_test'),
    ('sqlcheck: DO blocks are not read', FILES, 'sqlcheck.py', '    if isinstance(stmt, ast.DoStmt):\n        language', '    if False:\n        language', 'apply_queue_test'),
    ('sqlcheck: function bodies are not read', FILES, 'sqlcheck.py', '    elif isinstance(stmt, ast.CreateFunctionStmt):\n        language, body', '    elif False:\n        language, body', 'apply_queue_test'),
    ('sqlcheck: row backup not required', FILES, 'sqlcheck.py', '    if not backups:', '    if False:', 'apply_queue_test'),
    ('sqlcheck: definition backup not required', FILES, 'sqlcheck.py', '        if not saved:', '        if False:', 'apply_queue_test'),
    ('sqlcheck: backup may come after the change', FILES, 'sqlcheck.py', 'if backups and first_change is not None and min(i for i, _ in backups) > first_change:', 'if False:', 'apply_queue_test'),
    ('sqlcheck: definition may be saved after the change', FILES, 'sqlcheck.py', 'elif first_change is not None and min(saved) > first_change:', 'elif False:', 'apply_queue_test'),
    ('sqlcheck: definition matched by kind, not by object', FILES, 'sqlcheck.py', 'if reads and mentions(rendered, name) and (not table or mentions(rendered, table)):', 'if reads:', 'apply_queue_test'),
    ('sqlcheck: definition matched without its table', FILES, 'sqlcheck.py', 'and (not table or mentions(rendered, table)):', ':', 'apply_queue_test'),
    ('sqlcheck: function definition not required', FILES, 'sqlcheck.py', '"function": "pg_get_functiondef"', '"function": "pg_get"', 'apply_queue_test'),
    ('sqlcheck: view definition not required', FILES, 'sqlcheck.py', '"view": "pg_get_viewdef"', '"view": "pg_get"', 'apply_queue_test'),
    ('sqlcheck: trigger definition not required', FILES, 'sqlcheck.py', '"trigger": "pg_get_triggerdef"', '"trigger": "pg_get"', 'apply_queue_test'),
    ('sqlcheck: policy definition not required', FILES, 'sqlcheck.py', 'POLICY_CATALOGS = {"pg_policies", "pg_policy"}', 'POLICY_CATALOGS = set()', 'apply_queue_test'),
    ('sqlcheck: a parse error passes', FILES, 'sqlcheck.py', '        return ["parse-error: %s" % err]', '        return []', 'apply_queue_test'),
    ('sqlcheck: a parse error inside a body passes', FILES, 'sqlcheck.py', '        return ["parse-error: inside a function or DO body: %s" % err]', '        return []', 'apply_queue_test'),
    ('sqlcheck: an empty file passes', FILES, 'sqlcheck.py', '    if not top:\n', '    if False:\n', 'apply_queue_test'),
    ('sqlcheck: ALTER FUNCTION is not a change', FILES, 'sqlcheck.py', 'if isinstance(stmt, ast.AlterFunctionStmt):', 'if False:', 'apply_queue_test'),
    ('sqlcheck: ALTER POLICY is not a change', FILES, 'sqlcheck.py', 'if isinstance(stmt, ast.AlterPolicyStmt):', 'if False:', 'apply_queue_test'),
    ('sqlcheck: CREATE TABLE AS is not a backup', FILES, 'sqlcheck.py', '    if isinstance(stmt, ast.CreateTableAsStmt):\n        return in_backup', '    if False:\n        return in_backup', 'apply_queue_test'),
    ('sqlcheck: SELECT INTO is not a backup', FILES, 'sqlcheck.py', 'if isinstance(stmt, ast.SelectStmt) and stmt.intoClause is not None:', 'if False:', 'apply_queue_test'),
    ('sqlcheck: INSERT is not a backup', FILES, 'sqlcheck.py', '    if isinstance(stmt, ast.InsertStmt):\n        return in_backup', '    if False:\n        return in_backup', 'apply_queue_test'),
    ('queue: dry-run not required', FILES, 'apply_queue.py', 'if not any(nonempty(os.path.join(job_dir, name)) for name in REHEARSALS):', 'if False:', 'apply_queue_test'),
    ('queue: apply.sql not required', FILES, 'apply_queue.py', '        needed = ["apply.sql", "restore.sql", "verify.sql"]', '        needed = ["restore.sql", "verify.sql"]', 'apply_queue_test'),
    ('queue: restore.sql not required', FILES, 'apply_queue.py', '        needed = ["apply.sql", "restore.sql", "verify.sql"]', '        needed = ["apply.sql", "verify.sql"]', 'apply_queue_test'),
    ('queue: verify.sql not required', FILES, 'apply_queue.py', '        needed = ["apply.sql", "restore.sql", "verify.sql"]', '        needed = ["apply.sql", "restore.sql"]', 'apply_queue_test'),
    ('queue: the static check is skipped', FILES, 'apply_queue.py', 'reasons = sqlcheck.check_apply_sql(f.read())', 'reasons = []', 'apply_queue_test'),
    ('queue: a crash of the static check passes', FILES, 'apply_queue.py', 'raise Refused("check-error: the static check could not run (%s: %s)" % (type(err).__name__, str(err)[:120]))', 'reasons = []', 'apply_queue_test'),
    ('queue: apply.sql that is not UTF-8 passes', FILES, 'apply_queue.py', 'raise Refused("parse-error: apply.sql is not UTF-8")', 'reasons = []', 'apply_queue_test'),
    ('queue: the ensayo is skipped', FILES, 'apply_queue.py', 'result = ensayo.rehearse(job_dir, migrations_of(job_dir, job), base=STAGE or None)', 'result = {"mode": "static-only", "reasons": []}', 'apply_queue_test'),
    ('queue: ensayo findings are ignored', FILES, 'apply_queue.py', '    if result["reasons"]:\n', '    if False:\n', 'apply_queue_test'),
    ('queue: an ensayo that cannot run passes', FILES, 'apply_queue.py', 'raise Refused("ensayo-error: %s" % err)', 'return "static-only"', 'apply_queue_test'),
    ('queue: symlinks in a package allowed', FILES, 'apply_queue.py', '            if entry.is_symlink():\n', '            if False:\n', 'apply_queue_test'),
    ('queue: files are opened following links', FILES, 'apply_queue.py', 'os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK', 'os.O_RDONLY | os.O_NONBLOCK', 'apply_queue_test'),
    ('queue: files are opened blocking', FILES, 'apply_queue.py', 'os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK', 'os.O_RDONLY | os.O_NOFOLLOW', 'apply_queue_test'),
    ('queue: non-regular files allowed', FILES, 'apply_queue.py', 'if not stat.S_ISREG(os.fstat(f.fileno()).st_mode):', 'if False:', 'apply_queue_test'),
    ('queue: the script runs on the original, not the staged copy', FILES, 'apply_queue.py', 'argv, rehearsed = command(copy, job)', 'argv, rehearsed = command(job_dir, job)', 'apply_queue_test'),
    ('queue: a symlinked pending entry is left in place', FILES, 'apply_queue.py', '        if os.path.islink(job_dir):\n            os.unlink(job_dir)', '        if False:\n            os.unlink(job_dir)', 'apply_queue_test'),
    ('queue: an unsettled job keeps its READY marker', FILES, 'apply_queue.py', '                    os.remove(os.path.join(job_dir, "READY"))', '                    pass', 'apply_queue_test'),
    ('queue: a result that cannot be written stops the queue', FILES, 'apply_queue.py', '    except OSError:\n        pass\n    target = os.path.join(QUEUE', '    except OSError:\n        raise\n    target = os.path.join(QUEUE', 'apply_queue_test'),
    ('queue: ref not checked', FILES, 'apply_queue.py', 'if not re.fullmatch(r"[a-z]{20}", str(job.get("ref", ""))):', 'if False:', 'apply_queue_test'),
    ('queue: task not checked', FILES, 'apply_queue.py', 'if not re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*-\\d+", str(job.get("task", ""))):', 'if False:', 'apply_queue_test'),
    ('queue: paths may leave the job directory', FILES, 'apply_queue.py', 'if os.path.commonpath([os.path.realpath(root), path]) != os.path.realpath(root):', 'if False:', 'apply_queue_test'),
    ('queue: the script is not told how it was rehearsed', FILES, 'apply_queue.py', 'env=dict(os.environ, PROD_APPLY_ENSAYO=rehearsed)', 'env=dict(os.environ)', 'apply_queue_test'),
    ('ensayo: the second apply is not compared', FILES, 'ensayo.py', 'if ok and states[0] != states[1]:', 'if False:', 'apply_queue_test'),
    ('ensayo: schema changes of the second apply go unseen', FILES, 'ensayo.py', 'states.append((engine.schema_dump(), rows.strip()))', 'states.append(("", rows.strip()))', 'apply_queue_test'),
    ('ensayo: row changes of the second apply go unseen', FILES, 'ensayo.py', 'states.append((engine.schema_dump(), rows.strip()))', 'states.append((engine.schema_dump(), ""))', 'apply_queue_test'),
    ('ensayo: verify is not run', FILES, 'ensayo.py', 'step("verify", read(os.path.join(pkg, "verify.sql")))', 'pass', 'apply_queue_test'),
    ('autobackup: updates are not backed up', FILES, 'autobackup.py', 'if isinstance(stmt, (ast.UpdateStmt, ast.DeleteStmt)):', 'if isinstance(stmt, (ast.DeleteStmt,)):', 'autobackup_test'),
    ('autobackup: merges are not backed up', FILES, 'autobackup.py', 'elif isinstance(stmt, ast.MergeStmt):', 'elif False:', 'autobackup_test'),
    ('autobackup: upserts are not backed up', FILES, 'autobackup.py', 'elif isinstance(stmt, ast.InsertStmt) and stmt.onConflictClause is not None:', 'elif False:', 'autobackup_test'),
    ('autobackup: alter table is not backed up', FILES, 'autobackup.py', 'elif isinstance(stmt, ast.AlterTableStmt) and stmt.objtype == ObjectType.OBJECT_TABLE:', 'elif False:', 'autobackup_test'),
    ('autobackup: column renames are not backed up', FILES, 'autobackup.py', 'ROW_CHANGING_RENAMES = {ObjectType.OBJECT_TABLE, ObjectType.OBJECT_COLUMN}', 'ROW_CHANGING_RENAMES = set()', 'autobackup_test'),
    ('autobackup: truncate is not backed up', FILES, 'autobackup.py', 'elif isinstance(stmt, ast.TruncateStmt):\n            rels', 'elif False:\n            rels', 'autobackup_test'),
    ('autobackup: backup tables are backed up too', FILES, 'autobackup.py', 'if rel is not None and not sqlcheck.in_backup(rel):', 'if rel is not None:', 'autobackup_test'),
    ('autobackup: bodies are not read', FILES, 'autobackup.py', 'every, _ = sqlcheck.expand(top)', 'every = top', 'autobackup_test'),
    ('autobackup: an unqualified name is not public', FILES, 'autobackup.py', 'DEFAULT_SCHEMA = "public"', 'DEFAULT_SCHEMA = "other"', 'autobackup_test'),
    ('autobackup: names do not tell schemas apart', FILES, 'autobackup.py', 'digest = hashlib.md5(("%s.%s" % (schema, table)).encode()).hexdigest()[:8]', 'digest = "x"', 'autobackup_test'),
    ('autobackup: names can pass the identifier limit', FILES, 'autobackup.py', '[:24]', '[:60]', 'autobackup_test'),
    ('autobackup: identifiers are not quoted', FILES, 'autobackup.py', "return '\"%s\"' % name.replace('\"', '\"\"')", "return '\"%s\"' % name", 'autobackup_test'),
    ('autobackup: literals are not quoted', FILES, 'autobackup.py', "return \"'%s'\" % text.replace(\"'\", \"''\")", "return \"'%s'\" % text", 'autobackup_test'),
    ('autobackup: an empty list asks for nothing valid', FILES, 'autobackup.py', 'or "null"', 'or ""', 'autobackup_test'),
    ('autobackup: any stamp is accepted', FILES, 'autobackup.py', 'STAMP = re.compile(r"\\d{14}")', 'STAMP = re.compile(r".*")', 'autobackup_test'),
    ('autobackup: restore does not keep the rows it replaces', FILES, 'autobackup.py', "execute format('create table %(schema)s.%%s as select * from %%s', keep, %(live_lit)s);", 'null;', 'apply_queue_test'),
    ('autobackup: restore does not empty the table first', FILES, 'autobackup.py', "execute 'delete from ' || %(live_lit)s;", 'null;', 'apply_queue_test'),
    ('autobackup: restore fails on a table the apply created', FILES, 'autobackup.py', '    return;', "    raise exception 'x';", 'apply_queue_test'),
    ('autobackup: the backup is never taken', FILES, 'autobackup.py', 'if to_regclass(%s) is not null then create table', 'if to_regclass(%s) is null then create table', 'apply_queue_test'),
    ('ensayo: the runner backup is not run with the first apply', FILES, 'ensayo.py', '(plan["backup"] + "\\n" + apply_sql) if plan and n == 1 else apply_sql', 'apply_sql', 'apply_queue_test'),
    ('ensayo: the backup is not compared with the old rows', FILES, 'ensayo.py', 'if table_print(engine, saved, cols) != was:', 'if False:', 'apply_queue_test'),
    ('ensayo: the restore is not compared with the old rows', FILES, 'ensayo.py', 'if table_print(engine, autobackup.qualified(schema, table), cols) != was:', 'if False:', 'apply_queue_test'),
    ('ensayo: restore-auto is not run', FILES, 'ensayo.py', 'if step("restore-auto", plan["restore"], single=True)[0]:', 'if True:', 'apply_queue_test'),
    ('apply_queue: the backup list is saved empty', FILES, 'apply_queue.py', 'json.dump({"tables": plan["tables"], "task": job["task"]}, f)', 'json.dump({"tables": [], "task": job["task"]}, f)', 'apply_queue_test'),
    ('apply_queue: any stamp is read as a path', FILES, 'apply_queue.py', 'if not autobackup.STAMP.fullmatch(stamp):', 'if False:', 'apply_queue_test'),
    ('apply_queue: the script is not told the stamp', FILES, 'apply_queue.py', 'env["PROD_APPLY_AUTO_STAMP"] = plan["stamp"]', 'pass', 'apply_queue_test'),
    ('apply_queue: a refused job leaves no record', FILES, 'apply_queue.py', 'record_result(job_dir, job, "refused", "", {}, str(err))', 'pass', 'apply_queue_test'),
    ('apply_queue: a finished job leaves no record', FILES, 'apply_queue.py', 'record_result(job_dir, job, status, rehearsed, extra)', 'pass', 'apply_queue_test'),
    ('apply_queue: a timeout is not caught', FILES, 'apply_queue.py', 'except subprocess.TimeoutExpired:', 'except ZeroDivisionError:', 'apply_queue_test'),
    ('outbox: a published piece is not marked', FILES, 'outbox.py', 'mark[piece] = True', 'pass', 'outbox_test'),
    ('outbox: the notice goes out when the comment failed', FILES, 'outbox.py', '                break\n            mark[piece]', '                continue\n            mark[piece]', 'outbox_test'),
    ('outbox: the status is not said', FILES, 'outbox.py', '"failed": "falló"', '"failed": "x"', 'outbox_test'),
    ('outbox: undo steps are not said', FILES, 'outbox.py', 'if rec.get("kind") == "sql" and rec.get("mode") == "apply":', 'if False:', 'outbox_test'),
    ('outbox: an unreadable record stops the rest', FILES, 'outbox.py', '        except ValueError:\n            continue', '        except ValueError:\n            raise', 'outbox_test'),
    ('outbox: a corrupt published list stops publishing', FILES, 'outbox.py', '        except ValueError:\n            done = {}', '        except ValueError:\n            raise', 'outbox_test'),
    ('outbox: a record without a task is commented anyway', FILES, 'outbox.py', 'bool(rec.get("task")) and comment(', 'comment(', 'outbox_test'),
    ('prod-apply: a backup over the limit runs', FILES, 'prod-apply.sh', 'elif [ "$size" -gt "$max_bytes" ]; then', 'elif [ "$size" -gt 99999999999999 ]; then', 'prod_apply_test'),
    ('prod-apply: a backup at the limit is refused', FILES, 'prod-apply.sh', 'elif [ "$size" -gt "$max_bytes" ]; then', 'elif [ "$size" -ge "$max_bytes" ]; then', 'prod_apply_test'),
    ('prod-apply: an unknown size runs anyway', FILES, 'prod-apply.sh', 'then status=backup-size-unknown', 'then status=ok', 'prod_apply_test'),
    ('prod-apply: the backup is not in the first apply transaction', FILES, 'prod-apply.sh', 'a1=$(run "$dir/auto-backup.sql" "$dir/apply.sql")', 'a1=$(run "$dir/apply.sql")', 'prod_apply_test'),
    ('prod-apply: the second apply copies again', FILES, 'prod-apply.sh', 'a2=$(run "$dir/apply.sql")', 'a2=$(run "$dir/auto-backup.sql" "$dir/apply.sql")', 'prod_apply_test'),
    ('prod-apply: the runner backup is optional', FILES, 'prod-apply.sh', 'verify.sql auto-backup.sql auto-size.sql"', 'verify.sql auto-size.sql"', 'prod_apply_test'),
    ('prod-apply: an unknown mode is accepted', FILES, 'prod-apply.sh', '*) echo "REFUSED: unknown mode $mode" >&2; exit 2 ;;', '*) needed="apply.sql" ;;', 'prod_apply_test'),
    ('prod-apply: restore-auto needs verify', FILES, 'prod-apply.sh', 'restore-auto) needed="restore-auto.sql" ;;', 'restore-auto) needed="restore-auto.sql verify.sql" ;;', 'prod_apply_test'),
    ('prod-apply: the stamp is not logged', FILES, 'prod-apply.sh', '"${PROD_APPLY_AUTO_STAMP:-}" >> "$log"', '"" >> "$log"', 'prod_apply_test'),
    ('ensayo: the instruments are not installed', FILES, 'ensayo.py', 'ok, _ = step("the instruments", INSTRUMENT)', 'ok = True', 'apply_queue_test'),
    ('ensayo: apply does not run in one transaction', FILES, 'ensayo.py', 'else apply_sql, single=True)', 'else apply_sql, single=False)', 'apply_queue_test'),
    ('ensayo: what the triggers saw is ignored', FILES, 'ensayo.py', '        if rc == 0:\n            for line in sorted', '        if False:\n            for line in sorted', 'apply_queue_test'),
    ('ensayo: the engine is left running', FILES, 'ensayo.py', '    finally:\n        engine.stop()', '    finally:\n        pass', 'apply_queue_test'),
    ('ensayo: the dry-run is not run', FILES, 'ensayo.py', '        if ok:\n            ok, _ = step("dry-run"', '        if False:\n            ok, _ = step("dry-run"', 'apply_queue_test'),
    ('ensayo: migrations are not applied', FILES, 'ensayo.py', 'ok, _ = step("migration %s" % name, read(os.path.join(migrations, name)))', 'pass', 'apply_queue_test'),
    ('ensayo: the truncate trigger is not created', FILES, 'ensayo.py', 'before truncate on %I.%I for each statement', 'before insert on %I.%I for each statement', 'apply_queue_test'),
    ('ensayo: the drop trigger is not created', FILES, 'ensayo.py', 'create event trigger ensayo_drop on sql_drop', 'create event trigger ensayo_drop on ddl_command_end', 'apply_queue_test'),
    ('prod-apply: no second run', FILES, 'prod-apply.sh', 'if [ $status = ok ]; then a2=', 'if false; then a2=', 'prod_apply_test'),
    ('prod-apply: a re-apply that changes state is accepted', FILES, 'prod-apply.sh', '[ "$v1" = "$v" ] || status=reapply-changed-state', 'true', 'prod_apply_test'),
    ('prod-apply: the file is not wrapped in a transaction (begin)', FILES, 'prod-apply.sh', '{"query": "begin;\\n" + ', '{"query": ', 'prod_apply_test'),
    ('prod-apply: the file is not wrapped in a transaction (commit)', FILES, 'prod-apply.sh', '+ "\\n;\\ncommit;"', '', 'prod_apply_test'),
    ('prod-apply: the ensayo mode is not logged', FILES, 'prod-apply.sh', '"${PROD_APPLY_ENSAYO:-unknown}"', '"unknown"', 'prod_apply_test'),
    ('ci: render skips without ansible in CI', FILES, 'render_test.py', 'ansible() or os.environ.get("CI") == "true"', 'ansible()', 'ci_test'),
    ('ci: render setup does not fail loudly', FILES, 'render_test.py', '            raise RuntimeError("ansible-playbook not found and CI=true', '            return\n            raise RuntimeError("ansible-playbook not found and CI=true', 'ci_test'),
    ('ci: the real-Postgres ensayo skips in CI', FILES, 'apply_queue_test.py', '@unittest.skipUnless(HAVE_PG or IN_CI,', '@unittest.skipUnless(HAVE_PG,', 'ci_test'),
    ('ci: the git wrapper suite skips in CI', FILES, 'git_wrapper_test.py', ' or os.environ.get("CI") == "true", "needs git and ssh-keygen")', ', "needs git and ssh-keygen")', 'ci_test'),
    ('guard: lookup window unbounded', FILES, 'guard.py', 'at < now - LOOKUP_WINDOW', 'at < now - LOOKUP_WINDOW * 1000', 'guard_test'),
    ('guard: get_related is not a lookup', FILES, 'guard.py', ', "mcp__cac__get_related"', '', 'guard_test'),
    ('guard: get_decision is not a lookup', FILES, 'guard.py', ', "mcp__cac__get_decision"', '', 'guard_test'),
    ('guard: empty checked accepted', FILES, 'guard.py', 'return any(isinstance(c, str) and c.strip() for c in checked)', 'return True', 'guard_test'),
    ('guard: blank string checked accepted', FILES, 'guard.py', '        return bool(checked.strip())', '        return True', 'guard_test'),
    ('guard: missing transcript accepted', FILES, 'guard.py', '    except (OSError, TypeError, ValueError):\n        return False', '    except (OSError, TypeError, ValueError):\n        return True', 'guard_test'),
    ('guard: no lookup accepted', FILES, 'guard.py', 'if not looked_first(transcript_path, now):', 'if False:', 'guard_test'),
    ('guard: the whole transcript is read', FILES, 'guard.py', '            f.seek(start)', '            f.seek(0)', 'guard_test'),
    ('guard: a transcript line that is not an object is fatal', FILES, 'guard.py', '        if not isinstance(entry, dict):\n            continue', '        if False:\n            continue', 'guard_test'),
    ('guard: a message that is not an object is fatal', FILES, 'guard.py', 'content = message.get("content") if isinstance(message, dict) else None', 'content = message.get("content")', 'guard_test'),
    ('guard: an error lets the call through', FILES, 'guard.py', '        deny_output(event, reason, stdout)\n        return 0\n    finally:', '        return 0\n    finally:', 'guard_test'),
    ('guard: no time budget', FILES, 'guard.py', '        signal.alarm(TIME_BUDGET)', '        pass', 'guard_test'),
    ('guard: AskUserQuestion needs the checked list too', FILES, 'guard.py', 'if tool in ASKS_WITH_CONTEXT and not has_checked(tool_input):', 'if not has_checked(tool_input):', 'guard_test'),
    ('guard: AskUserQuestion exempt from the lookup', FILES, 'guard.py', 'ASKS_LOOKUP_ONLY = {"AskUserQuestion", "mcp__cac__request_provisioning"}', 'ASKS_LOOKUP_ONLY = {"mcp__cac__request_provisioning"}', 'guard_test'),
    ('guard: request_provisioning exempt from the lookup', FILES, 'guard.py', 'ASKS_LOOKUP_ONLY = {"AskUserQuestion", "mcp__cac__request_provisioning"}', 'ASKS_LOOKUP_ONLY = {"AskUserQuestion"}', 'guard_test'),
    ('guard: approve_message exempt', FILES, 'guard.py', ', "mcp__cac__approve_message"}', '}', 'guard_test'),
    ('guard: open_request exempt', FILES, 'guard.py', '"mcp__cac__open_request", ', '', 'guard_test'),
    ('guard: create_request exempt', FILES, 'guard.py', 'ASKS_WITH_CONTEXT = {"mcp__cac__create_request", ', 'ASKS_WITH_CONTEXT = {', 'guard_test'),
    ('guard: full-access key readable', FILES, 'guard.py', '    if FULL_ACCESS.search(text) or FULL_ACCESS.search(normalized(text)) or (APPLY_FILES.search(text) and tool != "Bash"):', '    if False:', 'guard_test'),
    ('guard: apply credentials file readable through Bash', FILES, 'guard.py', 'if tool == "Bash" and APPLY_FILES_IN_SHELL.search(flat):', 'if False:', 'guard_test'),
    ('guard: apply.env named without its directory passes', FILES, 'guard.py', '|\\bapply\\.env\\b", re.I)', '", re.I)', 'guard_test'),
    ('guard: basecamp comments allowed', FILES, 'guard.py', 'if BASECAMP.search(flat) and any(p.search(flat) for p in BASECAMP_WRITES):', 'if False:', 'guard_test'),
    ('guard: basecamp api writes allowed', FILES, 'guard.py', ', re.compile(r"\\bapi\\b.*\\b(?:post|put|patch)\\b", re.I | re.S)]', ']', 'guard_test'),
    ('guard: basecamp comment words must be adjacent', FILES, 'guard.py', 're.compile(r"\\bcomments?\\b.*\\bcreate\\b", re.I | re.S)', 're.compile(r"\\bcomments?\\s+create\\b", re.I | re.S)', 'guard_test'),
    ('guard: quotes are not removed', FILES, 'guard.py', '''re.sub(r"[\\"'`\\\\]", "", text)''', 'text', 'guard_test'),
    ('guard: %XX is not decoded', FILES, 'guard.py', 'return urllib.parse.unquote(', 'return (', 'guard_test'),
    ('guard: the full-access name is matched only as written', FILES, 'guard.py', ' or FULL_ACCESS.search(normalized(text))', '', 'guard_test'),
    ('guard: the shell code is matched as written', FILES, 'guard.py', '        flat = normalized(code)', '        flat = code', 'guard_test'),
    ('guard: unsigned commits allowed', FILES, 'guard.py', 'if any(p.search(flat) for p in SIGN_BYPASS):', 'if False:', 'guard_test'),
    ('guard: only the full --no-gpg-sign is caught', FILES, 'guard.py', 're.compile(r"--no-g(?:p(?:g(?:-(?:s(?:i(?:g(?:n)?)?)?)?)?)?)?(?![\\w-])", re.I)', 're.compile(r"--no-gpg-sign", re.I)', 'guard_test'),
    ('guard: any --no-g option counts as a signing bypass', FILES, 'guard.py', 're.compile(r"--no-g(?:p(?:g(?:-(?:s(?:i(?:g(?:n)?)?)?)?)?)?)?(?![\\w-])", re.I)', 're.compile(r"--no-g[\\w-]*", re.I)', 'guard_test'),
    ('guard: scripts written to disk are not checked', FILES, 'guard.py', '    if tool not in WRITE_TOOLS:\n        return None', '    if True:\n        return None', 'guard_test'),
    ('guard: MultiEdit edits are not read', FILES, 'guard.py', 'parts += [e.get("new_string") for e in tool_input.get("edits") or () if isinstance(e, dict)]', 'parts += []', 'guard_test'),
    ('guard: a shebang does not make a script', FILES, 'guard.py', 'return code if code.startswith("#!") or SCRIPT_PATH.search(path) else None', 'return code if SCRIPT_PATH.search(path) else None', 'guard_test'),
    ('guard: a file without an extension is not a script', FILES, 'guard.py', '|justfile|[^./]+))$")', '|justfile))$")', 'guard_test'),
    ('guard: every written file counts as a script', FILES, 'guard.py', 'return code if code.startswith("#!") or SCRIPT_PATH.search(path) else None', 'return code', 'guard_test'),
    ('guard: gpgsign set to a false value is allowed', FILES, 'guard.py', '    re.compile(r"gpgsign\\s*=\\s*(?!(?:true|yes|on|1)\\b)", re.I),\n', '', 'guard_test'),
    ('guard: git config gpgsign false is allowed', FILES, 'guard.py', '    re.compile(r"gpgsign\\s+(?!(?:true|yes|on|1)\\b)\\S", re.I),\n', '', 'guard_test'),
    ('guard: injected git config is allowed', FILES, 'guard.py', '    re.compile(r"GIT_CONFIG_(?:COUNT|KEY|VALUE|PARAMETERS|GLOBAL|SYSTEM|NOSYSTEM)", re.I),\n', '', 'guard_test'),
    ('guard: a different signer program is allowed', FILES, 'guard.py', '    re.compile(r"-c\\s+gpg\\.|\\bgpg\\.(?:program|ssh\\.program|format)\\b", re.I),\n', '', 'guard_test'),
    ('guard: permission prompts allowed', FILES, 'guard.py', '"behavior": "deny"', '"behavior": "allow"', 'guard_test'),
    ('guard: a denial says allow', FILES, 'guard.py', '"permissionDecision": "deny"', '"permissionDecision": "allow"', 'guard_test'),
    ('guard: permission prompts not queued', FILES, 'guard.py', 'if outbox and kind == "permission-prompt":', 'if False:', 'guard_test'),
    ('guard: transcripts not archived', FILES, 'guard.py', '    shutil.copyfile(source, dest)', '    pass', 'guard_test'),
    ('guard: denials not in the shared audit dir', FILES, 'guard.py', 'with open(os.path.join(audit_dir(), "denials-%s.jsonl"', 'with open(os.path.join(audit_dir() + "-x", "denials-%s.jsonl"', 'guard_test'),
    ('git: a push is not checked', FILES, 'git-wrapper', 'if sub == "push" and "--dry-run" not in rest:', 'if False:', 'git_wrapper_test'),
    ('git: a signature by an unknown key is accepted', FILES, 'git-wrapper', 'line.split()[1:] != ["G"]', 'line.split()[1:] not in (["G"], ["U"])', 'git_wrapper_test'),
    ('git: aliases of push are not followed', FILES, 'git-wrapper', 'sub, rest = expand_alias(options, sub, rest) if sub else (sub, rest)', 'sub, rest = (sub, rest)', 'git_wrapper_test'),
    ('git: options with a value are not skipped', FILES, 'git-wrapper', 'i += 2 if a in WITH_VALUE else 1', 'i += 1', 'git_wrapper_test'),
    ('git: other refspec sources are not checked', FILES, 'git-wrapper', '            found.append(src)', '            pass', 'git_wrapper_test'),
    ('git: --all pushes only HEAD', FILES, 'git-wrapper', '            found.append("--branches")', '            pass', 'git_wrapper_test'),
    ('git: commits already on the remote are checked again', FILES, 'git-wrapper', '"--not", "--remotes", "--")', '"--")', 'git_wrapper_test'),
    ('git: a listing that fails passes', FILES, 'git-wrapper', '    if listing.returncode != 0:\n        return [', '    if False:\n        return [', 'git_wrapper_test'),
    ('publish: any url is accepted', FILES, 'publish_queue.py', 'if not isinstance(url, str) or not URL.match(url):', 'if False:', 'publish_queue_test'),
    ('publish: any task is accepted', FILES, 'publish_queue.py', 'if not isinstance(task, str) or not TASK.match(task):', 'if False:', 'publish_queue_test'),
    ('publish: any file name is accepted', FILES, 'publish_queue.py', 'if not isinstance(name, str) or not FILE_NAME.match(name):', 'if False:', 'publish_queue_test'),
    ('publish: an empty draft is accepted', FILES, 'publish_queue.py', 'or os.path.getsize(path) == 0', 'or False', 'publish_queue_test'),
    ('publish: a huge draft is accepted', FILES, 'publish_queue.py', 'if os.path.getsize(path) > MAX_BYTES:', 'if False:', 'publish_queue_test'),
    ('publish: runs without a script', FILES, 'publish_queue.py', 'if not SCRIPT or not os.path.isfile(SCRIPT):', 'if False:', 'publish_queue_test'),
    ('publish: the script is not told when the thread was read', FILES, 'publish_queue.py', '"--seen", now()]', ']', 'publish_queue_test'),
    ('publish: files are opened following links', FILES, 'publish_queue.py', 'os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK', 'os.O_RDONLY | os.O_NONBLOCK', 'publish_queue_test'),
    ('publish: files are opened blocking', FILES, 'publish_queue.py', 'os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK', 'os.O_RDONLY | os.O_NOFOLLOW', 'publish_queue_test'),
    ('publish: non-regular files allowed', FILES, 'publish_queue.py', 'if not stat.S_ISREG(os.fstat(f.fileno()).st_mode):', 'if False:', 'publish_queue_test'),
    ('publish: a job that is not an object is accepted', FILES, 'publish_queue.py', '        if not isinstance(job, dict):\n            raise Refused', '        if False:\n            raise Refused', 'publish_queue_test'),
    ('publish: a symlinked pending entry is left in place', FILES, 'publish_queue.py', '        if os.path.islink(job_dir):\n            os.unlink(job_dir)', '        if False:\n            os.unlink(job_dir)', 'publish_queue_test'),
    ('publish: an unsettled job keeps its READY marker', FILES, 'publish_queue.py', '                    os.remove(os.path.join(job_dir, "READY"))', '                    pass', 'publish_queue_test'),
    ('publish: the staging copy stays', FILES, 'publish_queue.py', '    finally:\n        shutil.rmtree(copy, ignore_errors=True)\n    return', '    finally:\n        pass\n    return', 'publish_queue_test'),
    ('audit: bytes that are not UTF-8 stop the audit', FILES, 'audit.py', 'encoding="utf-8", errors="replace"', 'encoding="utf-8"', 'audit_test'),
    ('audit: lines that are not objects stop the audit', FILES, 'audit.py', '        if isinstance(row, dict):\n            rows.append(row)', '        rows.append(row)', 'audit_test'),
    ('audit: a message that is not an object stops the audit', FILES, 'audit.py', 'content = message.get("content") if isinstance(message, dict) else None', 'content = message.get("content")', 'audit_test'),
    ('render: managed hooks are not exclusive', TEMPLATES, 'managed-settings.json.j2', "'allowManagedHooksOnly': true", "'allowManagedHooksOnly': false", 'render_test'),
    ('render: managed settings have no PermissionRequest hook', TEMPLATES, 'managed-settings.json.j2', "'PermissionRequest': [", "'PermissionRequestX': [", 'render_test'),
    ('render: managed settings have no PreToolUse hook', TEMPLATES, 'managed-settings.json.j2', "'PreToolUse': [", "'PreToolUseX': [", 'render_test'),
    ('render: managed settings do not archive transcripts', TEMPLATES, 'managed-settings.json.j2', "'SessionEnd': [", "'SessionEndX': [", 'render_test'),
    ('render: managed settings have no Stop hook', TEMPLATES, 'managed-settings.json.j2', "'Stop': [", "'StopX': [", 'render_test'),
    ('render: managed settings lose the audit dir', TEMPLATES, 'managed-settings.json.j2', "'SESSION_AUDIT_DIR'", "'SESSION_AUDIT_DIRX'", 'render_test'),
    ('render: a profile brings its own hooks', TEMPLATES, 'claude-settings.json.j2', "  'env': {\n    'DISABLE_AUTOUPDATER'", "  'hooks': {'Stop': []},\n  'env': {\n    'DISABLE_AUTOUPDATER'", 'render_test'),
    ('render: profile asks instead of denying', TEMPLATES, 'claude-settings.json.j2', "'defaultMode': 'dontAsk'", "'defaultMode': 'default'", 'render_test'),
    ('render: the apply credentials are readable', TEMPLATES, 'claude-settings.json.j2', "      'Read(//etc/' ~ foundry_prefix ~ '/**)',\n", '', 'render_test'),
    ('render: sessions may run basecamp', TEMPLATES, 'claude-settings.json.j2', "      'Bash(basecamp:*)',\n", '', 'render_test'),
    ('render: sessions may write memory', TEMPLATES, 'claude-settings.json.j2', "      'Write(//' ~ foundry_root[1:] ~ '/home/*/.claude/projects/**)',\n", '', 'render_test'),
    ('render: sessions may edit memory', TEMPLATES, 'claude-settings.json.j2', "      'Edit(//' ~ foundry_root[1:] ~ '/home/*/.claude/projects/**)',\n", '', 'render_test'),
    ('render: sessions may edit their own settings', TEMPLATES, 'claude-settings.json.j2', "      'Edit(//' ~ foundry_root[1:] ~ '/home/*/.claude/settings*.json)',\n", '', 'render_test'),
    ('render: sessions may write the shared hooks', TEMPLATES, 'claude-settings.json.j2', "      'Write(//' ~ foundry_harness_opt[1:] ~ '/**)',\n", '', 'render_test'),
    ('render: the audit role may run a shell', ROLE, 'defaults/main.yml', '    allow: [Read, Glob, Grep, Skill, mcp__cac]', '    allow: [Read, Glob, Grep, Bash, Skill, mcp__cac]', 'render_test'),
    ('render: the audit role may write', ROLE, 'defaults/main.yml', '    allow: [Read, Glob, Grep, Skill, mcp__cac]', '    allow: [Read, Glob, Grep, Write, Skill, mcp__cac]', 'render_test'),
    ('render: the audit runs as an orchestrator', FILES, 'audit-run', 'claude" audit -p', 'claude" orchestrator -p', 'render_test'),
    ('render: the publish service runs as root', TEMPLATES, 'publish.service.j2', 'User={{ foundry_harness_publish_user }}', 'User=root', 'render_test'),
    ('render: the publish service is not sandboxed', TEMPLATES, 'publish.service.j2', 'ProtectSystem=strict\n', '', 'render_test'),
    ('render: the publish service reads no credentials', TEMPLATES, 'publish.service.j2', 'EnvironmentFile=-{{ foundry_harness_publish_env_file }}\n', '', 'render_test'),
    ('render: the apply runner does not use the pglast venv', TEMPLATES, 'apply.service.j2', 'ExecStart={{ foundry_harness_apply_home }}/venv/bin/python', 'ExecStart=/usr/bin/python3', 'render_test'),
    ('render: pglast pin drifts from the tests', ROLE, 'defaults/main.yml', 'foundry_harness_pglast_version: "8.9"', 'foundry_harness_pglast_version: "8.8"', 'render_test'),
    ('render: the apply service does not know the server binaries', TEMPLATES, 'apply.service.j2', 'Environment=SESSION_PG_BIN=', 'Environment=SESSION_PG_BINX=', 'render_test'),
    ('render: policy loses the question rule', FILES, 'policy.md', 'needs only the recent lookup', 'needs a lookup', 'render_test'),
    ('render: policy loses the threat model', FILES, 'policy.md', '## What the guard is for', '## Guard', 'render_test'),
    ('render: policy loses the publish rule', FILES, 'policy.md', 'A session holds no Basecamp login.', 'Sessions may hold a Basecamp login.', 'render_test'),
    ("audit: window ignored", FILES, "audit.py", "recent = at is not None and at >= since", "recent = True", "audit_test"),
    ("audit: unrelated questions counted", FILES, "audit.py", "MIN_KEYWORDS, MIN_OVERLAP = 3, 0.6", "MIN_KEYWORDS, MIN_OVERLAP = 0, 0.0", "audit_test"),
    ("audit: «ya te dije» not recognised", FILES, "audit.py", 'ALREADY_TOLD = re.compile(r"ya te (?:lo )?dije|', 'ALREADY_TOLD = re.compile(r"NEVER|', "audit_test"),
    ("audit: rejections not counted", FILES, "audit.py", 'answer.get("approved") is False or answer.get("works") is False', "False", "audit_test"),
    ("audit: withdrawals not counted", FILES, "audit.py", 'if r.get("status") == "withdrawn":', "if False:", "audit_test"),
    ("audit: old requests counted", FILES, "audit.py", "if at is None or at < since:\n            continue\n        item", "if at is None:\n            continue\n        item", "audit_test"),
    ("audit: FALLA not recognised", FILES, "audit.py", "VERDICT_FAIL = re.compile(r\"^\\s*(?:veredicto|verdict)\\s*:\\s*(?:falla|fail)\\b\"", "VERDICT_FAIL = re.compile(r\"^NEVER\"", "audit_test"),
    ("audit: causes not grouped", FILES, "audit.py", 'dict(where, cause=snippet(cause.group(1), 80).lower() if cause else "unspecified")', 'dict(where, cause="unspecified")', "audit_test"),
    ("audit: usage limit not recognised", FILES, "audit.py", 'USAGE_LIMIT = re.compile(r"usage limit reached|', 'USAGE_LIMIT = re.compile(r"NEVER|', "audit_test"),
    ("audit: any move to in_progress is a retraction", FILES, "audit.py", "elif status in OPEN_STATES and task in done_tasks:", "elif status in OPEN_STATES:", "audit_test"),
    ("audit: reopen words without a done claim count", FILES, "audit.py", "if recent and done_claimed and REOPENED.search(text):", "if recent and REOPENED.search(text):", "audit_test"),
    ("audit: denials not grouped by rule", FILES, "audit.py", 'dict(d, rule=d.get("rule") or d.get("reason", "unknown"))', 'dict(d, rule="all")', "audit_test"),
    ("audit: old denials counted", FILES, "audit.py", "if (parse_time(d.get(\"at\")) or 0) >= since]", "if True]", "audit_test"),
    ("render: policy missing from CLAUDE.md", TEMPLATES, "CLAUDE.md.j2", "{{ lookup('ansible.builtin.file', 'policy.md') }}", "", "render_test"),
    ("render: policy missing from the round prompt", TEMPLATES, "round.md.j2", "{{ lookup('ansible.builtin.file', 'policy.md') }}", "", "render_test"),
    ("render: profile asks instead of denying", TEMPLATES, "claude-settings.json.j2", "'defaultMode': 'dontAsk'", "'defaultMode': 'default'", "render_test"),
    ("render: reviewers may run any shell command", ROLE, "defaults/main.yml", '      - "Bash(git diff:*)"\n', "      - Bash\n", "render_test"),
    ("render: router starts without the token", TEMPLATES, "router.service.j2", "ConditionPathExists=%h/{{ foundry_harness_token_rel }}\n", "", "render_test"),
    ("render: listener starts without the token", TEMPLATES, "cac-listen.service.j2", "ConditionPathExists=%h/{{ foundry_harness_token_rel }}\n", "", "render_test"),
    ("render: round starts without the token", TEMPLATES, "round.service.j2", "ConditionPathExists=%h/{{ foundry_harness_token_rel }}\n", "", "render_test"),
    ("render: audit starts without the token", TEMPLATES, "audit.service.j2", "ConditionPathExists=%h/{{ foundry_harness_token_rel }}\n", "", "render_test"),
    ("render: outbox starts without the token", TEMPLATES, "outbox.service.j2", "ConditionPathExists=%h/{{ foundry_harness_token_rel }}\n", "", "render_test"),
    ("render: token watch does not start the target", TEMPLATES, "token.path.j2", "Unit={{ foundry_prefix }}-harness.target", "Unit={{ foundry_prefix }}-router.service", "render_test"),
    ("render: commits not signed by default", TEMPLATES, "gitconfig.j2", "gpgsign = true\n[tag]", "gpgsign = false\n[tag]", "render_test"),
    ("render: apply service not sandboxed", TEMPLATES, "apply.service.j2", "ProtectSystem=strict\n", "", "render_test"),
    ("render: apply service runs as a session user", TEMPLATES, "apply.service.j2", "User={{ foundry_harness_apply_user }}", "User=root", "render_test"),
    ("render: audit prompt may edit", FILES, "audit.md", "only proposals", "proposals", "render_test"),
    ("render: policy drops the exceptions", FILES, "policy.md", "5. accounts only TCG can open", "5. accounts", "render_test"),
    ('guard: a question to TCG needs no reason', FILES, 'guard.py', 'and reason_named(tool_input) is None:', 'and False:', 'guard_test'),
    ('guard: any reason text is accepted', FILES, 'guard.py', '    return None\n\n\ndef goes_to_tcg', "    return 'any'\n\n\ndef goes_to_tcg", 'guard_test'),
    ('guard: money is not an allowed reason', FILES, 'guard.py', '    "money": re.compile(r"\\bmoney\\b|\\bpay(?:ment|s|ing)?\\b|\\bspend|dinero|pago|gasto", re.I),\n', '', 'guard_test'),
    ('guard: deleting data is not an allowed reason', FILES, 'guard.py', '    "deleting-client-data": re.compile(r"delet|erase|borrar|elimin", re.I),\n', '', 'guard_test'),
    ('guard: account is not an allowed reason', FILES, 'guard.py', '    "account-or-access": re.compile(r"\\baccounts?\\b|\\baccess|cuenta|acceso", re.I),\n', '', 'guard_test'),
    ('guard: approve_message is not checked for questions', FILES, 'guard.py', '    if tool == "mcp__cac__approve_message":\n        return True\n', '', 'guard_test'),
    ('guard: requests to TCG are not checked for questions', FILES, 'guard.py', '    return any(TCG_DESTINATION.search(str(tool_input.get(k, ""))) for k in DESTINATION_KEYS)', '    return False', 'guard_test'),
    ('guard: every request counts as going to TCG', FILES, 'guard.py', '    return any(TCG_DESTINATION.search(str(tool_input.get(k, ""))) for k in DESTINATION_KEYS)', '    return True', 'guard_test'),
    ('guard: a question mark in a link is a question', FILES, 'guard.py', 'QUESTION.search(URL.sub("", text))', 'QUESTION.search(text)', 'guard_test'),
    ('guard: the inverted question mark is not a question', FILES, 'guard.py', 'QUESTION = re.compile(r"[?\\u00bf]")', 'QUESTION = re.compile(r"[?]")', 'guard_test'),
    ('guard: the question rule runs before the lookup rule', FILES, 'guard.py', '        if not looked_first(transcript_path, now):', "        if goes_to_tcg(tool, tool_input) and asks_the_client(draft_text(tool_input)) and reason_named(tool_input) is None:\n            return 'question-to-client', CLIENT_RULE\n        if not looked_first(transcript_path, now):", 'guard_test'),
    ('audit: questions to the client are not counted', FILES, 'audit.py', '                    if asks_the_client(draft):', '                    if False:', 'audit_test'),
    ('audit: questions are all counted under one reason', FILES, 'audit.py', 'reason=reason_of(context.get("why") if isinstance(context, dict) else None)', 'reason="none"', 'audit_test'),
    ('audit: old questions are counted', FILES, 'audit.py', 'elif name == "mcp__cac__approve_message" and recent:', 'elif name == "mcp__cac__approve_message":', 'audit_test'),
    ('audit: published drafts are not read', FILES, 'audit.py', '        found["client_questions"] += scan_published(published, since)', '        pass', 'audit_test'),
    ('audit: old published drafts are counted', FILES, 'audit.py', 'if os.path.getmtime(path) < since:', 'if False:', 'audit_test'),
    ('audit: links count as questions', FILES, 'audit.py', 'QUESTION.search(URL.sub("", text))', 'QUESTION.search(text)', 'audit_test'),
    ('render: policy loses the TCG rule', FILES, 'policy.md', 'A message to TCG never asks for decisions', 'A message to TCG may ask', 'render_test'),
    ('render: the check ignores a service-account token in a session file', PLAYBOOKS, 'foundry-harness-verify.yml', 'bad += 1 if re.search(r"^(?:export\\s+)?OP_SERVICE_ACCOUNT_TOKEN=", text, re.M) else 0', 'bad += 0', 'render_test'),
    ('render: the check ignores the full-access reference in a session file', PLAYBOOKS, 'foundry-harness-verify.yml', 'bad += 1 if re.search(r"^(?:export\\s+)?FULL_ACCESS_OP_REF=", text, re.M) else 0', 'bad += 0', 'render_test'),
    ('render: the check ignores a service-account token as a Claude token', PLAYBOOKS, 'foundry-harness-verify.yml', 'bad += 1 if text.startswith("ops_") or "op://" in text else 0', 'bad += 0', 'render_test'),
    ('render: a token for a non-user is accepted', FILES, '../tasks/prefix.yml', "      - foundry_harness_claude_tokens.keys() | difference(foundry_harness_users) | length == 0\n", "", 'render_test'),
    ('render: an entry without an item is accepted', FILES, '../tasks/prefix.yml', "      - foundry_harness_claude_tokens.values() | selectattr('item', 'defined') | list | length == foundry_harness_claude_tokens | length\n", "", 'render_test'),
    ('render: the full-access item is accepted for a session', FILES, '../tasks/prefix.yml', "      - foundry_harness_claude_tokens.values() | map(attribute='item') | select('search', '(?i)full.?access') | list | length == 0\n", "", 'render_test'),
    ('render: a service-account token is accepted for the publish user', FILES, '../tasks/prefix.yml', "      - foundry_harness_publish_env.keys() | select('search', '(?i)^OP_|SERVICE_ACCOUNT') | list | length == 0\n", "", 'render_test'),
    ('prod-apply: any user may run the script', FILES, 'prod-apply.sh', 'if [ -e "$required_user_file" ] && [', 'if false && [', 'prod_apply_test'),
    ('prod-deploy-fn: any user may run the script', FILES, 'prod-deploy-fn.sh', 'if [ -e "$required_user_file" ] && [', 'if false && [', 'prod_apply_test'),
]


def interpreter(tmp):
    probe = subprocess.run([sys.executable, "-c", "import pglast"], capture_output=True)
    return sys.executable if probe.returncode == 0 else os.path.join(tmp, "venv", "bin", "python")


def main(argv):
    only = argv[1] if len(argv) > 1 else ""
    env = dict(os.environ, TMPDIR=os.path.join(ROLE, "../../../../../.tmp"))
    os.makedirs(env["TMPDIR"], exist_ok=True)
    global PYTHON
    PYTHON = interpreter(env["TMPDIR"])
    bad = []
    ran = 0
    for name, directory, file, old, new, module in M:
        if only not in name:
            continue
        path = os.path.join(directory, file)
        with open(path) as f:
            original = f.read()
        if original.count(old) < 1:
            print("NOT APPLIED  %s" % name)
            bad.append(name)
            continue
        ran += 1
        try:
            with open(path, "w") as f:
                f.write(original.replace(old, new, 1))
            try:
                res = subprocess.run([PYTHON, "-W", "ignore", "-m", "unittest", module], cwd=FILES, env=env, capture_output=True, text=True, timeout=300)
            except subprocess.TimeoutExpired:
                res = type("R", (), {"returncode": 1})()
        finally:
            with open(path, "w") as f:
                f.write(original)
        if res.returncode == 0:
            print("SURVIVED     %s" % name)
            bad.append(name)
        else:
            print("red          %s" % name)
    print("%d mutations run, %d problems" % (ran, len(bad)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
