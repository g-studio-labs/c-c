"""Runs the packages sessions leave in the apply queue, as the apply user.

A session writes pending/<id>/ (job.json plus the package) and creates READY last.
This service is the only process that reaches prod-apply.sh and prod-deploy-fn.sh,
and so the only one that sees the full-access key. A job it cannot validate is
moved to failed/ without running anything. The package is copied to a private
staging directory first (no symlink, no special file), so what is validated is
what runs.

job.json  {"kind": "sql", "ref": "<project ref>", "task": "<cac ref>", "mode": "apply|restore|restore-auto", "stamp": "<restore-auto only>", "migrations": "<subdir, optional>"}
          {"kind": "fn", "ref": ..., "task": ..., "function": "<slug>", "source": "<subdir>", "mode": "deploy|dry-run"}
          {"kind": "fn", "ref": ..., "task": ..., "function": "<slug>", "mode": "restore", "backup": "<stamp>-v<version>"}

An sql apply package carries dry-run.sql (or ensayo.sql), apply.sql, restore.sql and verify.sql. apply.sql holds no
transaction control (the runner wraps the file in one), saves into dwit_backup.* the rows it can lose and the
previous definition of every function, view, policy and trigger it replaces or drops, and never drops, truncates or
empties a live table: sqlcheck.py decides that on the parse tree. When the package brings the repo's migrations
(supabase/migrations, or job["migrations"]; its .sql files must equal, byte for byte, the runner's own copy of the repo's folder
for the project ref, SESSION_REPO_MIGRATIONS/<ref>/, or the package is refused), ensayo.py also rehearses dry-run.sql, apply.sql twice and verify.sql on a
disposable Postgres, in the ensayo service when SESSION_ENSAYO_SOCKET names it; without them the log line says
ensayo=static-only.

The runner also copies into dwit_backup.auto_<stamp>_* every table apply.sql changes, in the first apply's own
transaction, and proves it in the ensayo (autobackup.py). A restore-auto job (mode restore-auto, stamp from the apply's
log line) puts those rows back from a list only the apply user can write.

Threat model: a well-meaning model's mistakes, not an adversary. The barrier is the apply user and its credentials.
"""

import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time

# The units run `python -I`, which leaves the script's own directory (root-owned) off sys.path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import autobackup  # noqa: E402
import ensayo  # noqa: E402
import sqlcheck  # noqa: E402

QUEUE = os.environ.get("SESSION_APPLY_QUEUE", "")
SCRIPTS = os.environ.get("SESSION_APPLY_SCRIPTS", "")
STAGE = os.environ.get("SESSION_APPLY_STAGE", "")
AUTO_HOME = os.environ.get("PROD_APPLY_HOME", "")
# The real repo's supabase/migrations, one folder per project ref (<root>/<ref>/), kept by the apply user: a session cannot write it.
REPO_MIGRATIONS = os.environ.get("SESSION_REPO_MIGRATIONS", "")
# On a host the ensayo is its own service (no credentials, no network); without it, it runs in this process.
ENSAYO_SOCKET = os.environ.get("SESSION_ENSAYO_SOCKET", "")
RUNNER_FILES = ("auto-backup.sql", "auto-size.sql", "restore-auto.sql")
MODES = {"sql": {"apply", "restore", "restore-auto"}, "fn": {"deploy", "dry-run", "restore"}}
REHEARSALS = ("dry-run.sql", "ensayo.sql")
CHANGE_FILE = {"apply": "apply.sql", "restore": "restore.sql"}
# Files git, npm and yarn read from the directory they run in, and run commands from.
TOOL_CONFIG = {".git", ".gitattributes", ".gitmodules", ".gitconfig", ".npmrc", ".yarnrc", ".yarnrc.yml"}
GIT_DIR_MARKS = {"HEAD", "objects", "refs"}
BACKUP_NAME = re.compile(r"\d{8}T\d{6}Z-v[0-9a-z]+")


class Refused(Exception):
    pass


def nonempty(path):
    try:
        st = os.lstat(path)
    except OSError:
        return False
    return stat.S_ISREG(st.st_mode) and st.st_size > 0


def migrations_of(job_dir, job):
    rel = job.get("migrations")
    if rel:
        # Only the repo's own folder: any other could hold just the tables apply.sql touches, not the real schema.
        if str(rel).strip("/") != "supabase/migrations":
            raise Refused("migrations must be supabase/migrations, the repo's own folder")
        path = inside(job_dir, str(rel))
        if not os.path.isdir(path):
            raise Refused("migrations is not a directory")
        return path
    default = os.path.join(job_dir, "supabase", "migrations")
    return default if os.path.isdir(default) else None


def sql_files(folder):
    out = {}
    for name in sorted(os.listdir(folder)):
        path = os.path.join(folder, name)
        if name.endswith(".sql") and os.path.isfile(path) and not os.path.islink(path):
            with open(path, "rb") as f:
                out[name] = f.read()
    return out


def repo_mismatch(migrations, ref):
    """Why the package's migrations are not the repo's: the folder must hold exactly the .sql files of the real repo's
    supabase/migrations (the runner's own copy for this project ref), byte for byte. A hand-made folder with only the
    tables apply.sql touches is therefore refused, whatever it creates."""
    if not REPO_MIGRATIONS or not re.fullmatch(r"[a-z0-9]{20}", str(ref)):
        return "the runner has no copy of the repo's migrations to compare with"
    real = os.path.join(REPO_MIGRATIONS, str(ref))
    if os.path.islink(real) or not os.path.isdir(real):
        return "the runner has no copy of the repo's migrations for this project"
    expected = sql_files(real)
    if not expected:
        return "the runner's copy of the repo's migrations is empty"
    got = sql_files(migrations)
    missing = sorted(set(expected) - set(got))
    extra = sorted(set(got) - set(expected))
    changed = sorted(n for n in expected if n in got and expected[n] != got[n])
    parts = ["%s: %s" % (label, ", ".join(names[:5])) for label, names in (("missing", missing), ("not in the repo", extra), ("differs from the repo", changed)) if names]
    return "; ".join(parts)


def schema_gaps(migrations, text):
    """Tables apply.sql writes or alters (outside dwit_backup) that neither it nor the migrations create: the folder does not bring
    the schema apply.sql runs on, so the ensayo would not be the rehearsal of the real database."""
    created = set()
    for name in sorted(os.listdir(migrations)):
        if name.endswith(".sql"):
            with open(os.path.join(migrations, name), encoding="utf-8") as f:
                created.update(autobackup.relations(f.read())[2])
    written, _, own = autobackup.relations(text)
    return ["%s.%s" % rel for rel in written if rel not in created and rel not in own]


def check_sql_package(job_dir, job, mode, plans=None):
    """Refuses a package that breaks the protocol. Returns how it was rehearsed: static-only or dynamic. A restore is a
    change like any other (rev-cc7b): restore.sql goes through the same check, backup and ensayo as apply.sql."""
    if mode == "restore-auto":
        return "restore-auto"
    change = CHANGE_FILE[mode]
    needed = ["apply.sql", "restore.sql", "verify.sql"] if mode == "apply" else ["restore.sql", "verify.sql"]
    for name in needed:
        if not nonempty(os.path.join(job_dir, name)):
            raise Refused("missing-%s: %s is missing or empty" % (name.split(".")[0], name))
    if not any(nonempty(os.path.join(job_dir, name)) for name in REHEARSALS):
        raise Refused("missing-dry-run: the package needs dry-run.sql (or ensayo.sql)")
    try:
        with open(os.path.join(job_dir, change), encoding="utf-8") as f:
            text = f.read()
        reasons = sqlcheck.check_apply_sql(text)
    except UnicodeDecodeError:
        raise Refused("parse-error: %s is not UTF-8" % change)
    except Exception as err:
        raise Refused("check-error: the static check could not run (%s: %s)" % (type(err).__name__, str(err)[:120]))
    if reasons:
        raise Refused("; ".join(reasons if change == "apply.sql" else ["%s: %s" % (change, r) for r in reasons]))
    migrations = migrations_of(job_dir, job)
    if migrations:
        try:
            mismatch = repo_mismatch(migrations, job.get("ref"))
        except Exception as err:
            raise Refused("check-error: the repo's migrations could not be read (%s: %s)" % (type(err).__name__, str(err)[:120]))
        if mismatch:
            raise Refused("migrations-not-the-repo's: %s" % mismatch)
        try:
            gaps = schema_gaps(migrations, text)
        except UnicodeDecodeError:
            raise Refused("parse-error: a migration is not UTF-8")
        except Exception as err:
            raise Refused("check-error: the migrations could not be read (%s: %s)" % (type(err).__name__, str(err)[:120]))
        if gaps:
            raise Refused("migrations-incomplete: %s changes %s, which supabase/migrations does not create: the folder is not the repo's schema"
                          % (change, ", ".join(gaps)))
    try:
        plan = autobackup.plan(text, time.strftime("%Y%m%d%H%M%S", time.gmtime()))
        if plans is not None:
            plans["auto"] = plan
        if ENSAYO_SOCKET:
            result = ensayo.rehearse_via(ENSAYO_SOCKET, job_dir, migrations, plan=plan, change=change)
        else:
            result = ensayo.rehearse(job_dir, migrations, base=STAGE or None, plan=plan, change=change)
    except ensayo.EnsayoError as err:
        raise Refused("ensayo-error: %s" % err)
    if result["reasons"]:
        raise Refused("; ".join(result["reasons"]))
    if result["mode"] != "dynamic" and sqlcheck.needs_ensayo(text):
        raise Refused("needs-migrations: %s changes the schema, and only the ensayo on the repo's migrations (supabase/migrations or "
                      "job.migrations) shows what that does to the objects around it" % change)
    return result["mode"]


PATH_KEYS = ("import_map", "entrypoint", "static_files")
ENV_REFERENCE = re.compile(rb"env\s*\(", re.I)
ENV_REFUSAL = "supabase/config.toml has an env( reference: the CLI would read the runner's environment"


def toml_texts(node):
    """Every key and every string of a parsed TOML document."""
    if isinstance(node, dict):
        for key, value in node.items():
            yield str(key)
            yield from toml_texts(value)
    elif isinstance(node, list):
        for value in node:
            yield from toml_texts(value)
    elif isinstance(node, str):
        yield node


def check_function_config(source):
    """The CLI uploads whatever supabase/config.toml points at: every path of [functions.*] must stay inside the package."""
    path = os.path.join(source, "supabase", "config.toml")
    if not os.path.isfile(path):
        return
    try:
        import tomllib

        with open(path, "rb") as f:
            raw = f.read()
        # The CLI replaces env(NAME) with the runner's environment in any text field and echoes it in its errors. The raw
        # bytes are scanned first (comments, odd quoting) and then every decoded key and string (TOML escapes decode to env().
        if ENV_REFERENCE.search(raw):
            raise Refused(ENV_REFUSAL)
        config = tomllib.loads(raw.decode("utf-8"))
        if any(ENV_REFERENCE.search(text.encode("utf-8", "surrogatepass")) for text in toml_texts(config)):
            raise Refused(ENV_REFUSAL)
    except ImportError:
        raise Refused("cannot read supabase/config.toml here (no TOML parser): refused")
    except (OSError, ValueError) as err:
        raise Refused("supabase/config.toml is not readable TOML: %s" % type(err).__name__)
    base = os.path.join(os.path.realpath(source), "supabase")
    root = os.path.realpath(source)
    for name, section in (config.get("functions") or {}).items():
        if not isinstance(section, dict):
            continue
        for key in PATH_KEYS:
            value = section.get(key)
            values = value if isinstance(value, list) else [value]
            for item in values:
                if item is None:
                    continue
                if not isinstance(item, str) or os.path.isabs(item) or os.path.commonpath([root, os.path.normpath(os.path.join(base, item))]) != root:
                    raise Refused("functions.%s.%s points outside the package: %s" % (name, key, str(item)[:80]))


def inside(root, rel):
    path = os.path.realpath(os.path.join(root, rel))
    if os.path.commonpath([os.path.realpath(root), path]) != os.path.realpath(root):
        raise Refused("path leaves the job directory: %s" % rel)
    return path


def writable_by_others(dirs, tree):
    """The first path among dirs and everything under tree that is not this user's or that group or others can write
    (with an ACL the group bits are its mask, so they cover every extra entry too)."""
    paths = list(dirs) + [tree]
    for root, subdirs, files in os.walk(tree):
        paths += [os.path.join(root, n) for n in subdirs + files]
    for path in paths:
        st = os.lstat(path)
        if st.st_uid != os.getuid() or st.st_mode & 0o022:
            return path
    return ""


def manifest_path(stamp):
    return os.path.join(AUTO_HOME, "auto", "%s.json" % stamp)


def write_runner_files(job_dir, plan):
    """The backup and restore SQL are the runner's own: whatever a session left under those names is replaced."""
    for name, text in zip(RUNNER_FILES, (plan["backup"], plan["size"], plan["restore"])):
        with open(os.path.join(job_dir, name), "w", encoding="utf-8") as f:
            f.write(text)


def command(job_dir, job):
    """argv for the script, how the package was rehearsed, and the environment the runner adds."""
    kind = job.get("kind")
    if kind not in MODES:
        raise Refused("unknown kind")
    mode = job.get("mode") or ("apply" if kind == "sql" else "deploy")
    if mode not in MODES[kind]:
        raise Refused("unknown mode for %s: %s" % (kind, mode))
    if not re.fullmatch(r"[a-z]{20}", str(job.get("ref", ""))):
        raise Refused("ref is not a project ref")
    if not re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*-\d+", str(job.get("task", ""))):
        raise Refused("task is not a cac ref")
    if kind == "sql":
        plans = {}
        rehearsed = check_sql_package(job_dir, job, mode, plans)
        argv = [os.path.join(SCRIPTS, "prod-apply.sh"), job["ref"], job_dir, job["task"]]
        env = {}
        if mode == "restore-auto":
            stamp = str(job.get("stamp", ""))
            if not autobackup.STAMP.fullmatch(stamp):
                raise Refused("stamp is not an automatic-backup stamp")
            try:
                with open(manifest_path(stamp), encoding="utf-8") as f:
                    plan = autobackup.manifest_plan(json.load(f)["tables"], stamp)
            except (OSError, ValueError, KeyError, TypeError):
                raise Refused("no automatic backup with stamp %s" % stamp)
            write_runner_files(job_dir, plan)
        else:
            plan = plans["auto"]
            write_runner_files(job_dir, plan)
            try:
                os.makedirs(os.path.dirname(manifest_path(plan["stamp"])), mode=0o700, exist_ok=True)
                with open(manifest_path(plan["stamp"]), "w", encoding="utf-8") as f:
                    json.dump({"tables": plan["tables"], "task": job["task"]}, f)
            except OSError as err:
                raise Refused("cannot save the automatic-backup list: %s" % err.strerror)
            env["PROD_APPLY_AUTO_STAMP"] = plan["stamp"]
        return argv + ([] if mode == "apply" else [mode]), rehearsed, env
    if not re.fullmatch(r"[a-z0-9_-]+", str(job.get("function", ""))):
        raise Refused("function is not a slug")
    if mode == "restore":
        # Only a backup prod-deploy-fn.sh took itself: a directory from the package could delete a live function.
        backup = str(job.get("backup", ""))
        if not BACKUP_NAME.fullmatch(backup):
            raise Refused("backup is not the name of a function backup (<stamp>-v<version>)")
        source = os.path.join(AUTO_HOME, "backups", job["ref"], job["function"], backup)
        if not AUTO_HOME or not os.path.isfile(os.path.join(source, "meta.json")):
            raise Refused("no backup %s of %s" % (backup, job["function"]))
        shared = writable_by_others([os.path.join(AUTO_HOME, "backups"), os.path.dirname(os.path.dirname(source)), os.path.dirname(source)], source)
        if shared:
            raise Refused("others can write the backup (%s): only a backup no session can change is restored" % shared)
    else:
        source = inside(job_dir, str(job.get("source", "")))
        if not os.path.isdir(source):
            raise Refused("source is not a directory")
        check_function_config(source)
    return [os.path.join(SCRIPTS, "prod-deploy-fn.sh"), job["ref"], job["function"], source, job["task"], mode], "not-sql", {}


def record_result(job_dir, job, status, rehearsed, extra, reason=""):
    """One JSON file per job in the apply user's results directory. outbox.py turns it into a cac comment on the task and
    a notice; the apply user holds no cac token, so a cac outage only delays that, and a record nobody published is
    something foundry-harness-verify.yml reports."""
    job = job if isinstance(job, dict) else {}
    record = {
        "at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "job": os.path.basename(job_dir),
        "kind": str(job.get("kind", "unknown")),
        "mode": str(job.get("mode") or ("apply" if job.get("kind") == "sql" else "deploy")),
        "task": str(job.get("task", "")),
        "ref": str(job.get("ref", "")),
        "function": str(job.get("function", "")),
        "status": status,
        "ensayo": rehearsed,
        "auto_backup": extra.get("PROD_APPLY_AUTO_STAMP", str(job.get("stamp", "")) if job.get("mode") == "restore-auto" else ""),
        "reason": reason[:300],
    }
    if not AUTO_HOME:
        return
    try:
        # Explicit modes: under the shared tree's default ACL the umask does not apply.
        os.makedirs(os.path.join(AUTO_HOME, "results"), mode=0o750, exist_ok=True)
        name = "%s-%s.json" % (time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()), re.sub(r"[^A-Za-z0-9_.-]", "_", record["job"]))
        fd = os.open(os.path.join(AUTO_HOME, "results", name), os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o640)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(record, f)
    except OSError:
        pass


def settle(job_dir, status, text, copy=None):
    """The record is a new directory of the runner's own in done/ or failed/, never the session's: nothing is written
    into the session's directory (a result.txt it links elsewhere would overwrite what the runner can write), and that
    directory is then removed. What ran (the staged copy) is kept beside the result, closed to the group."""
    target = os.path.join(QUEUE, "done" if status == "ok" else "failed")
    os.makedirs(target, mode=0o750, exist_ok=True)
    name = "%s-%s" % (time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()), os.path.basename(job_dir))
    where, n = os.path.join(target, name), 1
    while True:
        try:
            os.mkdir(where, 0o750)
            break
        except FileExistsError:
            n += 1
            where = os.path.join(target, "%s-%d" % (name, n))
    # Explicit modes: under the shared tree's default ACL the umask does not apply, the mode given here is the limit.
    try:
        if copy:
            keep(copy, os.path.join(where, "package"))
        fd = os.open(os.path.join(where, "result.txt"), os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o640)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(text)
    except OSError:
        pass
    discard(job_dir)
    return where


def keep(src, dst):
    """The runner's own copy of its staged tree (regular files only), closed to the group even under a default ACL."""
    os.mkdir(dst, 0o750)
    for entry in os.scandir(src):
        target = os.path.join(dst, entry.name)
        if entry.is_symlink():
            continue
        if entry.is_dir(follow_symlinks=False):
            keep(entry.path, target)
        else:
            fd = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o640)
            with os.fdopen(fd, "wb") as out, open(entry.path, "rb") as f:
                shutil.copyfileobj(f, out)


def discard(job_dir):
    """Moves the session's directory into the runner's private stage first, so nothing in it is reached by a path a
    session can swap, then removes it. When it cannot be removed the job loses its READY and the error surfaces."""
    gone = None
    try:
        base = STAGE or os.path.join(QUEUE, ".stage")
        os.makedirs(base, mode=0o700, exist_ok=True)
        gone = tempfile.mkdtemp(prefix="gone-", dir=base)
        os.rename(job_dir, os.path.join(gone, "job"))
    except OSError:
        try:
            shutil.rmtree(job_dir)
        except OSError:
            pass
    if gone:
        try:
            shutil.rmtree(gone, ignore_errors=True)
        except OSError:
            pass
    if os.path.lexists(job_dir):
        try:
            os.remove(os.path.join(job_dir, "READY"))
        except OSError:
            pass
        raise OSError("cannot remove %s" % job_dir)


def copy_tree(src, dst):
    """Regular files and directories only, with one link to one name, opened without following links (the directory
    itself too, and everything below it by descriptor): a link, a pipe, a socket or a device is refused."""
    try:
        dfd = os.open(src, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except OSError:
        raise Refused("cannot open the job directory without following links")
    try:
        _copy_fd(dfd, src, dst)
    finally:
        os.close(dfd)


def _copy_fd(dfd, src, dst):
    os.makedirs(dst, mode=0o700, exist_ok=True)
    with os.scandir(dfd) as scan:
        entries = list(scan)
    # A git directory without its «.git» name (git still finds it when config says core.worktree).
    if GIT_DIR_MARKS <= {e.name for e in entries}:
        raise Refused("a git directory is not allowed in a package: %s" % (os.path.basename(src) or "."))
    for entry in entries:
        target = os.path.join(dst, entry.name)
        if entry.name in TOOL_CONFIG:
            raise Refused("tool configuration is not allowed in a package (git, npm and yarn read it while the key is in the environment): %s" % entry.name)
        if entry.is_symlink():
            raise Refused("symlinks are not allowed in a package: %s" % entry.name)
        if entry.is_dir(follow_symlinks=False):
            try:
                sub = os.open(entry.name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=dfd)
            except OSError:
                raise Refused("cannot open %s without following links" % entry.name)
            try:
                _copy_fd(sub, os.path.join(src, entry.name), target)
            finally:
                os.close(sub)
            continue
        try:
            fd = os.open(entry.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=dfd)
        except OSError:
            raise Refused("cannot open %s without following links" % entry.name)
        with os.fdopen(fd, "rb") as f:
            st = os.fstat(f.fileno())
            if not stat.S_ISREG(st.st_mode):
                raise Refused("only regular files are allowed in a package: %s" % entry.name)
            if st.st_nlink > 1:
                raise Refused("hardlinks are not allowed in a package: %s" % entry.name)
            with open(target, "wb") as out:
                shutil.copyfileobj(f, out)


def stage(job_dir):
    base = STAGE or os.path.join(QUEUE, ".stage")
    os.makedirs(base, mode=0o700, exist_ok=True)
    copy = tempfile.mkdtemp(prefix="job-", dir=base)
    try:
        copy_tree(job_dir, copy)
    except Exception:
        shutil.rmtree(copy, ignore_errors=True)
        raise
    return copy


def process(job_dir, run=subprocess.run):
    copy, job = None, None
    try:
        copy = stage(job_dir)
        with open(os.path.join(copy, "job.json"), encoding="utf-8") as f:
            job = json.load(f)
        if not isinstance(job, dict):
            raise Refused("job.json is not an object")
        argv, rehearsed, extra = command(copy, job)
    except (Refused, ValueError, OSError) as err:
        try:
            record_result(job_dir, job, "refused", "", {}, str(err))
            return settle(job_dir, "refused", "REFUSED: %s\n" % err, copy), "refused"
        finally:
            if copy:
                shutil.rmtree(copy, ignore_errors=True)
    try:
        try:
            res = run(argv, capture_output=True, text=True, timeout=1800, env=dict(os.environ, PROD_APPLY_ENSAYO=rehearsed, **extra))
        except subprocess.TimeoutExpired:
            record_result(job_dir, job, "failed", rehearsed, extra, "the script did not finish in 30 minutes; check what it left in production")
            return settle(job_dir, "failed", "the script did not finish in 30 minutes\n", copy), "failed"
        status = "ok" if res.returncode == 0 else "failed"
        record_result(job_dir, job, status, rehearsed, extra)
        return settle(job_dir, status, res.stdout + res.stderr, copy), status
    finally:
        shutil.rmtree(copy, ignore_errors=True)


def main():
    if not QUEUE or not SCRIPTS:
        print("SESSION_APPLY_QUEUE and SESSION_APPLY_SCRIPTS must be set", file=sys.stderr)
        return 2
    pending = os.path.join(QUEUE, "pending")
    os.makedirs(pending, exist_ok=True)
    for name in sorted(os.listdir(pending)):
        job_dir = os.path.join(pending, name)
        if os.path.islink(job_dir):
            os.unlink(job_dir)
            print("%s was a symlink: removed" % name)
        elif os.path.isdir(job_dir) and os.path.exists(os.path.join(job_dir, "READY")):
            try:
                where, status = process(job_dir)
            except Exception as err:
                # A job that cannot even be settled must not keep the path unit firing for everybody.
                where, status = "unsettled", "error: %s" % type(err).__name__
                try:
                    os.remove(os.path.join(job_dir, "READY"))
                except OSError:
                    pass
            print("%s %s -> %s" % (name, status, where))
    return 0


if __name__ == "__main__":
    sys.exit(main())
