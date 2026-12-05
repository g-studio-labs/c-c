#!/usr/bin/env bash
# Runs every Python test of the role. TMPDIR stays inside the checkout. The parser tests need pglast (pinned in
# requirements.txt, the same version the role installs): FOUNDRY_HARNESS_TEST_PYTHON (the host's own venv) is used first, then a virtualenv under TMPDIR is made.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
export TMPDIR=${TMPDIR_FOR_TESTS:-$here/../../../../../.tmp}
mkdir -p "$TMPDIR"
# The ensayo's unix socket needs a short path (107 bytes at most).
export SESSION_ENSAYO_SOCKET_DIR=${SESSION_ENSAYO_SOCKET_DIR:-${XDG_RUNTIME_DIR:-/tmp}}
py=${PYTHON:-python3}
# The role installs pglast in a venv of its own on the host and names its python here, so a session needs no venv.
host_py=${FOUNDRY_HARNESS_TEST_PYTHON:-}
if ! "$py" -c 'import pglast' 2>/dev/null && [ -n "$host_py" ] && [ -x "$host_py" ] && "$host_py" -c 'import pglast' 2>/dev/null; then
  py=$host_py
fi
if ! "$py" -c 'import pglast' 2>/dev/null; then
  [ -x "$TMPDIR/venv/bin/python" ] || { python3 -m venv "$TMPDIR/venv" && "$TMPDIR/venv/bin/pip" install -q -r "$here/tests/requirements.txt"; }
  py=$TMPDIR/venv/bin/python
fi
cd "$here/files"
"$py" -W error::ResourceWarning -m unittest discover -s . -p '*_test.py' "$@" 2>&1 | grep -v ' -> '
exit "${PIPESTATUS[0]}"
