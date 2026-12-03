# fleet

Host for the team's unattended Claude Code sessions (command-and-control-622, decision 2af4d538). `playbooks/fleet-site.yml` applies it, `playbooks/fleet-verify.yml` reads back what the kernel and systemd report.

## Accepted risks

- **Rootless Docker needs unprivileged user namespaces.** On Ubuntu 24.04 that means the AppArmor profile `usr.bin.rootlesskit` (`containers.yml`) is `unconfined` with `userns`, which reopens unprivileged user namespaces for rootlesskit and for anything a local user starts through it. It comes with running Docker without root; the alternative, the docker group, is root. Accepted because the users are team members without sudo. Revisit if untrusted code ever runs here.
- **`~/.ssh` belongs to each user.** `authorized_keys` is root-owned, but the user can delete it and create their own. Harmless while sshd has `AllowUsers` for the ops user only. When SSH opens to people, use `Match Group fleet` with `AuthorizedKeysFile /etc/ssh/authorized_keys/%u`, root-owned.
- **`/srv/fleet/shared` is group-writable.** It is 3775 (sticky: nobody deletes or renames another's files), but the default ACL gives the group rwx on what is created, so a user can still rewrite another's file. Never execute anything from there.
- **zram is outside every cgroup.** `user.slice` has `MemorySwapMax` and `system.slice` has `MemoryLow` for it; the ops login slice is `ManagedOOMPreference=omit`, but `MemoryHigh` of `user.slice` still throttles it.

## Undo

Stage 1 (SSH, ufw) is never touched. To take the fleet off a host: remove `/etc/systemd/system/{user,system}.slice.d/50-fleet.conf`, `user@UID.service.d/50-fleet.conf`, `user-UID.slice.d/50-fleet*.conf`, `/etc/systemd/zram-generator.conf` and `/etc/systemd/oomd.conf.d/50-fleet.conf`, `systemctl daemon-reload`, then disable linger and delete the `fleet-*` users (homes are on the data disk, `/srv/fleet`). The data disk is only unmounted by hand: remove its `/etc/fstab` line.
