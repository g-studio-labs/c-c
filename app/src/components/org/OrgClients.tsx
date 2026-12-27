import { useCallback, useEffect, useState } from "react";
import { Copy, UserPlus } from "lucide-react";
import { toast } from "sonner";

import { useConfirm } from "@/components/ConfirmDialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, codigoDe } from "@/lib/api";
import { copyText } from "@/lib/clipboard";
import { useT } from "@/lib/i18n";
import { phraseFor } from "@/lib/server-errors";
import { useTasksStore } from "@/store/tasks.store";
import type { APIResponse } from "@/types/auth";
import type { OrgClient } from "@/types/client";
import type { CreateAccountResponse } from "@/types/organization";

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

/** Las cuentas de cliente de la organización y qué espacios ve cada una. */
export default function OrgClients({ orgId }: { orgId: string }) {
  const { t } = useT();
  const confirm = useConfirm();
  const tree = useTasksStore((s) => s.tree);
  const fetchTree = useTasksStore((s) => s.fetchTree);
  // La sala general es un canal, no trabajo del que alguien sea cliente.
  const spaces = tree.filter((s) => s.orgId === orgId && s.kind !== "general");

  const [clients, setClients] = useState<OrgClient[]>([]);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [picked, setPicked] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [link, setLink] = useState("");
  const path = `/api/v1/organizations/${orgId}/clients`;

  const fail = (e: unknown) =>
    toast.error(phraseFor(codigoDe(e), e instanceof Error ? e.message : t("common:client.errSave")));

  const load = useCallback(() => {
    api
      .get<APIResponse<OrgClient[]>>(`${path}/`)
      .then((r) => setClients(r.data ?? []))
      .catch(() => {});
  }, [path]);

  useEffect(() => {
    load();
    fetchTree().catch(() => {});
  }, [load, fetchTree]);

  const ready = name.trim() !== "" && EMAIL.test(email.trim()) && picked.length > 0 && !busy;

  const invite = async () => {
    if (!ready) return;
    setBusy(true);
    setLink("");
    try {
      const res = await api.post<APIResponse<CreateAccountResponse | { status: "assigned" } | { status: "awaiting-confirmation"; emailSent: boolean }>>(
        `${path}/`,
        { name: name.trim(), email: email.trim(), spaceIds: picked },
        true,
      );
      const out = res.data!;
      if (out.status === "assigned") toast.success(t("common:client.assigned", { email: email.trim() }));
      else if (out.status === "awaiting-confirmation") {
        if (out.emailSent) toast.success(t("common:client.confirmSent", { email: email.trim() }));
        else toast.error(t("common:client.confirmNotSent", { email: email.trim() }));
      }
      else if ("linkWithheld" in out && out.linkWithheld) toast.error(t("common:account.linkWithheld", { email: email.trim() }));
      else if ("emailSent" in out && out.emailSent) toast.success(t("common:account.created", { email: email.trim() }));
      else if ("link" in out && out.link) setLink(out.link);
      setName("");
      setEmail("");
      setPicked([]);
      load();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const remove = async (c: OrgClient) => {
    const ok = await confirm({
      title: t("common:client.removeTitle", { email: c.email }),
      description: t("common:client.removeLead"),
      confirmText: t("common:client.remove"),
      destructive: true,
    });
    if (!ok) return;
    try {
      await api.delete(`${path}/${c.userId}`);
      load();
    } catch (e) {
      fail(e);
    }
  };

  const toggleSpace = async (c: OrgClient, spaceId: string) => {
    const next = c.spaceIds.includes(spaceId) ? c.spaceIds.filter((s) => s !== spaceId) : [...c.spaceIds, spaceId];
    // Quitar el último espacio es quitar al cliente: pregunta antes.
    if (next.length === 0) return remove(c);
    try {
      const res = await api.put<APIResponse<CreateAccountResponse | { status: "awaiting-confirmation"; emailSent: boolean; link?: string; linkWithheld?: boolean } | null>>(
        `${path}/${c.userId}`,
        { spaceIds: next },
      );
      const out = res?.data;
      if (out) {
        if (out.emailSent) toast.success(t("common:client.confirmSent", { email: c.email }));
        else if (out.link) setLink(out.link);
        else toast.error(t("common:client.confirmNotSent", { email: c.email }));
      }
      load();
    } catch (e) {
      fail(e);
    }
  };

  const checks = (selected: string[], onToggle: (id: string) => void, who: string) => (
    <div className="flex flex-wrap gap-x-4 gap-y-1">
      {spaces.map((s) => (
        <label key={s.id} className="flex items-center gap-1.5 text-xs">
          <input
            type="checkbox"
            aria-label={`${s.name} — ${who}`}
            checked={selected.includes(s.id)}
            onChange={() => onToggle(s.id)}
          />
          {s.name}
        </label>
      ))}
    </div>
  );

  return (
    <section className="space-y-3 rounded-xl border bg-card p-4">
      <div>
        <h2 className="text-sm font-medium">{t("common:client.adminTitle")}</h2>
        <p className="text-xs text-muted-foreground">{t("common:client.adminLead")}</p>
      </div>

      <form
        className="space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          void invite();
        }}
      >
        <div className="flex flex-wrap gap-2">
          <Input
            aria-label={t("common:client.name")}
            placeholder={t("common:client.name")}
            className="min-w-40 flex-1"
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          <Input
            type="email"
            aria-label={t("common:client.email")}
            placeholder={t("common:client.email")}
            className="min-w-48 flex-1"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            value={email}
            onChange={(e) => setEmail(e.target.value)}
          />
        </div>
        <div className="flex flex-wrap items-center gap-3">
          {checks(
            picked,
            (id) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id])),
            t("common:client.newOne"),
          )}
          <Button type="submit" size="sm" className="ml-auto" disabled={!ready}>
            <UserPlus className="mr-1 size-4" /> {t("common:client.invite")}
          </Button>
        </div>
      </form>

      {link && (
        <div className="space-y-1.5 rounded-md bg-muted px-3 py-2">
          <p className="text-xs">{t("common:client.linkLead")}</p>
          <p className="break-all font-mono text-xs" data-testid="client-link">
            {link}
          </p>
          <Button size="sm" variant="outline" onClick={() => void copyText(link)}>
            <Copy className="mr-1 size-4" /> {t("common:account.copyLink")}
          </Button>
        </div>
      )}

      {clients.length > 0 && (
        <ul className="divide-y">
          {clients.map((c) => (
            <li key={c.userId} className="space-y-1.5 py-2.5">
              <div className="flex items-center gap-2">
                <span className="min-w-0 flex-1 truncate text-sm">
                  {c.name} <span className="text-muted-foreground">{c.email}</span>
                  {c.pending && (
                    <span className="ml-2 rounded-full bg-muted px-2 py-0.5 text-[11px]">
                      {t("common:client.pending")}
                    </span>
                  )}
                  {c.awaitingConfirmation && (
                    <span className="ml-2 rounded-full bg-muted px-2 py-0.5 text-[11px]">
                      {t("common:client.awaiting")}
                    </span>
                  )}
                </span>
                <Button size="sm" variant="ghost" onClick={() => void remove(c)}>
                  {t("common:client.remove")}
                </Button>
              </div>
              {checks(c.spaceIds, (id) => void toggleSpace(c, id), c.email)}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
