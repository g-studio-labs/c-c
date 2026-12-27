import { useEffect, useState } from "react";

import { api } from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { APIResponse } from "@/types/auth";

/** Por qué todavía no aparece lo que le asignaron: falta confirmar el correo. */
export default function AwaitingNotice() {
  const { t } = useT();
  const [state, setState] = useState<{ waiting: boolean; email?: string; canEmail: boolean } | null>(null);

  useEffect(() => {
    api
      .get<APIResponse<{ waiting: boolean; email?: string; canEmail: boolean }>>("/api/v1/auth/awaiting")
      .then((r) => setState(r?.data ?? null))
      .catch(() => {});
  }, []);

  if (!state?.waiting) return null;
  return (
    <p role="status" className="border-b bg-muted px-4 py-2 text-sm">
      {t(state.canEmail ? "common:awaiting.sent" : "common:awaiting.noEmail", { email: state.email ?? "" })}
    </p>
  );
}
