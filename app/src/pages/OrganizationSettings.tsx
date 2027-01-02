import { RowsSkeleton } from "@/components/ui/skeletons";
import TabIndicator from "@/components/ui/tab-indicator";
import { useSlidingIndicator } from "@/lib/use-sliding-indicator";
import { fechaConAno } from "@/lib/fechas";
import { useT } from "@/lib/i18n";
import { useCallback, useEffect, useState } from "react";
import { useTasksStore } from "@/store/tasks.store";
import { cn } from "@/lib/utils";
import OrgIntegrations from "@/components/org/OrgIntegrations";
import OrgGitHub from "@/components/org/OrgGitHub";
import OrgMeetings from "@/components/org/OrgMeetings";
import OrgSpaces from "@/components/org/OrgSpaces";
import OrgSkills from "@/components/org/OrgSkills";
import OrgInvitations from "@/components/org/OrgInvitations";
import MemberName from "@/components/org/MemberName";
import OrgGeneral from "@/components/org/OrgGeneral";
import OrgSwitcher from "@/components/OrgSwitcher";
import { Trash2, Search, RotateCw } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { useConfirm } from "@/components/ConfirmDialog";
import { desde } from "@/lib/desde";
import { codigoDe } from "@/lib/api";
import { copyText } from "@/lib/clipboard";
import { phraseFor } from "@/lib/server-errors";
import { useOrgsStore } from "@/store/orgs.store";
import { useAuthStore } from "@/store/auth.store";
import type { OrgMember, OrgRole, Invitation } from "@/types/organization";
import Picker from "@/components/ui/picker";

const ROLES: OrgRole[] = ["admin", "member", "viewer"];

/** The four jobs this screen does, in the order you usually come for them. */
const PESTANAS = [
  { key: "members", labelKey: "org:tab.members" },
  { key: "invites", labelKey: "org:tab.invites" },
  { key: "spaces", labelKey: "org:tab.spaces" },
  // The report projects: another system holds an ingest key and pushes work in.
  // They belong to the organization, which is why they are here and not on a
  // server's screen.
  { key: "integrations", labelKey: "org:tab.integrations" },
  // La GitHub App: qué repos comentan en las tareas de qué espacio.
  { key: "github", labelKey: "org:tab.github" },
  // Las reuniones periódicas: lo que suena a una hora sin que nadie lo pida.
  { key: "meetings", labelKey: "org:tab.meetings" },
  { key: "skills", labelKey: "org:tab.skills" },
  { key: "general", labelKey: "org:tab.general" },
] as const;

type Pestana = (typeof PESTANAS)[number]["key"];

/** The people of one organization, and whose they are. */
interface Roster {
  orgId: string;
  members: OrgMember[];
  invites: Invitation[];
}

const NO_MEMBERS: OrgMember[] = [];
const NO_INVITES: Invitation[] = [];

export default function OrganizationSettings() {
  const { t } = useT();
  const [pestana, setPestana] = useState<Pestana>("members");
  const tabBar = useSlidingIndicator<HTMLElement>(pestana);
  const current = useOrgsStore((s) => s.currentOrg());
  const orgId = current?.id;
  const espacios = useTasksStore((s) => s.tree.filter((space) => space.orgId === orgId).length);
  const superadmin = useAuthStore((s) => !!s.session?.superadmin);
  const confirm = useConfirm();

  const loadRoster = useOrgsStore((s) => s.roster);
  const resendAccountLink = useOrgsStore((s) => s.resendAccountLink);

  // Otro enlace para quien no terminó el registro. Si el correo no sale, el
  // enlace se ofrece para copiarlo, igual que al dar de alta.
  const resendLink = async (m: OrgMember) => {
    if (!current) return;
    try {
      const out = await resendAccountLink(current.id, m.userId);
      if (out.emailSent) {
        toast.success(t("common:account.resent"));
      } else if (out.link) {
        const link = out.link;
        toast.info(t("common:account.linkTitle"), {
          description: t("common:account.linkLead", { name: m.name || m.email || "" }),
          duration: 30000,
          action: { label: t("common:account.copyLink"), onClick: () => void copyText(link) },
        });
      }
    } catch (e) {
      toast.error(phraseFor(codigoDe(e), t("errors:account-failed")));
    }
  };
  const addOrInvite = useOrgsStore((s) => s.addOrInvite);
  const updateMemberRole = useOrgsStore((s) => s.updateMemberRole);
  const removeMember = useOrgsStore((s) => s.removeMember);

  // Kept with whose they are: those of the organization of before are never
  // these, not even while the new ones are asked for or if they do not load.
  const [lastRoster, setLastRoster] = useState<Roster | null>(null);
  const [failedOrg, setFailedOrg] = useState<string | null>(null);
  const roster = lastRoster?.orgId === orgId ? lastRoster : null;
  const members = roster?.members ?? NO_MEMBERS;
  const invites = roster?.invites ?? NO_INVITES;
  const loading = !roster && failedOrg !== orgId;
  /** Only while they are still the ones in sight. */
  const changeRoster = (change: (now: Roster) => Partial<Roster>) =>
    setLastRoster((now) => (now && now.orgId === orgId ? { ...now, ...change(now) } : now));
  const setMembers = (change: (prev: OrgMember[]) => OrgMember[]) =>
    changeRoster((now) => ({ members: change(now.members) }));
  const setInvites = (change: (prev: Invitation[]) => Invitation[]) =>
    changeRoster((now) => ({ invites: change(now.invites) }));
  // Counts on the tabs, so the shape of the place is readable without opening
  // each one. Absent where there is nothing to count: a "0" beside a tab that
  // is a form rather than a list is just noise.
  const [busca, setBusca] = useState("");
  const [filtroRol, setFiltroRol] = useState("");
  const termino = busca.trim().toLowerCase();
  const visibles = members.filter(
    (m) =>
      (!filtroRol || m.role === filtroRol) &&
      (!termino ||
        m.username.toLowerCase().includes(termino) ||
        (m.email ?? "").toLowerCase().includes(termino)),
  );

  const cuentas: Partial<Record<Pestana, number>> = {
    members: roster?.members.length,
    invites: roster?.invites.length,
    spaces: espacios,
  };

  const rights = useOrgsStore((s) => (current ? s.rights[current.id] : undefined));
  const canManage = !!rights?.manage;
  const myId = useAuthStore((s) => s.session?.id);
  const iAmOut = !!roster && !members.some((m) => m.userId === myId);

  /** Put myself in this organization, as an admin. */
  const joinSelf = async () => {
    if (!orgId || !myId) return;
    try {
      await addOrInvite(orgId, { userId: myId, role: "admin" });
      toast.success(t("common:crash.joined", { org: current?.name }));
      refresh();
    } catch (e) {
      toast.error(t("common:crash.joinFailed"), {
        description: e instanceof Error ? e.message : String(e),
      });
    }
  };

  const refresh = useCallback(async () => {
    if (!orgId) return;
    // Another one may be chosen meanwhile: then this says nothing.
    const isCurrent = () => useOrgsStore.getState().currentOrgId === orgId;
    setFailedOrg(null);
    try {
      const { members, invitations } = await loadRoster(orgId);
      if (isCurrent()) setLastRoster({ orgId, members, invites: invitations });
    } catch (e) {
      if (!isCurrent()) return;
      setFailedOrg(orgId);
      toast.error(t("org:errLoad"), {
        description: e instanceof Error ? e.message : String(e),
      });
    }
  }, [orgId, canManage, loadRoster]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  if (!current) {
    return (
      <div className="flex-1 flex items-center justify-center text-sm text-muted-foreground">
        {t("org:none")}
      </div>
    );
  }

  const changeRole = async (userId: string, next: OrgRole) => {
    if (!orgId) return;
    try {
      await updateMemberRole(orgId, userId, next);
      setMembers((prev) => prev.map((m) => (m.userId === userId ? { ...m, role: next } : m)));
    } catch (e) {
      toast.error(t("org:errRole"), {
        description: e instanceof Error ? e.message : String(e),
      });
    }
  };

  const kick = async (m: OrgMember) => {
    if (!orgId) return;
    const ok = await confirm({
      title: `Remove @${m.username}?`,
      description: `They will lose access to ${current.name} and its resources.`,
      confirmText: t("org:remove"),
      destructive: true,
    });
    if (!ok) return;
    try {
      await removeMember(orgId, m.userId);
      setMembers((prev) => prev.filter((x) => x.userId !== m.userId));
      toast.success(t("common:last.memberRemoved", { name: m.username }));
    } catch (e) {
      toast.error(t("org:errRemove"), {
        description: e instanceof Error ? e.message : String(e),
      });
    }
  };

  return (
    <div className="flex-1 flex flex-col min-h-0">
      {/* Full width. The design uses the pane it is given; centring this in a
          3xl column left the members table squeezed and the rest of the screen
          empty. */}
      <div className="min-h-0 w-full flex-1 space-y-6 overflow-auto px-8 py-6">
        <div className="flex items-start gap-3">
          <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-sm font-semibold uppercase text-primary">
            {current.name.slice(0, 1)}
          </span>
          <div className="min-w-0">
            <h1 className="truncate text-xl font-semibold">{current.name}</h1>
            {/* Everything that tells one organization from another, on one
                line. A date matters more than it looks: it is what separates a
                real place from one somebody made by accident last week. */}
            <p className="text-xs text-muted-foreground">
              {t("org:yourRole", { role: current.role })}
              {superadmin && " · superadmin"}
              {current.memberCount > 0 &&
                ` · ${t("common:count.members", { count: current.memberCount })}`}
              {espacios > 0 && ` · ${t("common:count.spaces", { count: espacios })}`}
              {current.createdAt &&
                ` · ${t("org:createdOn", { when: fechaConAno(current.createdAt) })}`}
            </p>
          </div>
          {canManage && (
            <span className="ml-auto flex shrink-0 items-center gap-2">
              <OrgSwitcher variant="button" />
              <Button size="sm" onClick={() => setPestana("invites")}>
                {t("org:invite")}
              </Button>
            </span>
          )}
        </div>

        {/* One screen with tabs instead of four stacked sections.

            Identity, who is in it, who has been asked, and what it is wired
            to are four different jobs, and a page that scrolls through all
            of them makes each one look like part of the next. Tabs also mean
            the invitation list is not the first thing between you and the
            member you came to find. */}
        <nav ref={tabBar.ref} className="relative mb-4 flex gap-4 border-b text-sm">
          {PESTANAS.filter((p) => rights?.tabs.includes(p.key)).map((p) => (
            <button
              key={p.key}
              onClick={() => setPestana(p.key)}
              data-active={p.key === pestana}
              className={cn(
                "border-b-2 pb-2 transition-colors",
                p.key === pestana
                  ? cn("font-medium text-foreground", tabBar.rect ? "border-transparent" : "border-primary")
                  : "border-transparent text-muted-foreground hover:text-foreground",
              )}
            >
              {t(p.labelKey)}
              {cuentas[p.key] !== undefined && (
                <span className="ml-1.5 text-xs text-muted-foreground">{cuentas[p.key]}</span>
              )}
            </button>
          ))}
          <TabIndicator rect={tabBar.rect} first={tabBar.first} />
        </nav>

        {pestana === "members" && (
          <>
          <section className="space-y-3">

            {/* Joining it yourself.
                The picker below searches everyone *except* you — right for
                inviting somebody, and a dead end for the one case a superadmin
                actually needs: they can see every organization without belonging
                to any, and belonging is what makes them mentionable and
                messageable. Without this there was no way in at all from the app. */}
            {canManage && iAmOut && (
              <div className="flex items-center gap-2 rounded-lg border border-dashed p-2 text-xs">
                <span className="text-muted-foreground">{t("common:crash.notAMember")}</span>
                <Button size="sm" variant="outline" className="ml-auto" onClick={joinSelf}>
                  {t("common:crash.addMe")}
                </Button>
              </div>
            )}
            <div className="flex flex-wrap items-center gap-3">
              {/* The magnifier does the work the placeholder was doing alone:
                  a bare box beside a dropdown reads as another field to fill
                  in, not as a way to narrow what is already there. */}
              <span className="relative max-w-xs flex-1">
                <Search className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
                <Input
                  value={busca}
                  onChange={(e) => setBusca(e.target.value)}
                  placeholder={t("org:searchMember")}
                  className="h-8 bg-card pl-7 text-xs"
                />
              </span>
              {/* A bordered chip and not a filled control: it narrows what is
                  already on screen, and giving it the same weight as the
                  search box made two things look like one form to fill in. */}
              <Picker
                aria-label={t("org:role")}
                value={filtroRol}
                onChange={setFiltroRol}
                options={[
                  { value: "", label: t("org:roleAny") },
                  ...["admin", "member", "viewer"].map((r) => ({ value: r, label: r })),
                ]}
                className="text-xs text-muted-foreground"
              />
              {/* What each role actually means, next to the control that sets
                  it. Three words each; without them the dropdown asks a
                  question most people answer by guessing. */}
              <span className="ml-auto text-[11px] text-muted-foreground">
                admin manages · member writes · viewer only reads
              </span>
            </div>
            {/* On `card`, like every other surface that holds content. The
                tokens set the palette but not which surface each thing sits on,
                so this stayed on the page background — the darkest tone — and
                read as a hole rather than as a panel. */}
            <div className="overflow-hidden rounded-xl border bg-card">
              {/* Roomier than the shared table's default `px-2`. A members list
                  is read across — name, then email, then role — and at that
                  padding the columns run into each other. */}
              <Table className="[&_td]:px-3.5 [&_td]:py-2.5 [&_th]:px-3.5">
                <TableHeader>
                  <TableRow>
                    <TableHead>{t("org:thUser")}</TableHead>
                    <TableHead>{t("org:thEmail")}</TableHead>
                    <TableHead className="w-40">{t("org:thRole")}</TableHead>
                    <TableHead className="w-28">{t("org:thActivity")}</TableHead>
                    <TableHead className="text-right w-16">{t("org:thActions")}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {loading ? (
                    <TableRow>
                      <TableCell colSpan={3} className="text-center text-sm text-muted-foreground py-6">
                        <RowsSkeleton label={t("common:servers.loading")} rows={3} />
                      </TableCell>
                    </TableRow>
                  ) : (
                    visibles.map((m) => (
                      <TableRow key={m.userId}>
                        <TableCell className="font-medium">
                          <MemberName member={m} />
                        </TableCell>
                        <TableCell className="truncate text-xs text-muted-foreground">
                          {m.email || "—"}
                        </TableCell>
                        <TableCell>
                          {canManage ? (
                            <Select
                              value={m.role}
                              onValueChange={(v) => v && changeRole(m.userId, v as OrgRole)}
                            >
                              <SelectTrigger className="w-32 capitalize">
                                <SelectValue />
                              </SelectTrigger>
                              <SelectContent>
                                {ROLES.map((r) => (
                                  <SelectItem key={r} value={r} className="capitalize">
                                    {r}
                                  </SelectItem>
                                ))}
                              </SelectContent>
                            </Select>
                          ) : (
                            <span className="capitalize text-muted-foreground">{m.role}</span>
                          )}
                        </TableCell>
                        <TableCell className="text-xs text-muted-foreground">
                          {/* "never" and not an empty cell: a blank reads as
                              missing data, and this is a fact about the account
                              rather than a gap in what we know about it. */}
                          {desde(m.lastSeenAt)}
                        </TableCell>
                        <TableCell className="text-right">
                          <span className="flex items-center justify-end gap-1">
                            {m.userId === myId && (
                              <span className="rounded bg-muted px-1 text-[10px] text-muted-foreground">
                                you
                              </span>
                            )}
                            {canManage && m.setupPending && (
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => void resendLink(m)}
                                title={t("common:account.resend")}
                                aria-label={t("common:account.resend")}
                              >
                                <RotateCw className="size-3" />
                              </Button>
                            )}
                            {canManage && (
                              <Button
                                variant="ghost"
                                size="sm"
                                className="text-destructive hover:text-destructive"
                                onClick={() => kick(m)}
                              >
                                <Trash2 className="size-3" />
                              </Button>
                            )}
                          </span>
                        </TableCell>
                      </TableRow>
                    ))
                  )}
                </TableBody>
              </Table>
            </div>
          </section>
          </>
        )}

        {pestana === "members" && (
          <p className="rounded-md border bg-muted/20 px-3 py-2 text-xs text-muted-foreground">
            Guests are not listed here: they reach DevTools and nothing else, and
            they do not belong to the organization.
          </p>
        )}

        {/* With the organization as `key`: what each part has asked for or has
            half written is of that one, and starts again with another. Except
            the integrations: a key is shown only once, and would go with it. */}
        {pestana === "invites" && (
          <OrgInvitations
            key={current.id}
            orgId={current.id}
            orgName={current.name}
            invites={invites}
            setInvites={setInvites}
            canManage={canManage}
            defaultRole={current.defaultInviteRole ?? "member"}
            onAdded={refresh}
          />
        )}

        {pestana === "spaces" && <OrgSpaces key={current.id} canManage={canManage} />}

        {pestana === "general" && <OrgGeneral key={current.id} org={current} canManage={canManage} />}

        {pestana === "integrations" && <OrgIntegrations canManage={canManage} />}

        {pestana === "github" && <OrgGitHub key={current.id} canManage={canManage} />}

        {pestana === "meetings" && <OrgMeetings key={current.id} canManage={canManage} />}

        {pestana === "skills" && <OrgSkills key={current.id} canWrite={!!rights?.writeSkills} />}

      </div>
    </div>
  );
}
