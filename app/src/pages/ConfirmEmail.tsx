import { useState } from "react";
import { useNavigate } from "react-router-dom";

import { Brand } from "@/components/brand/Brand";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { api, codigoDe, refreshSession } from "@/lib/api";
import { tokenFromHash } from "@/lib/call-link";
import { useT } from "@/lib/i18n";
import { phraseFor } from "@/lib/server-errors";
import { useAuthStore } from "@/store/auth.store";
import type { APIResponse } from "@/types/auth";

/**
 * `/app/confirm-email#<token>`: confirmar que el correo es de esta cuenta. Sólo
 * con su sesión, y con un botón: un lector de correo que abra enlaces no
 * confirma nada.
 */
export default function ConfirmEmail() {
  const { t } = useT();
  const navigate = useNavigate();
  const signedIn = useAuthStore((s) => s.isAuthenticated());
  const username = useAuthStore((s) => s.session?.username);
  const [token] = useState(() => tokenFromHash(window.location.hash));
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await api.post<APIResponse<{ email: string }>>("/api/v1/auth/confirm-email", { token }, true);
      await refreshSession();
      setDone(res.data!.email);
    } catch (e) {
      const code = codigoDe(e) || (e instanceof Error ? e.message : "");
      setError(phraseFor(code, t("errors:confirm-failed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex min-h-screen items-center justify-center bg-background p-4">
      <Card className="w-full max-w-sm">
        <CardHeader>
          <CardTitle className="text-xl">
            <Brand />
          </CardTitle>
        </CardHeader>
        <CardContent className="space-y-3">
          {done ? (
            <>
              <p className="text-sm">{t("common:confirmEmail.done", { email: done })}</p>
              <Button className="w-full" onClick={() => navigate("/overview", { replace: true })}>
                {t("common:confirmEmail.continue")}
              </Button>
            </>
          ) : !signedIn ? (
            <>
              <p className="text-sm">{t("common:confirmEmail.signInFirst")}</p>
              <Button className="w-full" onClick={() => navigate("/login")}>
                {t("common:account.goToSignIn")}
              </Button>
            </>
          ) : (
            <>
              <p className="text-sm">{t("common:confirmEmail.lead", { username: username ?? "" })}</p>
              {error && (
                <p role="alert" className="rounded-md bg-destructive/10 px-3 py-2 text-sm text-destructive">
                  {error}
                </p>
              )}
              <Button className="w-full" disabled={busy || !token} onClick={() => void submit()}>
                {t("common:confirmEmail.confirm")}
              </Button>
            </>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
