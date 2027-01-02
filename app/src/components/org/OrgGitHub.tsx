import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { Link } from "react-router-dom";
import { BookOpen, ExternalLink, Github, Loader2, RefreshCw, Search, Workflow } from "lucide-react";
import { desde } from "@/lib/desde";
import { openExternal } from "@/lib/platform";
import { useT } from "@/lib/i18n";
import { codigoDe } from "@/lib/api";
import { askOrg, type GitHubRepo, type GitHubStatus, type GitHubUnbound } from "@/lib/core/org";
import { phraseFor } from "@/lib/server-errors";
import { useOrgsStore } from "@/store/orgs.store";
import { useRepoDocs } from "@/store/repo-docs.store";
import { useTasksStore } from "@/store/tasks.store";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { RepoChange } from "cac-web";
import Picker from "@/components/ui/picker";
import { useOptionalConfirm } from "@/components/ConfirmDialog";

/**
 * La GitHub App de esta org: qué cuentas de GitHub la tienen instalada, y a
 * qué espacio va cada repo.
 *
 * Un repo enlazado a un espacio deja una línea en la tarea que nombre cada
 * commit o PR (`cac#12`, o el folio del cliente). Las líneas son internas: el
 * cliente no lee los mensajes de commit del equipo. Un repo sin enlazar no
 * hace nada, y así empieza cada uno.
 */
export default function OrgGitHub({ canManage }: { canManage: boolean }) {
  const { t } = useT();
  const orgId = useOrgsStore((s) => s.currentOrgId);
  const tree = useTasksStore((s) => s.tree);
  const fetchTree = useTasksStore((s) => s.fetchTree);
  const [status, setStatus] = useState<GitHubStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [syncing, setSyncing] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const fetchRepoDocs = useRepoDocs((s) => s.fetchSpace);
  const confirm = useOptionalConfirm();

  const load = useCallback(async () => {
    if (!orgId) return;
    try {
      const answer = await askOrg<GitHubStatus>({ ask: "gitHub", orgId });
      if (useOrgsStore.getState().currentOrgId === orgId) setStatus(answer);
    } catch (e) {
      toast.error(phraseFor(codigoDe(e), t("org:github.loadFailed")));
    }
  }, [orgId, t]);

  useEffect(() => {
    void load();
    if (tree.length === 0) void fetchTree().catch(() => {});
  }, [load, tree.length, fetchTree]);

  // Los espacios con tareas de esta org: la sala «general» no tiene.
  const spaces = tree.filter((s) => s.orgId === orgId && s.kind !== "general");

  const connect = async () => {
    if (!orgId) return;
    setBusy(true);
    try {
      await openExternal(await askOrg<string>({ ask: "gitHubLink", orgId }));
      toast.info(t("org:github.finishInBrowser"));
    } catch (e) {
      toast.error(phraseFor(codigoDe(e), t("org:github.connectFailed")));
    } finally {
      setBusy(false);
    }
  };

  const update = async (repo: GitHubRepo, change: RepoChange) => {
    if (!orgId) return;
    try {
      const saved = await askOrg<GitHubRepo>({ ask: "updateRepo", orgId, repo, change });
      setStatus((s) => (s ? { ...s, repos: s.repos.map((r) => (r.id === saved.id ? saved : r)) } : s));
      // El panel de Documentación, al día con lo que se acaba de cambiar.
      for (const sp of new Set([repo.spaceId, saved.spaceId])) if (sp) void fetchRepoDocs(sp, true).catch(() => {});
    } catch (e) {
      toast.error(phraseFor(codigoDe(e), t("org:github.saveFailed")));
    }
  };

  // Una instalación sin org (sólo la ve un superadmin): se ata a esta org
  // preguntando antes, con su cuenta y sus repos a la vista, porque una vez
  // atada no se la lleva otra org.
  const adopt = async (inst: GitHubUnbound) => {
    if (!orgId) return;
    if (confirm) {
      const ok = await confirm({
        title: t("org:github.adoptTitle", { account: inst.accountLogin || inst.installationId }),
        description: t("org:github.adoptBody", { repos: inst.repos.join(", ") || "—" }),
        confirmText: t("org:github.adopt"),
      });
      if (!ok) return;
    }
    setBusy(true);
    try {
      await askOrg({ ask: "adoptInstallation", orgId, installationId: inst.installationId });
      toast.success(t("org:github.adopted", { account: inst.accountLogin }));
      await load();
    } catch (e) {
      toast.error(phraseFor(codigoDe(e), t("org:github.adoptFailed")));
    } finally {
      setBusy(false);
    }
  };

  // Los docs del repo, a mano: por si se perdió un push.
  const syncDocs = async (repo: GitHubRepo) => {
    if (!orgId) return;
    setSyncing(repo.id);
    try {
      const saved = await askOrg<GitHubRepo>({ ask: "syncRepoDocs", orgId, repoId: repo.id });
      setStatus((s) => (s ? { ...s, repos: s.repos.map((r) => (r.id === saved.id ? saved : r)) } : s));
      if (saved.spaceId) void fetchRepoDocs(saved.spaceId, true).catch(() => {});
      toast.success(t("work:repoDocs.synced_ok"));
    } catch {
      toast.error(t("work:repoDocs.syncFailed"));
    } finally {
      setSyncing(null);
    }
  };

  const q = query.trim().toLowerCase();
  const shownRepos = (status?.repos ?? [])
    .filter((r) => !q || r.fullName.toLowerCase().includes(q))
    .sort((a, b) => Number(!!b.spaceId) - Number(!!a.spaceId) || a.fullName.localeCompare(b.fullName));

  if (!status) {
    return <Loader2 className="size-4 animate-spin text-muted-foreground" />;
  }
  if (!status.configured) {
    return <p className="text-sm text-muted-foreground">{t("org:github.notConfigured")}</p>;
  }

  return (
    <div className="max-w-3xl space-y-4">
      <div className="space-y-1">
        <p className="text-sm text-muted-foreground">{t("org:github.lead")}</p>
        <p className="text-xs text-muted-foreground">{t("org:github.syntax")}</p>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        {status.installations.map((i) => (
          <Badge key={i.id} variant="secondary" className="gap-1">
            <Github className="size-3" /> {i.accountLogin || i.installationId}
          </Badge>
        ))}
        {status.installations.length === 0 && (
          <span className="text-sm text-muted-foreground">{t("org:github.noInstallations")}</span>
        )}
        <span className="flex-1" />
        <Button variant="ghost" size="sm" onClick={() => void load()} aria-label={t("org:github.reload")}>
          <RefreshCw className="size-3.5" />
        </Button>
        {canManage && (
          <Button variant="outline" size="sm" disabled={busy} onClick={() => void connect()}>
            <ExternalLink className="mr-1 size-3.5" />
            {status.installations.length === 0 ? t("org:github.connect") : t("org:github.connectAnother")}
          </Button>
        )}
      </div>

      {canManage && status.unbound.length > 0 && (
        <div className="space-y-2 rounded-md border border-dashed p-3">
          <p className="text-sm font-medium">{t("org:github.unboundTitle")}</p>
          <p className="text-xs text-muted-foreground">{t("org:github.unboundLead")}</p>
          <ul className="space-y-1.5">
            {status.unbound.map((inst) => (
              <li key={inst.installationId} className="flex flex-wrap items-center gap-2 text-sm">
                <Github className="size-3.5" />
                <span className="font-medium">{inst.accountLogin || inst.installationId}</span>
                <span className="min-w-0 flex-1 truncate font-mono text-xs text-muted-foreground">{inst.repos.join(", ")}</span>
                <Button variant="outline" size="sm" disabled={busy} onClick={() => void adopt(inst)}>
                  {t("org:github.adopt")}
                </Button>
              </li>
            ))}
          </ul>
        </div>
      )}

      {/* Una instalación de una cuenta entera trae decenas de repos: se busca
          por nombre, y los atados a un espacio van primero, que son los que
          se vienen a tocar. */}
      {status.repos.length > 0 && (
        <div className="relative max-w-sm">
          <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("org:github.filter")}
            aria-label={t("org:github.filter")}
            className="h-8 pl-8 text-sm"
          />
        </div>
      )}

      {status.repos.length > 0 && shownRepos.length === 0 && (
        <p className="text-sm text-muted-foreground">{t("org:github.noMatch")}</p>
      )}

      {shownRepos.length > 0 && (
        <ul className="divide-y rounded-md border">
          {shownRepos.map((repo) => (
            <li key={repo.id} className="flex flex-wrap items-center gap-3 px-3 py-2 text-sm">
              <span className="min-w-0 flex-1 truncate font-mono text-xs">{repo.fullName}</span>
              {/* La actividad de CI de este repo (R9): misma org, así que un enlace llano. */}
              <Link
                to={`/activity?repo=${encodeURIComponent(repo.fullName)}`}
                className="inline-flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
                title={t("org:github.activityOf", { repo: repo.fullName })}
              >
                <Workflow className="size-3.5" />
                {t("common:deploy.activity")}
              </Link>
              <Picker
                aria-label={t("org:github.spaceFor", { repo: repo.fullName })}
                disabled={!canManage}
                value={repo.spaceId}
                onChange={(v) => void update(repo, { spaceId: v })}
                options={[
                  { value: "", label: t("org:github.notLinked") },
                  ...spaces.map((s) => ({ value: s.id, label: s.name })),
                ]}
              />
              <label className="flex items-center gap-1.5 text-xs text-muted-foreground" title={t("org:github.bareRefsHint")}>
                <input
                  type="checkbox"
                  checked={repo.bareRefs}
                  disabled={!canManage || !repo.spaceId}
                  onChange={(e) => void update(repo, { bareRefs: e.target.checked })}
                />
                {t("org:github.bareRefs")}
              </label>
              {/* Sus .md en Documentación (docs as code): sólo con el repo atado. */}
              {repo.spaceId && (
                <div className="flex w-full flex-wrap items-center gap-3 text-xs text-muted-foreground">
                  <label className="flex items-center gap-1.5">
                    <input
                      type="checkbox"
                      checked={repo.showDocs}
                      disabled={!canManage}
                      onChange={(e) => void update(repo, { showDocs: e.target.checked })}
                    />
                    <BookOpen className="size-3.5" />
                    {t("work:repoDocs.showDocs")}
                  </label>
                  {repo.showDocs && (
                    <>
                      <span>
                        {repo.docsState === "truncated"
                          ? t("work:repoDocs.state.truncated")
                          : repo.docsState === "error"
                            ? t("work:repoDocs.state.error")
                            : repo.docsSyncedAt
                              ? t("work:repoDocs.synced", { when: desde(repo.docsSyncedAt) })
                              : t("work:repoDocs.never")}
                      </span>
                      {canManage && (
                        <Button
                          variant="ghost"
                          size="sm"
                          className="h-6 px-2 text-xs"
                          disabled={syncing === repo.id}
                          onClick={() => void syncDocs(repo)}
                        >
                          <RefreshCw className={syncing === repo.id ? "size-3 animate-spin" : "size-3"} />
                          {t("work:repoDocs.sync")}
                        </Button>
                      )}
                    </>
                  )}
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
