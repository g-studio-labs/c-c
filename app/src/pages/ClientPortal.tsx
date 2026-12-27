import { useEffect, useState } from "react";
import AwaitingNotice from "@/components/AwaitingNotice";
import { Link, useNavigate } from "react-router-dom";
import { ArrowLeft, LogOut, Search } from "lucide-react";
import { Toaster, toast } from "sonner";

import ClientAttachment from "@/components/client/ClientAttachment";
import Markdown from "@/components/markdown/Markdown";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { revokeSession } from "@/lib/api";
import { fetchClientItem, fetchClientItems, fetchClientSpaces, replyAsClient } from "@/lib/client-portal";
import { fechaConAno } from "@/lib/fechas";
import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { useAuthStore } from "@/store/auth.store";
import { useOrgsStore } from "@/store/orgs.store";
import { useThemeStore } from "@/store/theme.store";
import type { ClientItem, ClientItemDetail, ClientSpace } from "@/types/client";

/**
 * Lo que ve una cuenta de cliente. Página propia, fuera del armazón: todo lo
 * que el armazón carga le está cerrado.
 */
export default function ClientPortal() {
  const { t } = useT();
  const navigate = useNavigate();
  const theme = useThemeStore((s) => s.resolved);
  const email = useAuthStore((s) => s.session?.email || s.session?.username);
  const clientOnly = useOrgsStore((s) => s.clientOnly);

  const [spaces, setSpaces] = useState<ClientSpace[] | null>(null);
  const [spaceId, setSpaceId] = useState("");
  const [query, setQuery] = useState("");
  const [items, setItems] = useState<ClientItem[]>([]);
  const [total, setTotal] = useState(0);
  const [open, setOpen] = useState<ClientItemDetail | null>(null);

  const fetchOrgs = useOrgsStore((s) => s.fetchOrgs);
  const failed = () => toast.error(t("common:client.errLoad"));

  // Sólo para saber si hay una app del equipo a la que volver.
  useEffect(() => {
    fetchOrgs().catch(() => {});
  }, [fetchOrgs]);

  useEffect(() => {
    fetchClientSpaces()
      .then((list) => {
        setSpaces(list);
        setSpaceId(list[0]?.id ?? "");
      })
      .catch(() => {
        setSpaces([]);
        failed();
      });
  }, []);

  useEffect(() => {
    if (!spaceId) return;
    let gone = false;
    // Con espera: buscar es una petición, no una por letra.
    const timer = setTimeout(
      () => {
        fetchClientItems(spaceId, query.trim())
          .then((r) => {
            if (gone) return;
            setItems(r.items);
            setTotal(r.total);
          })
          .catch(failed);
      },
      query ? 250 : 0,
    );
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [spaceId, query]);

  const more = () =>
    fetchClientItems(spaceId, query.trim(), items.length)
      .then((r) => setItems((prev) => [...prev, ...r.items]))
      .catch(failed);

  const signOut = () => {
    const { refreshToken, clearAuth } = useAuthStore.getState();
    void revokeSession(refreshToken);
    useOrgsStore.getState().reset();
    clearAuth();
    navigate("/login");
  };

  return (
    <div className="flex h-svh flex-col bg-background text-foreground">
      <Toaster theme={theme} position="bottom-right" />
      <header className="flex items-center gap-3 border-b px-4 py-2">
        <h1 className="text-sm font-semibold">{t("common:client.title")}</h1>
        <span className="ml-auto truncate text-xs text-muted-foreground">{email}</span>
        {!clientOnly && (
          <Link to="/overview" className="text-xs text-primary hover:underline">
            {t("common:client.backToApp")}
          </Link>
        )}
        <Button size="sm" variant="ghost" onClick={signOut}>
          <LogOut className="mr-1 size-4" /> {t("common:client.signOut")}
        </Button>
      </header>
      <AwaitingNotice />

      <div className="min-h-0 flex-1 overflow-auto p-4">
        <div className="mx-auto w-full max-w-3xl space-y-4">
          {spaces !== null && spaces.length === 0 && (
            <p className="rounded-xl border border-dashed px-3 py-8 text-center text-sm text-muted-foreground">
              {t("common:client.noSpaces")}
            </p>
          )}

          {open ? (
            <Detail spaceId={spaceId} item={open} onBack={() => setOpen(null)} onChange={setOpen} />
          ) : (
            spaceId && (
              <>
                <nav className="flex flex-wrap gap-2" aria-label={t("common:client.spaces")}>
                  {spaces?.map((s) => (
                    <button
                      key={s.id}
                      onClick={() => {
                        setSpaceId(s.id);
                        setItems([]);
                        setTotal(0);
                      }}
                      aria-current={s.id === spaceId}
                      className={cn(
                        "motion-press rounded-full border px-3 py-1 text-sm",
                        s.id === spaceId ? "border-primary bg-primary/10" : "text-muted-foreground",
                      )}
                    >
                      {s.name} <span className="text-[11px] text-muted-foreground">{s.orgName}</span>
                    </button>
                  ))}
                </nav>
                <div className="relative">
                  <Search className="absolute left-2.5 top-2.5 size-4 text-muted-foreground" />
                  <Input
                    className="pl-8"
                    aria-label={t("common:client.search")}
                    placeholder={t("common:client.search")}
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                  />
                </div>
                {items.length === 0 ? (
                  <p className="py-8 text-center text-sm text-muted-foreground">{t("common:client.empty")}</p>
                ) : (
                  <ul className="divide-y rounded-xl border bg-card">
                    {items.map((i) => (
                      <li key={i.id}>
                        <button
                          className="flex w-full items-center gap-3 px-3 py-2.5 text-left hover:bg-muted/40"
                          onClick={() => fetchClientItem(spaceId, i.id).then(setOpen).catch(failed)}
                        >
                          <span className="shrink-0 font-mono text-xs text-muted-foreground">{i.folio}</span>
                          <span className="min-w-0 flex-1 truncate text-sm">{i.title}</span>
                          <Status value={i.status} />
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
                {items.length < total && (
                  <Button variant="outline" size="sm" onClick={more}>
                    {t("common:client.more")}
                  </Button>
                )}
              </>
            )
          )}
        </div>
      </div>
    </div>
  );
}

function Status({ value }: { value: ClientItem["status"] }) {
  const { t } = useT();
  return (
    <span className="shrink-0 rounded-full bg-muted px-2 py-0.5 text-[11px]">{t(`common:client.status.${value}`)}</span>
  );
}

function Detail({
  spaceId,
  item,
  onBack,
  onChange,
}: {
  spaceId: string;
  item: ClientItemDetail;
  onBack: () => void;
  onChange: (i: ClientItemDetail) => void;
}) {
  const { t } = useT();
  const [body, setBody] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const [busy, setBusy] = useState(false);
  // Remonta el campo de archivos, la única manera de vaciarlo.
  const [sent, setSent] = useState(0);

  const send = async () => {
    setBusy(true);
    try {
      onChange(await replyAsClient(spaceId, item.id, body.trim(), files));
      setBody("");
      setFiles([]);
      setSent((n) => n + 1);
    } catch {
      toast.error(t("common:client.errReply"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <article className="space-y-4">
      <Button size="sm" variant="ghost" onClick={onBack}>
        <ArrowLeft className="mr-1 size-4" /> {t("common:client.back")}
      </Button>
      <header className="space-y-1">
        <div className="flex items-center gap-2 text-xs text-muted-foreground">
          <span className="font-mono">{item.folio}</span>
          <Status value={item.status} />
          <span>{fechaConAno(item.createdAt)}</span>
        </div>
        <h2 className="text-lg font-semibold">{item.title}</h2>
      </header>
      {item.description && <Markdown>{item.description}</Markdown>}
      <div className="flex flex-wrap gap-2">
        {item.images.map((f) => (
          <ClientAttachment key={f.id} spaceId={spaceId} itemId={item.id} file={f} />
        ))}
      </div>
      <ul className="space-y-3">
        {item.comments.map((c) => (
          <li key={c.id} className="space-y-1.5 rounded-xl border bg-card px-3 py-2">
            <p className="text-xs text-muted-foreground">
              <span className="font-medium text-foreground">
                {c.mine ? t("common:client.you") : c.authorName || t("common:client.team")}
              </span>{" "}
              · {fechaConAno(c.createdAt)}
            </p>
            {c.body && <Markdown>{c.body}</Markdown>}
            <div className="flex flex-wrap gap-2">
              {c.images.map((f) => (
                <ClientAttachment key={f.id} spaceId={spaceId} itemId={item.id} file={f} />
              ))}
            </div>
          </li>
        ))}
      </ul>
      <form
        className="space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <Textarea
          aria-label={t("common:client.reply")}
          placeholder={t("common:client.reply")}
          value={body}
          onChange={(e) => setBody(e.target.value)}
        />
        <div className="flex flex-wrap items-center gap-2">
          <input
            key={sent}
            type="file"
            multiple
            aria-label={t("common:client.attach")}
            className="text-xs"
            onChange={(e) => setFiles(Array.from(e.target.files ?? []))}
          />
          <Button type="submit" className="ml-auto" disabled={busy || (!body.trim() && files.length === 0)}>
            {t("common:client.send")}
          </Button>
        </div>
      </form>
    </article>
  );
}
