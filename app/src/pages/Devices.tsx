import { useCallback, useEffect, useState } from "react";
import { CircleHelp, Globe, Monitor, Smartphone } from "lucide-react";
import { toast } from "sonner";

import { useConfirm } from "@/components/ConfirmDialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { fecha, fechaYHora } from "@/lib/fechas";
import { useT } from "@/lib/i18n";
import { isWebBuild } from "@/lib/platform";
import { renewPush } from "@/lib/push";
import { useAuthStore } from "@/store/auth.store";
import type { APIResponse } from "@/types/auth";

const ROUTE = "/api/v1/auth/sessions";

interface DeviceSession {
  id: string;
  kind: string;
  deviceName: string;
  deviceOs: string;
  version: string;
  signedInAt: string;
  lastUsedAt: string;
  current: boolean;
}

const KINDS = ["web", "desktop", "android", "ios"] as const;
const SYSTEMS: Record<string, string> = {
  linux: "Linux",
  macos: "macOS",
  windows: "Windows",
  android: "Android",
  ios: "iOS",
};

/**
 * Where the account is signed in. The naming rules are the ones in
 * `core/src/device_sessions.rs`, which the native apps use: change both.
 */
export default function Devices() {
  const { t } = useT();
  const confirm = useConfirm();
  const userId = useAuthStore((s) => s.session?.id);
  const [sessions, setSessions] = useState<DeviceSession[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setFailed(false);
    try {
      const res = await api.get<APIResponse<DeviceSession[]>>(ROUTE);
      setSessions(res.data ?? []);
    } catch {
      setFailed(true);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const kindLabel = (kind: string) => {
    const known = KINDS.find((k) => k === kind);
    return known ? t(`nav:devices.kind.${known}`) : "";
  };
  const title = (s: DeviceSession) => s.deviceName || kindLabel(s.kind) || t("nav:devices.unknown");
  const details = (s: DeviceSession) => {
    const kind = s.deviceName ? kindLabel(s.kind) : "";
    const os = SYSTEMS[s.deviceOs] ?? s.deviceOs;
    // An Android phone would read «Android · Android».
    return [kind, os === kind ? "" : os, s.version].filter(Boolean).join(" · ");
  };

  /** Closes one device, or with none every device but this one. */
  const close = async (session?: DeviceSession) => {
    const ok = await confirm({
      title: t(session ? "nav:devices.closeTitle" : "nav:devices.closeOthersTitle"),
      description: session
        ? t("nav:devices.closeBody", { name: title(session) })
        : t("nav:devices.closeOthersBody"),
      confirmText: t(session ? "nav:devices.close" : "nav:devices.closeOthers"),
      destructive: true,
    });
    if (!ok) return;
    setBusy(true);
    try {
      await api.delete<APIResponse<unknown>>(session ? `${ROUTE}/${session.id}` : ROUTE);
      // Closing also drops subscriptions the server cannot tie to a session,
      // and this browser's may be one of them.
      if (isWebBuild && userId) void renewPush(userId);
    } catch (e) {
      toast.error(t("nav:devices.errClose"), {
        description: e instanceof Error ? e.message : String(e),
      });
    }
    // Also after a failure: a 404 means it was already gone.
    await load();
    setBusy(false);
  };

  return (
    <div className="min-h-0 flex-1 overflow-auto p-4 sm:p-6">
      <div className="mx-auto w-full max-w-2xl space-y-4">
        <header className="flex items-center gap-2">
          <Monitor className="size-5 text-muted-foreground" />
          <h1 className="text-xl font-semibold">{t("nav:devices.title")}</h1>
        </header>
        <p className="text-sm text-muted-foreground">{t("nav:devices.lead")}</p>

        {failed && (
          <div role="alert" className="flex flex-wrap items-center gap-3 text-sm text-destructive">
            {t("nav:devices.errList")}
            <Button variant="outline" size="sm" onClick={() => void load()}>
              {t("nav:devices.retry")}
            </Button>
          </div>
        )}
        {sessions === null && !failed && (
          <p className="text-sm text-muted-foreground">{t("nav:devices.loading")}</p>
        )}

        <ul className="space-y-2">
          {sessions?.map((s) => {
            const Icon =
              s.kind === "web" ? Globe
              : s.kind === "desktop" ? Monitor
              : s.kind === "android" || s.kind === "ios" ? Smartphone
              : CircleHelp;
            return (
              <li key={s.id} className="flex flex-wrap items-start gap-3 rounded-lg border p-3">
                <Icon className="mt-0.5 size-5 shrink-0 text-muted-foreground" />
                <div className="min-w-0 flex-1 basis-48 space-y-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate text-sm font-medium">{title(s)}</span>
                    {s.current && <Badge variant="secondary">{t("nav:devices.current")}</Badge>}
                  </div>
                  {details(s) && <p className="text-xs text-muted-foreground">{details(s)}</p>}
                  <p className="text-xs text-muted-foreground">
                    {t("nav:devices.signedIn", { date: fecha(s.signedInAt) })}
                  </p>
                  <p className="text-xs text-muted-foreground">
                    {t("nav:devices.lastUsed", { date: fechaYHora(s.lastUsedAt) })}
                  </p>
                </div>
                {/* This one is closed with «Log out», not from here. */}
                {!s.current && (
                  <Button
                    variant="outline"
                    size="sm"
                    className="ml-auto"
                    disabled={busy}
                    onClick={() => void close(s)}
                  >
                    {t("nav:devices.close")}
                  </Button>
                )}
              </li>
            );
          })}
        </ul>

        {sessions?.some((s) => !s.current) && (
          <div className="flex justify-end">
            <Button variant="destructive" size="sm" disabled={busy} onClick={() => void close()}>
              {t("nav:devices.closeOthers")}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
