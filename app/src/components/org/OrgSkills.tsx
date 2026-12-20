import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Copy,
  FileCode2,
  GitBranch,
  History,
  Pencil,
  Plus,
  RotateCw,
  Search,
  Sparkles,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { useConfirm } from "@/components/ConfirmDialog";
import OrgSkillDialog from "@/components/org/OrgSkillDialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import Picker from "@/components/ui/picker";
import { RowsSkeleton } from "@/components/ui/skeletons";
import { copyText } from "@/lib/clipboard";
import { fechaConAno } from "@/lib/fechas";
import { useT } from "@/lib/i18n";
import {
  deleteOrgSkill,
  getOrgSkill,
  listOrgSkills,
  updateOrgSkill,
} from "@/lib/org-skills";
import { cn } from "@/lib/utils";
import { useOrgsStore } from "@/store/orgs.store";
import { useTasksStore } from "@/store/tasks.store";
import type { OrgSkillDetail, OrgSkillSummary } from "@/types/org-skill";

type DetailTab = "rendered" | "parts" | "history";

export default function OrgSkills({ canWrite = false }: { canWrite?: boolean }) {
  const { t } = useT();
  const confirm = useConfirm();
  const orgId = useOrgsStore((s) => s.currentOrgId);
  const spaces = useTasksStore((s) => s.tree);
  const fetchTree = useTasksStore((s) => s.fetchTree);

  const [skills, setSkills] = useState<OrgSkillSummary[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [search, setSearch] = useState("");
  const [spaceFilter, setSpaceFilter] = useState("");

  const [selectedSlug, setSelectedSlug] = useState<string | null>(null);
  const [selectedVersion, setSelectedVersion] = useState<number | undefined>(undefined);
  const [detail, setDetail] = useState<OrgSkillDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailTab, setDetailTab] = useState<DetailTab>("rendered");

  const [dialogOpen, setDialogOpen] = useState(false);
  const [editingSkill, setEditingSkill] = useState<OrgSkillDetail | null>(null);

  const spaceNames = useMemo(() => {
    const map = new Map<string, string>();
    for (const sp of spaces) map.set(sp.id, sp.name);
    return map;
  }, [spaces]);

  const loadSkills = useCallback(async () => {
    if (!orgId) return;
    setLoading(true);
    setLoadError(null);
    try {
      const data = await listOrgSkills(orgId, { includeDisabled: true });
      setSkills(data);
      setSelectedSlug((prev) => {
        if (prev && data.some((s) => s.slug === prev)) return prev;
        return data[0]?.slug ?? null;
      });
    } catch (err) {
      setLoadError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [orgId]);

  useEffect(() => {
    fetchTree().catch(() => {});
  }, [fetchTree]);

  useEffect(() => {
    setSelectedSlug(null);
    setSelectedVersion(undefined);
    setDetail(null);
    void loadSkills();
  }, [loadSkills]);

  useEffect(() => {
    if (!orgId || !selectedSlug) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setDetailLoading(true);
    getOrgSkill(orgId, selectedSlug, selectedVersion)
      .then((d) => {
        if (!cancelled) setDetail(d);
      })
      .catch((err) => {
        if (!cancelled) {
          toast.error(t("org:skills.errLoadDetail"), {
            description: err instanceof Error ? err.message : String(err),
          });
        }
      })
      .finally(() => {
        if (!cancelled) setDetailLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [orgId, selectedSlug, selectedVersion, t]);

  const visibleSkills = useMemo(() => {
    const q = search.trim().toLowerCase();
    return skills.filter((s) => {
      if (spaceFilter === "__org__" && s.spaceId) return false;
      if (spaceFilter && spaceFilter !== "__org__" && s.spaceId !== spaceFilter) return false;
      if (!q) return true;
      return (
        s.name.toLowerCase().includes(q) ||
        s.slug.toLowerCase().includes(q) ||
        s.description.toLowerCase().includes(q)
      );
    });
  }, [skills, search, spaceFilter]);

  const toggleEnabled = async (sk: OrgSkillDetail) => {
    if (!orgId) return;
    try {
      const updated = await updateOrgSkill(orgId, sk.id, { enabled: !sk.enabled });
      setDetail(updated);
      setSkills((prev) =>
        prev.map((item) => (item.id === updated.id ? { ...item, enabled: updated.enabled } : item)),
      );
      toast.success(updated.enabled ? t("org:skills.enabledToast") : t("org:skills.disabledToast"));
    } catch (err) {
      toast.error(t("org:skills.errSave"), {
        description: err instanceof Error ? err.message : String(err),
      });
    }
  };

  const handleDelete = async (sk: OrgSkillDetail) => {
    if (!orgId) return;
    const ok = await confirm({
      title: t("org:skills.deleteTitle", { name: sk.name }),
      description: t("org:skills.deleteBody", { slug: sk.slug }),
      confirmText: t("org:delete"),
      destructive: true,
    });
    if (!ok) return;
    try {
      await deleteOrgSkill(orgId, sk.id);
      toast.success(t("org:skills.deletedToast"));
      setSelectedVersion(undefined);
      setDetail(null);
      await loadSkills();
    } catch (err) {
      toast.error(t("org:skills.errDelete"), {
        description: err instanceof Error ? err.message : String(err),
      });
    }
  };

  const handleSaved = (saved: OrgSkillDetail) => {
    setSelectedSlug(saved.slug);
    setSelectedVersion(undefined);
    setDetail(saved);
    void loadSkills();
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-3">
        <p className="text-sm text-muted-foreground">{t("org:skills.lead")}</p>
        <span className="ml-auto flex items-center gap-2">
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => void loadSkills()}
            disabled={loading}
            aria-label={t("org:skills.refresh")}
          >
            <RotateCw className={cn("size-3.5", loading && "animate-spin")} />
          </Button>
          {canWrite && (
            <Button
              type="button"
              size="sm"
              onClick={() => {
                setEditingSkill(null);
                setDialogOpen(true);
              }}
            >
              <Plus className="mr-1 size-4" />
              {t("org:skills.newSkill")}
            </Button>
          )}
        </span>
      </div>

      <div className="flex flex-wrap items-center gap-3">
        <span className="relative max-w-xs flex-1">
          <Search className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("org:skills.searchPlaceholder")}
            className="h-8 bg-card pl-7 text-xs"
          />
        </span>
        <Picker
          aria-label={t("org:skills.fieldScope")}
          value={spaceFilter}
          onChange={setSpaceFilter}
          options={[
            { value: "", label: t("org:skills.allSpaces") },
            { value: "__org__", label: t("org:skills.orgWide") },
            ...spaces.map((sp) => ({ value: sp.id, label: sp.name })),
          ]}
          className="text-xs text-muted-foreground"
        />
      </div>

      {loadError ? (
        <div className="flex items-center justify-between rounded-xl border border-destructive/40 bg-card p-4 text-sm">
          <span className="text-destructive">{loadError}</span>
          <Button type="button" size="sm" variant="outline" onClick={() => void loadSkills()}>
            {t("org:skills.retry")}
          </Button>
        </div>
      ) : loading && skills.length === 0 ? (
        <div className="rounded-xl border bg-card p-4">
          <RowsSkeleton label={t("common:servers.loading")} rows={4} />
        </div>
      ) : visibleSkills.length === 0 ? (
        <div className="rounded-xl border border-dashed px-4 py-10 text-center">
          <Sparkles className="mx-auto mb-2 size-6 text-muted-foreground" />
          <p className="text-sm font-medium">{t("org:skills.emptyTitle")}</p>
          <p className="mt-1 text-xs text-muted-foreground">{t("org:skills.emptyBody")}</p>
        </div>
      ) : (
        <div className="grid gap-4 lg:grid-cols-[minmax(260px,340px)_1fr]">
          <ul className="space-y-2">
            {visibleSkills.map((sk) => {
              const active = sk.slug === selectedSlug;
              const scopeLabel = sk.spaceId
                ? (spaceNames.get(sk.spaceId) ?? t("org:skills.spaceScoped"))
                : t("org:skills.orgWide");
              return (
                <li key={sk.id}>
                  <button
                    type="button"
                    onClick={() => {
                      setSelectedSlug(sk.slug);
                      setSelectedVersion(undefined);
                    }}
                    className={cn(
                      "w-full rounded-xl border bg-card p-3 text-left transition-colors",
                      active ? "border-primary ring-1 ring-primary/30" : "hover:border-foreground/20",
                    )}
                  >
                    <div className="flex items-center gap-2">
                      <span className="min-w-0 flex-1 truncate text-sm font-medium">{sk.name}</span>
                      <Badge variant="secondary" className="font-mono text-[11px]">
                        {`v${sk.version}`}
                      </Badge>
                      <Badge variant={sk.enabled ? "outline" : "destructive"} className="text-[11px]">
                        {sk.enabled ? t("org:skills.enabled") : t("org:skills.disabled")}
                      </Badge>
                    </div>
                    <p className="mt-0.5 truncate font-mono text-[11px] text-muted-foreground">
                      {sk.slug}
                    </p>
                    <p className="mt-1 line-clamp-2 text-xs text-muted-foreground">{sk.description}</p>
                    <div className="mt-2 flex flex-wrap items-center gap-2 text-[11px] text-muted-foreground">
                      <span>{scopeLabel}</span>
                      <span>·</span>
                      <span>{t("org:skills.decisionCount", { count: sk.decisionIds?.length ?? 0 })}</span>
                      <span>·</span>
                      <span>{t("org:skills.fileCount", { count: sk.fileCount })}</span>
                    </div>
                  </button>
                </li>
              );
            })}
          </ul>

          <section className="min-w-0 rounded-xl border bg-card p-4">
            {detailLoading && !detail ? (
              <RowsSkeleton label={t("common:servers.loading")} rows={4} />
            ) : !detail ? (
              <p className="py-12 text-center text-sm text-muted-foreground">
                {t("org:skills.selectPrompt")}
              </p>
            ) : (
              <div className="space-y-4">
                <div className="flex flex-wrap items-start gap-3 border-b pb-3">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <h2 className="truncate text-base font-semibold">{detail.name}</h2>
                      <Badge variant="secondary" className="font-mono">
                        {`v${detail.effectiveVersion}`}
                      </Badge>
                      {detail.effectiveVersion !== detail.version && (
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          onClick={() => setSelectedVersion(undefined)}
                        >
                          {t("org:skills.backToLatest", { version: detail.version })}
                        </Button>
                      )}
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                      <span className="font-mono">{detail.slug}</span>
                      <span>·</span>
                      <span className="font-mono">{`sha256:${detail.renderedSha256.slice(0, 12)}`}</span>
                    </div>
                  </div>

                  {canWrite && (
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        onClick={() => void toggleEnabled(detail)}
                      >
                        {detail.enabled ? t("org:skills.disable") : t("org:skills.enable")}
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        onClick={() => {
                          setEditingSkill(detail);
                          setDialogOpen(true);
                        }}
                      >
                        <Pencil className="mr-1 size-3.5" />
                        {t("org:edit")}
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        className="text-destructive hover:text-destructive"
                        onClick={() => void handleDelete(detail)}
                        aria-label={t("org:delete")}
                      >
                        <Trash2 className="size-3.5" />
                      </Button>
                    </div>
                  )}
                </div>

                <div className="flex flex-wrap gap-2 border-b pb-2 text-xs">
                  <button
                    type="button"
                    onClick={() => setDetailTab("rendered")}
                    className={cn(
                      "motion-press inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 transition-colors",
                      detailTab === "rendered"
                        ? "bg-muted font-medium text-foreground"
                        : "text-muted-foreground hover:text-foreground",
                    )}
                  >
                    <FileCode2 className="size-3.5" />
                    {t("org:skills.tabRendered")}
                  </button>
                  <button
                    type="button"
                    onClick={() => setDetailTab("parts")}
                    className={cn(
                      "motion-press inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 transition-colors",
                      detailTab === "parts"
                        ? "bg-muted font-medium text-foreground"
                        : "text-muted-foreground hover:text-foreground",
                    )}
                  >
                    <GitBranch className="size-3.5" />
                    {t("org:skills.tabParts")}
                  </button>
                  <button
                    type="button"
                    onClick={() => setDetailTab("history")}
                    className={cn(
                      "motion-press inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 transition-colors",
                      detailTab === "history"
                        ? "bg-muted font-medium text-foreground"
                        : "text-muted-foreground hover:text-foreground",
                    )}
                  >
                    <History className="size-3.5" />
                    {t("org:skills.tabHistory", { count: detail.versions.length })}
                  </button>
                </div>

                {detailTab === "rendered" && (
                  <div className="space-y-2">
                    <div className="flex items-center justify-between">
                      <span className="text-xs text-muted-foreground">
                        {t("org:skills.renderedHint")}
                      </span>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        onClick={() => {
                          void copyText(detail.renderedMarkdown);
                          toast.success(t("org:skills.copied"));
                        }}
                      >
                        <Copy className="mr-1 size-3.5" />
                        {t("org:skills.copyMarkdown")}
                      </Button>
                    </div>
                    <pre className="max-h-[420px] overflow-auto rounded-lg border bg-background p-3 font-mono text-xs whitespace-pre-wrap">
                      {detail.renderedMarkdown}
                    </pre>
                  </div>
                )}

                {detailTab === "parts" && (
                  <div className="space-y-4">
                    <div className="space-y-2">
                      <h3 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                        {t("org:skills.resolvedDecisionsTitle")}
                      </h3>
                      {detail.resolvedDecisions.length === 0 ? (
                        <p className="text-xs text-muted-foreground">
                          {t("org:skills.noDecisions")}
                        </p>
                      ) : (
                        <ul className="space-y-2">
                          {detail.resolvedDecisions.map((d) => (
                            <li key={d.id} className="rounded-lg border bg-background p-3 text-xs">
                              <div className="flex flex-wrap items-center gap-2">
                                <span className="font-medium">{d.title}</span>
                                <span className="font-mono text-[11px] text-muted-foreground">
                                  {d.id}
                                </span>
                                {d.superseded && (
                                  <Badge variant="outline" className="text-[10px]">
                                    {t("org:skills.supersededHead")}
                                  </Badge>
                                )}
                              </div>
                              {d.body && (
                                <p className="mt-1.5 whitespace-pre-wrap text-muted-foreground">
                                  {d.body}
                                </p>
                              )}
                            </li>
                          ))}
                        </ul>
                      )}
                    </div>

                    <div className="space-y-2">
                      <h3 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                        {t("org:skills.supportingFilesTitle")}
                      </h3>
                      {detail.files.length === 0 ? (
                        <p className="text-xs text-muted-foreground">{t("org:skills.noFiles")}</p>
                      ) : (
                        <ul className="space-y-2">
                          {detail.files.map((f) => (
                            <li key={f.path} className="rounded-lg border bg-background p-3">
                              <div className="mb-1.5 font-mono text-xs font-medium">{f.path}</div>
                              <pre className="max-h-48 overflow-auto font-mono text-[11px] whitespace-pre-wrap text-muted-foreground">
                                {f.content}
                              </pre>
                            </li>
                          ))}
                        </ul>
                      )}
                    </div>
                  </div>
                )}

                {detailTab === "history" && (
                  <ul className="space-y-2">
                    {detail.versions.map((v) => {
                      const viewing = detail.effectiveVersion === v.version;
                      return (
                        <li
                          key={v.id}
                          className="flex flex-wrap items-center gap-3 rounded-lg border bg-background p-2.5 text-xs"
                        >
                          <Badge variant={viewing ? "default" : "secondary"} className="font-mono">
                            {`v${v.version}`}
                          </Badge>
                          <div className="min-w-0 flex-1">
                            <p className="truncate font-medium">
                              {v.changeNote || t("org:skills.noChangeNote")}
                            </p>
                            <p className="text-[11px] text-muted-foreground">
                              {v.createdByName || v.createdById} · {fechaConAno(v.createdAt)} ·{" "}
                              <span className="font-mono">{v.renderedSha256.slice(0, 10)}</span>
                            </p>
                          </div>
                          {!viewing && (
                            <Button
                              type="button"
                              size="sm"
                              variant="outline"
                              onClick={() => setSelectedVersion(v.version)}
                            >
                              {t("org:skills.inspectVersion")}
                            </Button>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                )}
              </div>
            )}
          </section>
        </div>
      )}

      {orgId && (
        <OrgSkillDialog
          open={dialogOpen}
          onOpenChange={setDialogOpen}
          orgId={orgId}
          spaces={spaces}
          initial={editingSkill}
          onSaved={handleSaved}
        />
      )}
    </div>
  );
}
