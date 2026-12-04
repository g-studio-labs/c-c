#!/usr/bin/env python3
"""Decisions of .github/workflows/foundry-harness.yml, kept out of the YAML so they can be tested.

  ci_decide.py changes --event E --base SHA   prints harness=true|false (does the change touch what the harness tests?)
  ci_decide.py gate --event E --harness H --changes R --test R --mutations R   exit 0 when the required check may pass

Both fail closed: anything that cannot be computed means the tests and the shards run.
"""
import argparse
import re
import subprocess
import sys

HARNESS_PATHS = re.compile(r"^(infra/ansible/tcg/|\.github/workflows/)")
DIFFED = ("pull_request", "merge_group", "push")
EMPTY = "0" * 40


def changed_paths(base):
    # --no-renames: a file moved out of the harness must still show its old path.
    out = subprocess.run(["git", "diff", "--name-only", "--no-renames", base, "HEAD"], capture_output=True, text=True, check=True)
    return out.stdout.splitlines()


def harness_changed(event, base):
    if event not in DIFFED or not base or base == EMPTY or not re.fullmatch(r"[0-9a-f]{40}", base):
        return True
    try:
        subprocess.run(["git", "cat-file", "-e", base + "^{commit}"], check=True, capture_output=True)
        return any(HARNESS_PATHS.match(p) for p in changed_paths(base))
    except Exception:
        return True


def gate_passes(event, harness, changes, test, mutations):
    results = (changes, test, mutations)
    if any(r in ("failure", "cancelled") for r in results) or changes != "success":
        return False
    if harness == "false":
        return True
    # "true", empty or anything else: the harness had to run.
    if test != "success":
        return False
    return event == "pull_request" or mutations == "success"


def main(argv):
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("changes")
    c.add_argument("--event", required=True)
    c.add_argument("--base", default="")
    g = sub.add_parser("gate")
    for name in ("event", "harness", "changes", "test", "mutations"):
        g.add_argument("--" + name, required=True)
    try:
        args = parser.parse_args(argv)
    except SystemExit as err:
        if argv[:1] == ["changes"]:
            print("harness=true")
            return 0
        return err.code or 2
    if args.cmd == "changes":
        print("harness=" + ("true" if harness_changed(args.event, args.base) else "false"))
        return 0
    ok = gate_passes(args.event, args.harness, args.changes, args.test, args.mutations)
    print("gate: %s (event=%s harness=%r changes=%r test=%r mutations=%r)" % ("pass" if ok else "FAIL", args.event, args.harness, args.changes, args.test, args.mutations))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
