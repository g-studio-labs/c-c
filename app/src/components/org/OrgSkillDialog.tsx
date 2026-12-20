import { useEffect, useState } from "react";
import { Plus, Trash2, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import Picker from "@/components/ui/picker";
import { useT } from "@/lib/i18n";
import {
  createOrgSkill,
  searchOrgDecisions,
  slugifySkillName,
  updateOrgSkill,
  validateSkillFilePath,
  validateSkillSlug,
} from "@/lib/org-skills";
import type { SpaceTree } from "@/types/task";
import type {
  DecisionSearchCandidate,
  OrgSkillDetail,
  OrgSkillFile,
} from "@/types/org-skill";

interface OrgSkillDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  orgId: string;
  spaces: SpaceTree[];
  initial?: OrgSkillDetail | null;
  onSaved: (skill: OrgSkillDetail) => void;
}

export default function OrgSkillDialog({
  open,
  onOpenChange,
  orgId,
  spaces,
  initial,
  onSaved,
}: OrgSkillDialogProps) {
  const { t } = useT();
  const isEditing = !!initial;

  const [name, setName] = useState("");
  const [slug, setSlug] = useState("");
  const [slugEdited, setSlugEdited] = useState(false);
  const [description, setDescription] = useState("");
  const [body, setBody] = useState("");
  const [spaceId, setSpaceId] = useState("");
  const [enabled, setEnabled] = useState(true);
  const [decisionIds, setDecisionIds] = useState<string[]>([]);
  const [decisionTitles, setDecisionTitles] = useState<Record<string, string>>({});
  const [decisionQuery, setDecisionQuery] = useState("");
  const [decisionHits, setDecisionHits] = useState<DecisionSearchCandidate[]>([]);
  const [manualDecisionId, setManualDecisionId] = useState("");
  const [files, setFiles] = useState<OrgSkillFile[]>([]);
  const [changeNote, setChangeNote] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!open) return;
    if (initial) {
      setName(initial.name);
      setSlug(initial.slug);
      setSlugEdited(true);
      setDescription(initial.description);
      setBody(initial.body);
      setSpaceId(initial.spaceId ?? "");
      setEnabled(initial.enabled);
      setDecisionIds(initial.decisionIds ?? []);
      const titles: Record<string, string> = {};
      for (const d of initial.resolvedDecisions ?? []) {
        titles[d.id] = d.title;
        if (d.resolvedFromId) titles[d.resolvedFromId] = d.title;
      }
      setDecisionTitles(titles);
      setFiles(initial.files ?? []);
      setChangeNote("");
    } else {
      setName("");
      setSlug("");
      setSlugEdited(false);
      setDescription("");
      setBody("");
      setSpaceId("");
      setEnabled(true);
      setDecisionIds([]);
      setDecisionTitles({});
      setFiles([]);
      setChangeNote("");
    }
    setDecisionQuery("");
    setDecisionHits([]);
    setManualDecisionId("");
  }, [open, initial]);

  useEffect(() => {
    if (!open || !orgId) return;
    const q = decisionQuery.trim();
    if (q.length < 2) {
      setDecisionHits([]);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      searchOrgDecisions(orgId, q)
        .then((hits) => {
          if (!cancelled) setDecisionHits(hits);
        })
        .catch(() => {
          if (!cancelled) setDecisionHits([]);
        });
    }, 200);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [open, orgId, decisionQuery]);

  const handleNameChange = (value: string) => {
    setName(value);
    if (!isEditing && !slugEdited) {
      setSlug(slugifySkillName(value));
    }
  };

  const addDecision = (id: string, title?: string) => {
    const clean = id.trim();
    if (!clean) return;
    if (!decisionIds.includes(clean)) {
      setDecisionIds((prev) => [...prev, clean]);
    }
    if (title) {
      setDecisionTitles((prev) => ({ ...prev, [clean]: title }));
    }
  };

  const removeDecision = (id: string) => {
    setDecisionIds((prev) => prev.filter((item) => item !== id));
  };

  const addFileRow = () => {
    setFiles((prev) => [...prev, { path: "references/notes.md", content: "" }]);
  };

  const updateFileRow = (index: number, patch: Partial<OrgSkillFile>) => {
    setFiles((prev) => prev.map((f, i) => (i === index ? { ...f, ...patch } : f)));
  };

  const removeFileRow = (index: number) => {
    setFiles((prev) => prev.filter((_, i) => i !== index));
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!isEditing) {
      const slugErr = validateSkillSlug(slug);
      if (slugErr) {
        toast.error(
          slugErr === "reserved-slug"
            ? t("org:skills.errReservedSlug")
            : t("org:skills.errInvalidSlug"),
        );
        return;
      }
    }
    if (!name.trim() || !description.trim() || !body.trim()) {
      toast.error(t("org:skills.errRequiredFields"));
      return;
    }
    const seenPaths = new Set<string>();
    for (const f of files) {
      if (validateSkillFilePath(f.path)) {
        toast.error(t("org:skills.errInvalidFilePath"));
        return;
      }
      const p = f.path.trim();
      if (seenPaths.has(p)) {
        toast.error(t("org:skills.errDuplicateFile"));
        return;
      }
      seenPaths.add(p);
    }

    setSaving(true);
    try {
      const cleanFiles = files.map((f) => ({ path: f.path, content: f.content }));
      const saved = isEditing
        ? await updateOrgSkill(orgId, initial!.id, {
            name: name.trim(),
            description: description.trim(),
            body,
            spaceId,
            decisionIds,
            files: cleanFiles,
            enabled,
            changeNote: changeNote.trim(),
          })
        : await createOrgSkill(orgId, {
            slug: slug.trim(),
            name: name.trim(),
            description: description.trim(),
            body,
            spaceId,
            decisionIds,
            files: cleanFiles,
            enabled,
            changeNote: changeNote.trim(),
          });
      toast.success(isEditing ? t("org:skills.updated") : t("org:skills.created"));
      onSaved(saved);
      onOpenChange(false);
    } catch (err) {
      toast.error(t("org:skills.errSave"), {
        description: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90vh] max-w-2xl overflow-y-auto">
        <DialogHeader>
          <DialogTitle>
            {isEditing ? t("org:skills.editTitle") : t("org:skills.createTitle")}
          </DialogTitle>
        </DialogHeader>

        <form onSubmit={submit} className="space-y-4">
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1">
              <label className="text-xs font-medium text-muted-foreground" htmlFor="skill-name">
                {t("org:skills.fieldName")}
              </label>
              <Input
                id="skill-name"
                value={name}
                onChange={(e) => handleNameChange(e.target.value)}
                placeholder={t("org:skills.namePlaceholder")}
                required
              />
            </div>

            <div className="space-y-1">
              <label className="text-xs font-medium text-muted-foreground" htmlFor="skill-slug">
                {t("org:skills.fieldSlug")}
              </label>
              <Input
                id="skill-slug"
                value={slug}
                disabled={isEditing}
                onChange={(e) => {
                  setSlugEdited(true);
                  setSlug(e.target.value.toLowerCase());
                }}
                placeholder={t("org:skills.slugPlaceholder")}
                className="font-mono text-xs"
                required
              />
            </div>
          </div>

          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1">
              <span className="block text-xs font-medium text-muted-foreground">
                {t("org:skills.fieldScope")}
              </span>
              <Picker
                aria-label={t("org:skills.fieldScope")}
                value={spaceId}
                onChange={setSpaceId}
                options={[
                  { value: "", label: t("org:skills.orgWide") },
                  ...spaces.map((sp) => ({ value: sp.id, label: sp.name })),
                ]}
              />
            </div>

            <div className="flex items-end pb-1">
              <label className="flex cursor-pointer items-center gap-2 text-xs">
                <input
                  type="checkbox"
                  checked={enabled}
                  onChange={(e) => setEnabled(e.target.checked)}
                />
                <span>{t("org:skills.fieldEnabled")}</span>
              </label>
            </div>
          </div>

          <div className="space-y-1">
            <label className="text-xs font-medium text-muted-foreground" htmlFor="skill-desc">
              {t("org:skills.fieldDescription")}
            </label>
            <Textarea
              id="skill-desc"
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder={t("org:skills.descriptionPlaceholder")}
              rows={2}
              required
            />
          </div>

          <div className="space-y-1">
            <label className="text-xs font-medium text-muted-foreground" htmlFor="skill-body">
              {t("org:skills.fieldBody")}
            </label>
            <Textarea
              id="skill-body"
              value={body}
              onChange={(e) => setBody(e.target.value)}
              placeholder={t("org:skills.bodyPlaceholder")}
              className="min-h-[160px] font-mono text-xs"
              required
            />
          </div>

          <div className="space-y-2 rounded-lg border p-3">
            <div className="flex items-center justify-between">
              <span className="text-xs font-medium">{t("org:skills.fieldDecisions")}</span>
            </div>
            {decisionIds.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {decisionIds.map((id) => (
                  <span
                    key={id}
                    className="inline-flex items-center gap-1 rounded-md border bg-muted/40 px-2 py-0.5 text-xs"
                  >
                    <span className="max-w-[220px] truncate">
                      {decisionTitles[id] ? `${decisionTitles[id]} (${id.slice(0, 8)})` : id}
                    </span>
                    <button
                      type="button"
                      onClick={() => removeDecision(id)}
                      aria-label={t("org:skills.removeDecision")}
                      className="text-muted-foreground hover:text-foreground"
                    >
                      <X className="size-3" />
                    </button>
                  </span>
                ))}
              </div>
            )}
            <div className="grid gap-2 sm:grid-cols-2">
              <Input
                value={decisionQuery}
                onChange={(e) => setDecisionQuery(e.target.value)}
                placeholder={t("org:skills.searchDecisionsPlaceholder")}
                className="h-8 text-xs"
              />
              <div className="flex gap-1.5">
                <Input
                  value={manualDecisionId}
                  onChange={(e) => setManualDecisionId(e.target.value)}
                  placeholder={t("org:skills.decisionIdPlaceholder")}
                  className="h-8 font-mono text-xs"
                />
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  onClick={() => {
                    addDecision(manualDecisionId);
                    setManualDecisionId("");
                  }}
                >
                  {t("org:skills.add")}
                </Button>
              </div>
            </div>
            {decisionHits.length > 0 && (
              <ul className="max-h-32 divide-y overflow-auto rounded-md border text-xs">
                {decisionHits.map((hit) => (
                  <li key={hit.id} className="flex items-center justify-between gap-2 px-2.5 py-1.5">
                    <span className="min-w-0 flex-1 truncate">
                      <span className="font-medium">{hit.title}</span>
                      {hit.where && (
                        <span className="ml-1.5 text-muted-foreground">{hit.where}</span>
                      )}
                    </span>
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      onClick={() => addDecision(hit.id, hit.title)}
                    >
                      {t("org:skills.add")}
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </div>

          <div className="space-y-2 rounded-lg border p-3">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-medium">{t("org:skills.fieldFiles")}</span>
              <Button type="button" size="sm" variant="outline" onClick={addFileRow}>
                <Plus className="mr-1 size-3.5" />
                {t("org:skills.addFile")}
              </Button>
            </div>
            {files.length === 0 ? (
              <p className="text-xs text-muted-foreground">{t("org:skills.noFilesHint")}</p>
            ) : (
              <div className="space-y-2">
                {files.map((file, idx) => (
                  <div key={idx} className="space-y-1.5 rounded-md border bg-muted/20 p-2">
                    <div className="flex items-center gap-2">
                      <Input
                        value={file.path}
                        onChange={(e) => updateFileRow(idx, { path: e.target.value })}
                        placeholder={t("org:skills.filePathPlaceholder")}
                        className="h-8 font-mono text-xs"
                      />
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        onClick={() => removeFileRow(idx)}
                        aria-label={t("org:skills.removeFile")}
                        className="text-destructive hover:text-destructive"
                      >
                        <Trash2 className="size-3.5" />
                      </Button>
                    </div>
                    <Textarea
                      value={file.content}
                      onChange={(e) => updateFileRow(idx, { content: e.target.value })}
                      placeholder={t("org:skills.fileContentPlaceholder")}
                      className="min-h-[80px] font-mono text-xs"
                    />
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className="space-y-1">
            <label className="text-xs font-medium text-muted-foreground" htmlFor="skill-note">
              {t("org:skills.fieldChangeNote")}
            </label>
            <Input
              id="skill-note"
              value={changeNote}
              onChange={(e) => setChangeNote(e.target.value)}
              placeholder={t("org:skills.changeNotePlaceholder")}
            />
          </div>

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              {t("org:cancel")}
            </Button>
            <Button type="submit" disabled={saving}>
              {saving ? t("org:skills.saving") : isEditing ? t("org:skills.save") : t("org:create")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
