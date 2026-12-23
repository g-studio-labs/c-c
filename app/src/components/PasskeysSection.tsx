import { useCallback, useEffect, useState } from "react";
import { KeyRound, Pencil, Trash2 } from "lucide-react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { PasswordInput } from "@/components/ui/password-input";
import { Skeleton } from "@/components/ui/skeleton";
import { fecha } from "@/lib/fechas";
import { useT } from "@/lib/i18n";
import { passkeyErrorText } from "@/lib/passkey-errors";
import {
  createPasskey,
  getPasskey,
  passkeyApi,
  passkeysSupported,
  type Passkey,
  type PasskeyProof,
} from "@/lib/passkeys";

type Asking = { kind: "add" } | { kind: "remove"; passkey: Passkey } | { kind: "rename"; passkey: Passkey };

/** The person's own passkeys, on their profile (web only). */
export function PasskeysSection() {
  const { t } = useT();
  const [list, setList] = useState<Passkey[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [asking, setAsking] = useState<Asking | null>(null);

  const load = useCallback(async () => {
    setFailed(false);
    try {
      setList(await passkeyApi.list());
    } catch {
      setFailed(true);
    }
  }, []);

  const supported = passkeysSupported();
  useEffect(() => {
    if (supported) void load();
  }, [supported, load]);

  if (!supported) return null;

  return (
    <section aria-labelledby="passkeys-title" className="space-y-3 border-t pt-5">
      <header className="space-y-1">
        <h2 id="passkeys-title" className="flex items-center gap-2 font-semibold">
          <KeyRound className="size-4 text-muted-foreground" />
          {t("common:passkey.title")}
        </h2>
        <p className="text-sm text-muted-foreground">{t("common:passkey.lead")}</p>
      </header>

      {failed ? (
        <div role="alert" className="flex items-center gap-3 text-sm text-destructive">
          {t("common:passkey.loadFailed")}
          <Button variant="outline" size="sm" onClick={() => void load()}>
            {t("common:passkey.retry")}
          </Button>
        </div>
      ) : list === null ? (
        <Skeleton className="h-12 w-full" />
      ) : list.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("common:passkey.empty")}</p>
      ) : (
        <ul className="divide-y rounded-lg border">
          {list.map((p) => (
            <li key={p.id} className="flex items-center gap-2 px-3 py-2">
              <div className="min-w-0 flex-1">
                <p className="truncate text-sm font-medium">{p.name}</p>
                <p className="text-xs text-muted-foreground">
                  {t("common:passkey.created", { date: fecha(p.createdAt) })}
                  {" · "}
                  {p.lastUsedAt
                    ? t("common:passkey.lastUsed", { date: fecha(p.lastUsedAt) })
                    : t("common:passkey.neverUsed")}
                </p>
              </div>
              <Button
                variant="ghost"
                size="icon-sm"
                className="size-11 sm:size-7"
                aria-label={t("common:passkey.renameNamed", { name: p.name })}
                title={t("common:passkey.rename")}
                onClick={() => setAsking({ kind: "rename", passkey: p })}
              >
                <Pencil className="size-4" />
              </Button>
              <Button
                variant="ghost"
                size="icon-sm"
                className="size-11 sm:size-7"
                aria-label={t("common:passkey.removeNamed", { name: p.name })}
                title={t("common:passkey.remove")}
                onClick={() => setAsking({ kind: "remove", passkey: p })}
              >
                <Trash2 className="size-4" />
              </Button>
            </li>
          ))}
        </ul>
      )}

      <Button variant="outline" onClick={() => setAsking({ kind: "add" })} disabled={list === null}>
        {t("common:passkey.add")}
      </Button>

      <Dialog open={!!asking} onOpenChange={(open) => !open && setAsking(null)}>
        <DialogContent>
          {asking && (
            <PasskeyForm
              asking={asking}
              hasPasskeys={!!list?.length}
              onClose={() => setAsking(null)}
              onDone={() => {
                setAsking(null);
                void load();
              }}
            />
          )}
        </DialogContent>
      </Dialog>
    </section>
  );
}

function PasskeyForm({
  asking,
  hasPasskeys,
  onClose,
  onDone,
}: {
  asking: Asking;
  hasPasskeys: boolean;
  onClose: () => void;
  onDone: () => void;
}) {
  const { t } = useT();
  const [name, setName] = useState(asking.kind === "rename" ? asking.passkey.name : "");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const needsProof = asking.kind !== "rename";

  const run = async (proofOf: () => Promise<PasskeyProof>) => {
    setBusy(true);
    setError(null);
    try {
      if (asking.kind === "rename") {
        await passkeyApi.rename(asking.passkey.id, name.trim());
      } else if (asking.kind === "remove") {
        await passkeyApi.remove(asking.passkey.id, await proofOf());
        toast.success(t("common:passkey.removed"));
      } else {
        const challenge = await passkeyApi.addOptions(await proofOf());
        await passkeyApi.add(await createPasskey(challenge), name.trim());
        toast.success(t("common:passkey.added"));
      }
      onDone();
    } catch (err) {
      setError(passkeyErrorText(err));
    } finally {
      setBusy(false);
    }
  };

  const byPassword = async (): Promise<PasskeyProof> => ({ password });
  const byPasskey = async (): Promise<PasskeyProof> => getPasskey(await passkeyApi.proofOptions());
  const ready = !busy && (needsProof ? password !== "" : name.trim() !== "");

  return (
    <form
      className="space-y-4"
      onSubmit={(e) => {
        e.preventDefault();
        if (ready) void run(byPassword);
      }}
    >
      <DialogHeader>
        <DialogTitle>
          {asking.kind === "add"
            ? t("common:passkey.addTitle")
            : asking.kind === "remove"
              ? t("common:passkey.removeTitle", { name: asking.passkey.name })
              : t("common:passkey.renameNamed", { name: asking.passkey.name })}
        </DialogTitle>
        {needsProof && (
          <DialogDescription>
            {asking.kind === "add" ? t("common:passkey.addLead") : t("common:passkey.removeLead")}
          </DialogDescription>
        )}
      </DialogHeader>

      {asking.kind !== "remove" && (
        <div className="space-y-2">
          <Label htmlFor="passkey-name">{t("common:passkey.name")}</Label>
          <Input
            id="passkey-name"
            maxLength={64}
            placeholder={t("common:passkey.namePlaceholder")}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
        </div>
      )}

      {needsProof && (
        <div className="space-y-2">
          <Label htmlFor="passkey-password">{t("common:passkey.confirm")}</Label>
          <PasswordInput
            id="passkey-password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </div>
      )}

      {error && (
        <p role="alert" className="rounded-md bg-destructive/10 px-3 py-2 text-sm text-destructive">
          {error}
        </p>
      )}

      <div className="flex flex-col gap-2">
        <Button type="submit" variant={asking.kind === "remove" ? "destructive" : "default"} disabled={!ready}>
          {asking.kind === "add"
            ? t("common:passkey.continue")
            : asking.kind === "remove"
              ? t("common:passkey.remove")
              : t("common:passkey.save")}
        </Button>
        {needsProof && hasPasskeys && (
          <Button type="button" variant="outline" disabled={busy} onClick={() => void run(byPasskey)}>
            {t("common:passkey.withPasskey")}
          </Button>
        )}
        <Button type="button" variant="ghost" onClick={onClose}>
          {t("common:passkey.cancel")}
        </Button>
      </div>
    </form>
  );
}
