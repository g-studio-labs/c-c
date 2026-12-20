"""Qué pruebas tocan unos ficheros cambiados: lo usa `test-changed.sh`.

Lee las rutas por la entrada estándar (relativas a la raíz del repo) y
escribe el guion de bash que corre la caja. Vacío si nada de la app nativa
cambió. Las reglas, con su porqué, están en la cabecera de `test-changed.sh`.
"""

import os
import re
import shlex
import subprocess
import sys

CRATES = ["voice", "core", "mcp", "ops", "diagram", "desktop"]
# Quién depende de quién por `path = "../…"` en cada Cargo.toml.
DEPENDENTS = {
    "core": ["mcp", "ops", "desktop"],
    "mcp": ["ops", "desktop"],
    "ops": ["desktop"],
    "voice": ["desktop"],
    # Los diagramas mermaid (command-and-control-573): los dibuja la nativa.
    "diagram": ["desktop"],
    "desktop": [],
}
WHOLE = {"Cargo.toml", "build.rs", "src/testing.rs"}
# Cambian casi siempre por una dependencia o un módulo nuevo, y eso lo prueban
# el fichero del módulo y la compilación; si cambió algo más, todo el crate.
ROOTS = {"src/lib.rs", "src/main.rs"}
DECLARATION = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?(mod|use)\s+[\w:{}, *]+;\s*$|^\s*$|^\s*//")
TEST_ATTR = re.compile(r"#\[(?:gpui_kit::)?test\b[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:async\s+)?fn\s+(\w+)")
HAS_TESTS = re.compile(r"#\[(?:gpui_kit::)?test\b|#\[cfg\(test\)\]")
INCLUDE = re.compile(r'include!\("([^"]+)"\)')


class Crate:
    def __init__(self):
        self.whole = False
        self.filters = set()
        self.test_files = set()
        self.all_test_files = False
        self.check = False
        # Algún fichero de los filtros trae pruebas: 0 corridas es un binario viejo.
        self.expect_tests = False

    def empty(self):
        return not (self.whole or self.filters or self.test_files or self.all_test_files)


def included_files(crate):
    """Los `*_tests.rs` que otro fichero mete con `include!`: su módulo no es
    el suyo, así que se corren por el nombre de cada prueba."""
    out = set()
    for base, _, files in os.walk(os.path.join(crate, "src")):
        for name in files:
            if not name.endswith(".rs"):
                continue
            path = os.path.join(base, name)
            with open(path, encoding="utf-8") as handle:
                for target in INCLUDE.findall(handle.read()):
                    out.add(os.path.normpath(os.path.join(os.path.dirname(path), target)))
    return out


def module_of(rel):
    """`src/platform/provision.rs` → `platform::provision`."""
    parts = rel[len("src/"):-len(".rs")].split("/")
    if parts[-1] == "mod":
        parts = parts[:-1]
    return "::".join(parts)


def only_declarations(path):
    """Si lo que cambió de `lib.rs`/`main.rs` son sólo líneas `mod`/`use`."""
    base = os.environ.get("SINCE") or "HEAD"
    diff = subprocess.run(["git", "diff", base, "--", path], capture_output=True, text=True).stdout
    if not diff and not subprocess.run(["git", "ls-files", "--error-unmatch", path], capture_output=True).returncode:
        return True
    lines = [l[1:] for l in diff.splitlines() if l[:1] in "+-" and not l.startswith(("+++", "---"))]
    return bool(lines) and all(DECLARATION.match(l) for l in lines)


def has_tests(path):
    try:
        with open(path, encoding="utf-8") as handle:
            return bool(HAS_TESTS.search(handle.read()))
    except OSError:
        return False


def guard_source():
    here = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(here, "cargo_guard.py"), encoding="utf-8") as handle:
        return handle.read()


def tests_in(path):
    try:
        with open(path, encoding="utf-8") as handle:
            return TEST_ATTR.findall(handle.read())
    except OSError:
        return []


def local_plan(changed, box_full=False):
    """Suites that run on the local machine, one command per line.

    When box_full is enabled, backend and app run inside the build box instead of locally.
    """
    steps = []

    def touched(*prefixes):
        return any(path.startswith(prefixes) for path in changed)

    if not box_full and touched("app/") and any(not p.startswith("app/src-tauri/") for p in changed if p.startswith("app/")):
        steps.append("cd app && npx tsc --noEmit && bun run test")
    # Tauri links core, mcp, and ops by path.
    if touched("app/src-tauri/", "core/", "mcp/", "ops/"):
        steps.append("cd app/src-tauri && cargo check --locked")
    if not box_full and touched("backend/"):
        steps.append("cd backend && go build ./... && go vet ./... && go test -timeout 30m ./...")
    if touched("embedder/"):
        steps.append("cd embedder && uv run --frozen pytest -q")
    if touched(".claude/hooks/"):
        steps.append("python3 .claude/hooks/hooks_test.py")
    if touched("scripts/test-changed.sh", "scripts/test_changed_plan"):
        steps.append("python3 -I scripts/test_changed_plan_test.py")
    if touched("scripts/remote.sh", "scripts/box_sweep"):
        steps.append("python3 -I scripts/box_sweep_test.py")
    if touched("infra/build-box/"):
        steps.append("python3 -I infra/build-box/with_ephemeral_postgres_test.py")
    if touched("infra/ansible/roles/disk_alert/"):
        steps.append("python3 -I infra/ansible/roles/disk_alert/files/disk_alert_test.py")
    return steps


def main():
    box_full = "--box-full" in sys.argv or os.environ.get("CAC_BOX_FULL") == "1"
    changed = [line.strip() for line in sys.stdin if line.strip()]
    if "--local" in sys.argv:
        print("\n".join(local_plan(changed, box_full=box_full)))
        return
    plan = {name: Crate() for name in CRATES}
    touched = set()
    includes = {}

    for path in changed:
        top, _, rel = path.partition("/")
        if path.startswith("backend/internal/core/domain/"):
            # Escribe los fixtures del contrato que leen las pruebas del core.
            plan["core"].all_test_files = True
            touched.add("core")
            continue
        if path.startswith("app/src/locales/"):
            plan["core"].filters.add("texts::")
            touched.add("core")
            continue
        if top not in plan or not rel:
            continue
        crate = plan[top]
        if rel == "Cargo.lock" or (rel in ROOTS and only_declarations(path)):
            touched.add(top)
            crate.check = True
            continue
        if rel in WHOLE or rel in ROOTS or rel.startswith("tests/fixtures/"):
            if rel.startswith("tests/fixtures/"):
                crate.all_test_files = True
            else:
                crate.whole = True
            touched.add(top)
            continue
        if rel.startswith("tests/") and rel.endswith(".rs"):
            crate.test_files.add(os.path.basename(rel)[:-3])
            touched.add(top)
            continue
        if not (rel.startswith("src/") and rel.endswith(".rs")):
            continue
        touched.add(top)
        if top not in includes:
            includes[top] = included_files(top)
        if os.path.normpath(path) in includes[top]:
            names = tests_in(path)
            if names:
                crate.filters.update(names)
                crate.expect_tests = True
            else:
                crate.whole = True
            continue
        module = module_of(rel)
        crate.filters.add(module + "::")
        if has_tests(path):
            crate.expect_tests = True
        if top == "core":
            stem = module.split("::")[-1]
            if os.path.exists(os.path.join("core", "tests", stem + ".rs")):
                crate.test_files.add(stem)
            if os.path.exists(os.path.join("desktop", "src", stem + ".rs")):
                plan["desktop"].filters.add(stem + "::")

    check = set()
    for name in touched:
        check.update(DEPENDENTS[name])

    lines = []
    for name in CRATES:
        crate = plan[name]
        if not os.path.isdir(name):
            continue
        steps = []
        guarded = set()
        if crate.whole:
            steps.append("cargo test --quiet")
        else:
            if crate.filters:
                targets = [flag for flag, file in (("--lib", "lib.rs"), ("--bins", "main.rs")) if os.path.exists(os.path.join(name, "src", file))]
                steps.append(f"cargo test --quiet {' '.join(targets)} -- " + " ".join(sorted(crate.filters)))
                if crate.expect_tests:
                    guarded.add(steps[-1])
            if crate.all_test_files:
                steps.append("cargo test --quiet --tests")
            for test in sorted(crate.test_files):
                steps.append(f"cargo test --quiet --test {test}")
        if not steps and (name in check or crate.check):
            steps.append("cargo check --quiet --tests")
        if not steps:
            continue
        # Lo que no casa se calla, pero el código de salida de cargo es el que
        # manda (PIPESTATUS), y el del guardián, que falla si un filtro con
        # pruebas no corrió ninguna.
        joined = " && ".join(
            f"{{ {step} 2>&1 | cac_guard{' --expect-tests' if step in guarded else ''}; s=(\"${{PIPESTATUS[@]}}\"); test ${{s[0]}} -eq 0 -a ${{s[1]}} -eq 0; }}"
            for step in steps
        )
        lines.append(
            f'echo "== {name}"; (cd {name} && {joined}) || {{ s=$?; echo "test-changed.sh: FAILED {name}" >&2; fail=$((fail + 1)); rc=$s; }}'
        )
    if box_full and any(p.startswith("backend/") for p in changed):
        pg_cmd = (
            "if [ -f ../infra/build-box/with-ephemeral-postgres.sh ]; then "
            "bash ../infra/build-box/with-ephemeral-postgres.sh go test -race -timeout 30m ./...; "
            "else with-ephemeral-postgres go test -race -timeout 30m ./...; fi"
        )
        lines.append(
            f'echo "== backend"; (cd backend && go build ./... && go vet ./... && {pg_cmd}) '
            '|| { s=$?; echo "test-changed.sh: FAILED backend" >&2; fail=$((fail + 1)); rc=$s; }'
        )
    if box_full and any(p.startswith("app/") and not p.startswith("app/src-tauri/") for p in changed):
        lines.append(
            'echo "== app"; (cd app && bun install --frozen-lockfile && npx tsc --noEmit && TZ=America/Mexico_City bun run test) '
            '|| { s=$?; echo "test-changed.sh: FAILED app" >&2; fail=$((fail + 1)); rc=$s; }'
        )
    if lines:
        if any("cac_guard" in l for l in lines):
            lines.insert(0, f"cac_guard() {{ python3 -I -c {shlex.quote(guard_source())} \"$@\"; }}")
        lines.insert(1 if any("cac_guard" in l for l in lines) else 0, "fail=0; rc=0")
        lines.append('if [ "$fail" -eq 1 ]; then exit "$rc"; elif [ "$fail" -gt 1 ]; then exit 1; fi')
    print("\n".join(lines))


if __name__ == "__main__":
    main()
