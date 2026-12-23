import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { api } from "@/lib/api";
import { useT } from "@/lib/i18n";
import { useConfirm } from "@/components/ConfirmDialog";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import Picker from "@/components/ui/picker";
import type { APIResponse } from "@/types/auth";
import type { PackageVersion, PinnedPackage, ProvisioningPackage } from "@/types/provisioning-package";

const base = (orgId: string) => `/api/v1/organizations/${orgId}/provisioning-packages`;

/** Las versiones de un paquete, la más nueva primero. `null` mientras cargan o si no se pudieron leer. */
export function usePackageVersions(orgId: string, packageId: string, attempt = 0) {
  const [state, setState] = useState<{ id: string; versions: PackageVersion[] | null; failed: boolean }>({ id: "", versions: null, failed: false });
  useEffect(() => {
    if (!packageId) return;
    let alive = true;
    setState((s) => (s.failed ? { id: "", versions: null, failed: false } : s));
    api
      .get<APIResponse<{ versions?: PackageVersion[] }>>(`${base(orgId)}/${packageId}`, true)
      .then((res) => alive && setState({ id: packageId, versions: res?.data?.versions ?? [], failed: false }))
      .catch(() => alive && setState({ id: packageId, versions: null, failed: true }));
    return () => {
      alive = false;
    };
  }, [orgId, packageId, attempt]);
  const current = state.id === packageId;
  return { versions: current ? state.versions : null, failed: current && state.failed };
}

/**
 * De dónde salen los playbooks de un servidor: un paquete de la organización y
 * una versión fijada. Publicar una nueva no mueve a nadie: se avisa y se cambia
 * a mano, con confirmación.
 */
export default function PackageSource({
  server,
  pinned,
  canEdit,
  busy,
  onChanged,
  example,
  attempt,
}: {
  server: { id: string; orgId: string; name: string };
  pinned: PinnedPackage | null;
  canEdit: boolean;
  busy: boolean;
  onChanged: () => void;
  /** Para la guía: datos fijos en vez de leer los de la organización. */
  example?: { packages: ProvisioningPackage[]; versions: PackageVersion[] };
  /** Sube cuando hay que volver a leer las versiones. */
  attempt?: number;
}) {
  const { t } = useT();
  const confirm = useConfirm();
  const [packages, setPackages] = useState<ProvisioningPackage[] | null>(example?.packages ?? null);
  const [failed, setFailed] = useState(false);
  const [chosen, setChosen] = useState("");
  const [chosenSeq, setChosenSeq] = useState(0);
  const [saving, setSaving] = useState(false);

  const load = useCallback(async () => {
    setFailed(false);
    try {
      const res = await api.get<APIResponse<ProvisioningPackage[]>>(base(server.orgId), true);
      setPackages(Array.isArray(res?.data) ? res.data : []);
    } catch {
      setFailed(true);
    }
  }, [server.orgId]);

  const isExample = !!example;
  useEffect(() => {
    if (!isExample) void load();
  }, [load, isExample]);

  const packageId = chosen || pinned?.id || "";
  const read = usePackageVersions(server.orgId, example ? "" : packageId, attempt);
  const versions = example?.versions ?? read.versions;
  const versionsFailed = read.failed;
  const latest = versions?.[0]?.seq ?? packages?.find((p) => p.id === packageId)?.current?.seq ?? 0;
  const seq = chosenSeq || (packageId === pinned?.id ? pinned.seq : latest);
  const pinnedLatest = packages?.find((p) => p.id === pinned?.id)?.current?.seq ?? 0;
  const name = packages?.find((p) => p.id === packageId)?.name ?? pinned?.name ?? "";

  const reason = !canEdit
    ? t("common:provisionSource.adminOnly")
    : busy
      ? t("common:provisionSource.busy")
      : !packageId
        ? t("common:provisionSource.pickFirst")
        : !seq
          ? t("common:provisionSource.noVersions")
          : packageId === pinned?.id && seq === pinned.seq
            ? t("common:provisionSource.alreadyPinned")
            : "";

  const put = async (body: { packageId: string; packageSeq?: number; note: string }) => {
    setSaving(true);
    try {
      await api.put(`/api/v1/servers/${server.id}/config`, body, true);
      toast.success(t("common:provisionSource.saved"));
      setChosen("");
      setChosenSeq(0);
      onChanged();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  };

  const pin = async () => {
    const ok = await confirm({
      title: t("common:provisionSource.pinTitle", { name, seq, server: server.name }),
      description: t("common:provisionSource.pinBody"),
      confirmText: t("common:provisionSource.pin", { seq }),
    });
    if (ok) await put({ packageId, packageSeq: seq, note: t("common:provisionSource.note", { name, seq }) });
  };

  const unpin = async () => {
    const ok = await confirm({
      title: t("common:provisionSource.unpinTitle", { server: server.name }),
      description: t("common:provisionSource.unpinBody"),
      confirmText: t("common:provisionSource.unpin"),
    });
    if (ok) await put({ packageId: "", note: t("common:provisionSource.unpinNote") });
  };

  if (failed) {
    return (
      <div className="space-y-2">
        <p className="text-destructive">{t("common:provisionSource.loadFailed")}</p>
        <Button variant="outline" size="sm" onClick={() => void load()}>
          {t("common:provisionSource.retry")}
        </Button>
      </div>
    );
  }
  if (!packages) return <p className="text-muted-foreground">{t("common:provisionSource.loading")}</p>;
  if (packages.length === 0 && !pinned) {
    return (
      <div className="space-y-1">
        <p className="font-medium">{t("common:provisionSource.emptyTitle")}</p>
        <p className="text-xs text-muted-foreground">{t("common:provisionSource.emptyBody")}</p>
      </div>
    );
  }
  return (
    <div className="space-y-2">
      {pinned && (
        <p>
          {t("common:provisionSource.pinned", { name: pinned.name, seq: pinned.seq })}
          {pinnedLatest > pinned.seq && (
            <span className="block text-xs text-amber-600 dark:text-amber-400">{t("common:provisionSource.newer", { seq: pinnedLatest })}</span>
          )}
        </p>
      )}
      <div className="space-y-1">
        <Label htmlFor="pkg-name" className="text-xs">{t("common:provisionSource.package")}</Label>
        <Picker
          id="pkg-name"
          aria-label={t("common:provisionSource.package")}
          value={packageId}
          onChange={(v) => {
            setChosen(v);
            setChosenSeq(0);
          }}
          options={packages.map((p) => ({ value: p.id, label: p.name }))}
          placeholder={t("common:provisionSource.pickPackage")}
          className="w-full"
          disabled={!canEdit}
        />
      </div>
      {packageId && (
        <div className="space-y-1">
          <Label htmlFor="pkg-version" className="text-xs">{t("common:provisionSource.version")}</Label>
          <Picker
            id="pkg-version"
            aria-label={t("common:provisionSource.version")}
            value={seq ? String(seq) : ""}
            onChange={(v) => setChosenSeq(Number(v))}
            options={(versions ?? []).map((v) => ({
              value: String(v.seq),
              label: [`v${v.seq}`, v.seq === latest ? t("common:provisionSource.latest") : "", v.note ?? ""].filter(Boolean).join(" · "),
            }))}
            placeholder={seq ? `v${seq}` : ""}
            className="w-full"
            disabled={!canEdit}
          />
          {versionsFailed && <p className="text-xs text-destructive">{t("common:provisionSource.loadFailed")}</p>}
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        <Button size="sm" disabled={!!reason || saving} onClick={() => void pin()}>
          {seq ? t("common:provisionSource.pin", { seq }) : t("common:provisionSource.pinNone")}
        </Button>
        {pinned && canEdit && (
          <Button variant="outline" size="sm" disabled={busy || saving} onClick={() => void unpin()}>
            {t("common:provisionSource.unpin")}
          </Button>
        )}
      </div>
      {reason && <p className="text-xs text-muted-foreground">{reason}</p>}
    </div>
  );
}
