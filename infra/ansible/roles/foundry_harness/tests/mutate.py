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
FILES = os.path.join(ROLE, "files")
TEMPLATES = os.path.join(ROLE, "templates")

# (name, directory, file, text to break, replacement, test module)
M = [
    ("apply: dry-run not required", FILES, "apply_queue.py", "if not any(nonempty(os.path.join(job_dir, name)) for name in REHEARSALS):", "if False:", "apply_queue_test"),
    ("apply: apply.sql not required", FILES, "apply_queue.py", '        needed = ["apply.sql", "restore.sql", "verify.sql"]', '        needed = ["restore.sql", "verify.sql"]', "apply_queue_test"),
    ("apply: restore.sql not required", FILES, "apply_queue.py", '        needed = ["apply.sql", "restore.sql", "verify.sql"]', '        needed = ["apply.sql", "verify.sql"]', "apply_queue_test"),
    ("apply: verify.sql not required", FILES, "apply_queue.py", '        needed = ["apply.sql", "restore.sql", "verify.sql"]', '        needed = ["apply.sql", "restore.sql"]', "apply_queue_test"),
    ("apply: row backup not required", FILES, "apply_queue.py", "    if not backups:", "    if False:", "apply_queue_test"),
    ("apply: function definition not required", FILES, "apply_queue.py", '"pg_get_functiondef"', '"pg_get"', "apply_queue_test"),
    ("apply: view definition not required", FILES, "apply_queue.py", '"pg_get_viewdef"', '"pg_get"', "apply_queue_test"),
    ("apply: policy definition not required", FILES, "apply_queue.py", '"pg_policies"', '"pg_"', "apply_queue_test"),
    ("apply: trigger definition not required", FILES, "apply_queue.py", '"pg_get_triggerdef"', '"pg_get"', "apply_queue_test"),
    ("apply: backup may come after the change", FILES, "apply_queue.py", "elif first_change is not None and min(backups) > first_change:", "elif False:", "apply_queue_test"),
    ("apply: definition may be saved after the change", FILES, "apply_queue.py", "elif first_change is not None and min(saved) > first_change:", "elif False:", "apply_queue_test"),
    ("apply: one transaction not required", FILES, "apply_queue.py", "    if not statements or not re.match(", "    if False and not re.match(", "apply_queue_test"),
    ("apply: drop or truncate of a live table allowed", FILES, "apply_queue.py", "if m and any(live(t) for t in targets(m.group(1))):", "if False:", "apply_queue_test"),
    ("apply: delete without where allowed", FILES, "apply_queue.py", "if m and live(m.group(1)):", "if False:", "apply_queue_test"),
    ("apply: dropping a backup table refused", FILES, "apply_queue.py", 'return not target.strip().strip(\'"\').lower().startswith("dwit_backup.")', "return True", "apply_queue_test"),
    ("apply: symlinks in a package allowed", FILES, "apply_queue.py", "if os.path.islink(os.path.join(root, name)):", "if False:", "apply_queue_test"),
    ("apply: the script runs on the original, not the staged copy", FILES, "apply_queue.py", "argv = command(copy, job)", "argv = command(job_dir, job)", "apply_queue_test"),
    ("apply: comments are not stripped", FILES, "apply_queue.py", '        if two == "--":', "        if False:", "apply_queue_test"),
    ("apply: dollar bodies split on semicolons", FILES, "apply_queue.py", '        elif text[i] == "$":', "        elif False:", "apply_queue_test"),
    ("prod-apply: no second run", FILES, "prod-apply.sh", "if [ $status = ok ]; then a2=", "if false; then a2=", "prod_apply_test"),
    ("prod-apply: a re-apply that changes state is accepted", FILES, "prod-apply.sh", '[ "$v1" = "$v" ] || status=reapply-changed-state', "true", "prod_apply_test"),
    ("prod-apply: backup not required by the script", FILES, "prod-apply.sh", "grep -qi 'dwit_backup\\.' \"$dir/apply.sql\" ||", "true ||", "prod_apply_test"),
    ("prod-apply: live drops allowed by the script", FILES, "prod-apply.sh", "if grep -Eiq", "if false && grep -Eiq", "prod_apply_test"),
    ("guard: lookup window unbounded", FILES, "guard.py", "at < now - LOOKUP_WINDOW", "at < now - LOOKUP_WINDOW * 1000", "guard_test"),
    ("guard: get_related is not a lookup", FILES, "guard.py", ', "mcp__cac__get_related"', "", "guard_test"),
    ("guard: get_decision is not a lookup", FILES, "guard.py", ', "mcp__cac__get_decision"', "", "guard_test"),
    ("guard: empty checked accepted", FILES, "guard.py", "return any(isinstance(c, str) and c.strip() for c in checked)", "return True", "guard_test"),
    ("guard: blank string checked accepted", FILES, "guard.py", "        return bool(checked.strip())", "        return True", "guard_test"),
    ("guard: missing transcript accepted", FILES, "guard.py", "    except (OSError, TypeError):\n        return False", "    except (OSError, TypeError):\n        return True", "guard_test"),
    ("guard: no lookup accepted", FILES, "guard.py", "if not looked_first(transcript_path, now):", "if False:", "guard_test"),
    ("guard: AskUserQuestion exempt", FILES, "guard.py", '"mcp__cac__open_request", "AskUserQuestion"}', '"mcp__cac__open_request"}', "guard_test"),
    ("guard: open_request exempt", FILES, "guard.py", '"mcp__cac__open_request", "AskUserQuestion"}', '"AskUserQuestion"}', "guard_test"),
    ("guard: create_request exempt", FILES, "guard.py", 'ASKS = {"mcp__cac__create_request", ', "ASKS = {", "guard_test"),
    ("guard: full-access key readable", FILES, "guard.py", "    if FULL_ACCESS.search(text) or (APPLY_FILES.search(text) and tool != \"Bash\"):", "    if False:", "guard_test"),
    ("guard: apply credentials file readable through Bash", FILES, "guard.py", 'or re.search(r"/etc/[\\w.-]+/apply\\.", command):', "or False:", "guard_test"),
    ("guard: basecamp comments allowed", FILES, "guard.py", "if BASECAMP_COMMENT.search(command):", "if False:", "guard_test"),
    ("guard: unsigned commits allowed", FILES, "guard.py", "if NO_SIGN.search(command):", "if False:", "guard_test"),
    ("guard: permission prompts allowed", FILES, "guard.py", '"behavior": "deny"', '"behavior": "allow"', "guard_test"),
    ("guard: permission prompts not queued", FILES, "guard.py", 'if outbox and kind == "permission-prompt":', "if False:", "guard_test"),
    ("guard: transcripts not archived", FILES, "guard.py", "    shutil.copyfile(source, dest)", "    pass", "guard_test"),
    ("guard: denials not in the shared audit dir", FILES, "guard.py", 'with open(os.path.join(audit_dir(), "denials-%s.jsonl"', 'with open(os.path.join(audit_dir() + "-x", "denials-%s.jsonl"', "guard_test"),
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
    ("render: no PermissionRequest hook", TEMPLATES, "claude-settings.json.j2", "'PermissionRequest': [", "'PermissionRequestX': [", "render_test"),
    ("render: no transcript archive hook", TEMPLATES, "claude-settings.json.j2", "'SessionEnd': [", "'SessionEndX': [", "render_test"),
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
    ("render: audit may edit", ROLE, "defaults/main.yml", "allow: [Read, Glob, Grep, Bash, Skill, SendMessage, ListAgents, mcp__cac, mcp__supabase]", "allow: [Read, Glob, Grep, Edit, Bash, Skill, SendMessage, ListAgents, mcp__cac, mcp__supabase]", "render_test"),
    ("render: audit prompt may edit", FILES, "audit.md", "only proposals", "proposals", "render_test"),
    ("render: policy drops the exceptions", FILES, "policy.md", "5. accounts only TCG can open", "5. accounts", "render_test"),
]


def main(argv):
    only = argv[1] if len(argv) > 1 else ""
    env = dict(os.environ, TMPDIR=os.path.join(ROLE, "../../../../.tmp"))
    os.makedirs(env["TMPDIR"], exist_ok=True)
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
            res = subprocess.run([sys.executable, "-W", "ignore", "-m", "unittest", module], cwd=FILES, env=env, capture_output=True, text=True)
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
