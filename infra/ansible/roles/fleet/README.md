# fleet

Host for the team's unattended Claude Code sessions (command-and-control-622, decision 2af4d538). `playbooks/fleet-site.yml` applies it, `playbooks/fleet-verify.yml` reads back what the kernel and systemd report.

## Accepted risks

- **Rootless Docker needs unprivileged user namespaces.** On Ubuntu 24.04 that means the AppArmor profile `usr.bin.rootlesskit` (`containers.yml`) is `unconfined` with `userns`, which reopens unprivileged user namespaces for rootlesskit and for anything a local user starts through it. It comes with running Docker without root; the alternative, the docker group, is root. Accepted because the users are team members without sudo. Revisit if untrusted code ever runs here.
- **`~/.ssh` belongs to each user.** `authorized_keys` is root-owned, but the user can delete it and create their own. Harmless while sshd has `AllowUsers` for the ops user only. When SSH opens to people, use `Match Group fleet` with `AuthorizedKeysFile /etc/ssh/authorized_keys/%u`, root-owned.
- **`/srv/fleet/shared` is group-writable.** It is 3775 (sticky: nobody deletes or renames another's files), but the default ACL gives the group rwx on what is created, so a user can still rewrite another's file. Never execute anything from there.
- **zram is outside every cgroup.** On sf (23.47 GiB) the fleet is capped at 18G of memory plus 2G of zram (`MemorySwapMax` of `user.slice`): 20 GiB at worst, since incompressible data takes as much RAM in zram as it holds, which leaves ~3.4 GiB for the kernel and `system.slice` (`MemoryLow`). `ManagedOOMSwap` acts at `SwapUsedLimit` 20% of the 8 GiB zram, under the 2G cap, so it can fire. The ops login's session scopes (and its slice) are `ManagedOOMPreference=omit`, because oomd reads that flag on the candidate cgroup itself; `MemoryHigh` of `user.slice` still throttles the ops shell.

## Undo

Stage 1 (SSH, ufw) is never touched. To take the fleet off a host: remove `/etc/systemd/system/{user,system}.slice.d/50-fleet.conf`, `user@UID.service.d/50-fleet.conf`, `user-UID.slice.d/50-fleet*.conf`, `/etc/systemd/zram-generator.conf` and `/etc/systemd/oomd.conf.d/50-fleet.conf`, `systemctl daemon-reload`, then disable linger and delete the `fleet-*` users (homes are on the data disk, `/srv/fleet`). The data disk is only unmounted by hand: remove its `/etc/fstab` line.
