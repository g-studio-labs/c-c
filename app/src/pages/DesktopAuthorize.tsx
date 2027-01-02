import { useEffect, useState } from "react";
import { Link } from "react-router-dom";

import { Brand } from "@/components/brand/Brand";
import { PasskeyButton } from "@/components/PasskeyButton";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { PasswordInput } from "@/components/ui/password-input";
import { Skeleton } from "@/components/ui/skeleton";
import { usePasskeySignIn } from "@/hooks/use-passkey-sign-in";
import { codigoDe } from "@/lib/api";
import { tokenFromHash } from "@/lib/call-link";
import { LOOPBACK_REDIRECT, desktopSignIn, type DesktopSignInInfo } from "@/lib/desktop-sign-in";
import { useT } from "@/lib/i18n";
import { passkeyErrorText } from "@/lib/passkey-errors";
import { passkeyApi } from "@/lib/passkeys";
import { phraseFor } from "@/lib/server-errors";

/**
 * A donde abre la app de escritorio: `/app/desktop-authorize#<id del pedido>`.
 *
 * Fuera de `ProtectedRoute`: aquí no hay sesión ni se abre una. El `#` se lee y
 * se quita de la barra en el acto. Mirar el pedido no autoriza nada: se enseña
 * a qué equipo se daría acceso, y sólo un gesto de la persona aprueba: usuario y
 * contraseña (los campos llevan `autocomplete` para que 1Password los rellene)
 * o una passkey con verificación.
 */
export default function DesktopAuthorize() {
  const { t } = useT();
  const [requestId] = useState(() => tokenFromHash(window.location.hash));
  const [info, setInfo] = useState<DesktopSignInInfo | null>(null);
  // La clave del aviso cuando el pedido ya no sirve.
  const [gone, setGone] = useState<"errors:request-expired" | "errors:already-approved" | null>(null);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);

  useEffect(() => {
    // Fuera de la barra: que no quede en el historial ni en una captura.
    if (window.location.hash) {
      window.history.replaceState(null, "", window.location.pathname + window.location.search);
    }
    if (!requestId) {
      setGone("errors:request-expired");
      return;
    }
    desktopSignIn
      .inspect(requestId)
      .then((i) =>
        i.status === "pending"
          ? setInfo(i)
          : setGone(i.status === "approved" ? "errors:already-approved" : "errors:request-expired"),
      )
      .catch(() => setGone("errors:request-expired"));
  }, [requestId]);

  const ready = username.trim() !== "" && password !== "";

  const goBack = (redirect: string) => {
    if (!LOOPBACK_REDIRECT.test(redirect)) {
      setError(t("errors:code-invalid"));
      return;
    }
    setDone(true);
    window.location.replace(redirect);
  };

  /** A request that no longer works replaces the form; anything else stays on it. */
  const refused = (err: unknown, otherwise: string) => {
    const code = codigoDe(err) || (err instanceof Error ? err.message : "");
    if (code === "request-expired" || code === "request-unknown") setGone("errors:request-expired");
    else if (code === "already-approved") setGone("errors:already-approved");
    else setError(otherwise);
  };

  const submit = async () => {
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      goBack(await desktopSignIn.approve(requestId, username.trim(), password));
    } catch (err) {
      const code = codigoDe(err) || (err instanceof Error ? err.message : "");
      refused(err, phraseFor(code, t("common:misc.authFailed")));
    } finally {
      setBusy(false);
    }
  };

  const passkey = usePasskeySignIn({
    enabled: !!info && !gone && !done,
    begin: () => passkeyApi.desktopOptions(requestId),
    finish: async (answer) => {
      setError(null);
      goBack((await passkeyApi.desktopApprove(requestId, answer)).redirect);
    },
    onError: (err) => refused(err, passkeyErrorText(err)),
  });

  return (
    <div className="flex min-h-screen items-center justify-center bg-background p-4">
      <Card className="w-full max-w-sm">
        <CardHeader className="space-y-1">
          <CardTitle className="text-xl">
            <Brand />
          </CardTitle>
        </CardHeader>
        <CardContent>
          {gone ? (
            <div role="alert" className="space-y-3">
              <p className="font-medium">{t("common:account.authorizeGoneTitle")}</p>
              <p className="text-sm text-muted-foreground">{t(gone)}</p>
            </div>
          ) : done ? (
            <p role="status" className="text-sm">
              {t("common:account.authorizeDone")}
            </p>
          ) : !info ? (
            <div className="space-y-3" aria-busy aria-label={t("common:account.checking")}>
              <Skeleton className="h-5 w-2/3" />
              <Skeleton className="h-4 w-full" />
              <Skeleton className="h-9 w-full" />
              <Skeleton className="h-9 w-full" />
            </div>
          ) : (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void submit();
              }}
              className="space-y-4"
            >
              <div className="space-y-1">
                <p className="font-medium">{t("common:account.authorizeTitle")}</p>
                <CardDescription>
                  {t("common:account.authorizeBody", { device: info.deviceName, os: info.deviceOs })}
                </CardDescription>
                <p className="text-xs text-muted-foreground">{t("common:account.authorizeWarning")}</p>
              </div>

              <div className="space-y-2">
                <Label htmlFor="username">{t("common:misc.username")}</Label>
                <Input
                  id="username"
                  name="username"
                  autoComplete={passkey.supported ? "username webauthn" : "username"}
                  autoCapitalize="none"
                  autoCorrect="off"
                  spellCheck={false}
                  value={username}
                  onChange={(e) => setUsername(e.target.value)}
                />
              </div>

              <div className="space-y-2">
                <Label htmlFor="password">{t("common:misc.password")}</Label>
                <PasswordInput
                  id="password"
                  name="password"
                  autoComplete="current-password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                />
              </div>

              {error && (
                <p role="alert" className="rounded-md bg-destructive/10 px-3 py-2 text-sm text-destructive">
                  {error}
                </p>
              )}

              <div>
                <Button type="submit" className="w-full" disabled={!ready || busy}>
                  {t("common:account.authorizeSubmit")}
                </Button>
                {passkey.supported && (
                  <PasskeyButton busy={passkey.busy} label={t("common:passkey.authorize")} onClick={() => void passkey.start()} />
                )}
              </div>

              <Link
                to="/login"
                target="_blank"
                className="block text-center text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
              >
                {t("common:account.forgot")}
              </Link>
            </form>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
