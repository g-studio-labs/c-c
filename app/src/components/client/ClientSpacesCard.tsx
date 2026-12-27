import { useEffect, useState } from "react";
import { Link } from "react-router-dom";

import { fetchClientSpaces } from "@/lib/client-portal";
import { useT } from "@/lib/i18n";
import type { ClientSpace } from "@/types/client";

/** Para quien es del equipo de una organización y además cliente de otra. */
export default function ClientSpacesCard() {
  const { t } = useT();
  const [spaces, setSpaces] = useState<ClientSpace[]>([]);

  useEffect(() => {
    fetchClientSpaces()
      .then(setSpaces)
      .catch(() => {});
  }, []);

  if (!spaces?.length) return null;
  return (
    <section className="space-y-1.5">
      <p className="text-sm font-medium">{t("common:client.asClient")}</p>
      <p className="text-xs text-muted-foreground">{spaces.map((s) => `${s.name} (${s.orgName})`).join(", ")}</p>
      <Link to="/client" className="text-sm text-primary hover:underline">
        {t("common:client.open")}
      </Link>
    </section>
  );
}
