import { useState } from "react";
import { Link } from "react-router-dom";
import { Download as DownloadIcon, X } from "lucide-react";
import { useT } from "@/lib/i18n";
import { Button, buttonVariants } from "@/components/ui/button";
import { isTauri } from "@/lib/platform";
import { detectOS } from "@/lib/app-downloads";
import { isDesktopBrowser } from "@/lib/open-in-app";

const DISMISSED_KEY = "cac.installApp.dismissed";

function dismissed(): boolean {
  try {
    return localStorage.getItem(DISMISSED_KEY) === "1";
  } catch {
    return false;
  }
}

/**
 * Invita a instalar la app nativa desde el resumen. Sólo en el navegador de
 * escritorio (nunca en Tauri ni en un teléfono) y, tras «No, gracias», nunca
 * más en ese navegador.
 */
export default function InstallAppCard() {
  const { t } = useT();
  const [hidden, setHidden] = useState(dismissed);
  const ua = typeof navigator === "undefined" ? "" : navigator.userAgent;
  if (hidden || isTauri || !isDesktopBrowser(ua, navigator.maxTouchPoints ?? 0)) return null;
  const os = detectOS(ua);

  return (
    <div role="region" aria-label={t("common:installApp.title")} className="flex flex-wrap items-center gap-3 rounded-lg border bg-muted/40 px-4 py-3 text-sm">
      <DownloadIcon className="size-4 text-muted-foreground" />
      <span className="min-w-0 flex-1 font-medium">{t("common:installApp.title")}</span>
      <Link to="/download" className={buttonVariants({ size: "sm" })}>
        {os ? t("common:installApp.download", { os: t(`common:installApp.os.${os}`) }) : t("common:installApp.others")}
      </Link>
      {os && (
        <Link to="/download" className="text-xs text-muted-foreground underline">
          {t("common:installApp.others")}
        </Link>
      )}
      <Button
        size="sm"
        variant="ghost"
        onClick={() => {
          try {
            localStorage.setItem(DISMISSED_KEY, "1");
          } catch {
            /* sin almacenamiento se oculta hasta recargar */
          }
          setHidden(true);
        }}
      >
        {t("common:installApp.dismiss")}
      </Button>
      <button type="button" aria-label={t("common:action.close")} className="text-muted-foreground" onClick={() => setHidden(true)}>
        <X className="size-4" />
      </button>
    </div>
  );
}
