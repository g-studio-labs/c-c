# foundry

Host for the team's unattended Claude Code sessions (command-and-control-622, decision 2af4d538). `playbooks/foundry-site.yml` applies it, `playbooks/foundry-verify.yml` reads back what the kernel and systemd report.

## Accepted risks

- **Rootless Docker needs unprivileged user namespaces.** On Ubuntu 24.04 that means the AppArmor profile `usr.bin.rootlesskit` (`containers.yml`) is `unconfined` with `userns`, which reopens unprivileged user namespaces for rootlesskit and for anything a local user starts through it. It comes with running Docker without root; the alternative, the docker group, is root. Accepted because the users are team members without sudo. Revisit if untrusted code ever runs here.
- **`~/.ssh` belongs to each user.** `authorized_keys` is root-owned, but the user can delete it and create their own. Harmless while sshd has `AllowUsers` for the ops user only. When SSH opens to people, use `Match Group foundry` with `AuthorizedKeysFile /etc/ssh/authorized_keys/%u`, root-owned.
- **`/srv/<prefix>/shared` is group-writable.** It is 3775 (sticky: nobody deletes or renames another's files), but the default ACL gives the group rwx on what is created, so a user can still rewrite another's file. Never execute anything from there.
- **zram is outside every cgroup.** On sf (23.47 GiB) the foundry is capped at 18G of memory plus 2G of zram (`MemorySwapMax` of `user.slice`): 20 GiB at worst, since incompressible data takes as much RAM in zram as it holds, which leaves ~3.4 GiB for the kernel and `system.slice` (`MemoryLow`). `ManagedOOMSwap` acts at `SwapUsedLimit` 20% of the 8 GiB zram, under the 2G cap, so it can fire. The ops login's session scopes (and its slice) are `ManagedOOMPreference=omit`, because oomd reads that flag on the candidate cgroup itself; `MemoryHigh` of `user.slice` still throttles the ops shell.

## Entering as a foundry user

Only with `sudo -iu <prefix>-<name>` (or an SSH login, once opened): the login shell `<prefix>-shell` moves the session into the user's manager, under their `user-UID.slice` caps, where oomd can pick it. `sudo -u <prefix>-X cmd` without `-i`, `become_user` and `su` skip `<prefix>-shell`: the process stays in the caller's `session-N.scope`, outside the person's 7G cap, and `session-.scope.d` marks that scope as never an oomd victim. The agent harness (command-and-control-623) must start sessions with `sudo -iu`. `foundry-verify` fails if any process of a foundry uid lives in a `session-*.scope`.

`crontab` and `at` are closed to foundry users (`/etc/cron.allow`, and `/etc/at.allow` when `at` is installed, hold only root and the ops user): cron jobs run in `system.slice`, outside every cap. Schedule work with a systemd timer in the user's manager instead.

## Names

`foundry_prefix` (default `foundry`, fully matching `[a-z][a-z0-9]{1,15}`) names everything the role puts on a host: users `<prefix>-<name>`, group, `/usr/local/bin/<prefix>-shell` and its `/etc/shells` line, the `50-<prefix>*.conf` drop-ins (the oomd one is `50-sessions.conf`), the disk label and `/srv/<prefix>/{home,tmp,shared}`. `foundry_mount`, `foundry_root`, `foundry_group` and `foundry_shell` derive from it and are asserted to (server-config variables reach the play as host vars and win over role defaults; teardown deletes paths built from them), so they are not to be overridden. `prefix.yml` is the first task of site, teardown and the teardown verify.

## What the role owns: the record

What the role may delete is not guessed from a name, a gid range or a member list. When it creates the group and the users, it writes `/srv/<prefix>/.<prefix>-owned.json` (root, 0600) with the prefix, the group (name, gid) and each user (name, uid). From then on:

- a group or a `<prefix>-<name>` user that already exists is refused unless the record lists it with exactly that gid or uid, so a prefix that names a group the role did not create (`crontab`, `utmp`, a package's group with a gid of 1000 or more) stops the play before anything changes; the denylist in `prefix.yml` is only an early, readable error for the well-known ones;
- teardown deletes only the users the record lists (with their home under `/srv/<prefix>/home`) and the group it names, after checking that each live gid and uid is still the recorded one, and refuses without a record when the group or any `<prefix>-*` user exists (once everything is gone, a second teardown has nothing to refuse); the record is removed last;
- the record keeps the users it already listed, also if a name leaves `foundry_users`.

**Adoption, once and explicit.** A host built by an earlier version of the role (sf) has no record. `ansible-playbook playbooks/foundry-site.yml -e foundry_adopt=true` writes it, and only if the group is exactly the one the role would have created: it is the primary group of at least one, and exactly the set, of the `<prefix>-<name>` users of `foundry_users` that exist; those users have `foundry_shell` and a home under `/srv/<prefix>/home`; and the group has no member outside those names and `<prefix>-apply` (the session harness account, never recorded, so teardown never touches it). An empty or unrelated group (`sgx`, `crontab`) is never adopted, with or without the flag. Otherwise it stops with nothing written. It is a step of `foundry-site` only: `foundry-teardown` and the verifies do not carry it and refuse the flag. It never runs without the flag, leaves an existing record alone, and a `--check` with the flag shows the record it would write (and does not forgive a record that is already there and does not match).

## Undo

Stage 1 (SSH, ufw) is never touched. `playbooks/foundry-teardown.yml` takes the foundry off a host (`-e foundry_prefix=<name>` for another or an older prefix); `playbooks/foundry-teardown-verify.yml` reads back that nothing is left. It:

1. disables linger, stops each user manager, kills every process of the users listed in the record whose home is under `/srv/<prefix>/home`, and removes their rootless Docker state, crontabs and at jobs;
2. `userdel -r` each user, removes the group, `/usr/local/bin/<prefix>-shell` and its line in `/etc/shells`;
3. removes `user.slice.d`, `system.slice.d`, `session-.scope.d` and the ops slice drop-ins named `50-<prefix>*.conf`, and the `user@UID.service.d` and `user-UID.slice.d` directories of the removed users, then reloads systemd;
4. removes `/srv/<prefix>/{home,tmp,shared}`, then the record, then `/srv/<prefix>` itself only if empty: if anything else is in it, the run ends in `failed` listing what is left, after everything the role created is already gone (the directory stays).

It refuses to start (before removing anything) while `/srv/<prefix>/opt` or the user `<prefix>-apply` exists: those belong to the session harness, a separate role, which has to be torn down first with `tcg/playbooks/foundry-harness-teardown.yml`. A `<prefix>-*` user the record does not list is left alone (and keeps the group from being removed). It never touches `/srv`, the data disk and its mount, zram, systemd-oomd (package, service and `oomd.conf.d/50-sessions.conf`), SSH, ufw or stage 1; in `/etc/cron.allow` and `/etc/at.allow` (root and the ops user) it only removes lines of the form `<prefix>-*`. It also leaves what `foundry-site` installed: the vendor apt repositories (nodesource, github-cli, 1password, docker), Docker CE, Node, gh and `op`, the base and Playwright packages, `linux-image-generic` and the `linux-modules-extra` packages. By hand, if ever wanted: remove `/etc/systemd/zram-generator.conf`, `/etc/systemd/oomd.conf.d/50-sessions.conf`, `/etc/apparmor.d/usr.bin.rootlesskit` (`apparmor_parser -R` it first) and the two allow files; unmask `docker.service`, `docker.socket` and `containerd.service` if the system Docker is wanted back; unmount the data disk by removing its `/etc/fstab` line and `chattr -i /srv`.
