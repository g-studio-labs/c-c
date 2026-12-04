# tcg: the foundry harness for the TCG work

This is the harness DWIT runs on its foundry host for the TCG work, with that team's operating rules: the production
protocol (apply queue, parsed and rehearsed packages, automatic backups), the context «seal» before a session asks
anything, the publish queue for Basecamp, signed commits only, and the weekly behavior audit. It is not generic cac:
the base host lives in `roles/foundry`, and this folder builds on it.

It holds no client data. Project refs, hosts, accounts, vault and item names come from host vars and 1Password at apply
time, never from the repo; tests use invented values.

```
tcg/roles/foundry_harness/   the role (files, templates, tasks, tests)
tcg/playbooks/               foundry-harness-site / -verify / -teardown / -teardown-verify
```

Run from `infra/ansible` (the playbooks find `roles/foundry` and `tcg/roles/foundry_harness` by path):

```
ansible-playbook -i <inventory> tcg/playbooks/foundry-harness-site.yml --check --diff
ansible-playbook -i <inventory> tcg/playbooks/foundry-harness-site.yml
ansible-playbook -i <inventory> tcg/playbooks/foundry-harness-verify.yml
ansible-playbook -i <inventory> tcg/playbooks/foundry-harness-teardown.yml   # before foundry-teardown.yml
```

Tests: `tcg/roles/foundry_harness/tests/run.sh` (set `ANSIBLE_PLAYBOOK` for the render tests) and
`python3 tcg/roles/foundry_harness/tests/mutate.py` (every check is broken on purpose and its test must go red).
