import { useEffect, useMemo, useState, type ReactNode } from "react";
import { FileText } from "lucide-react";

import { Brand } from "@/components/brand/Brand";
import Markdown from "@/components/markdown/Markdown";
import { GeneralComment } from "@/components/shared-doc/GeneralComment";
import { PointChip } from "@/components/shared-doc/PointChip";
import { PointPanel } from "@/components/shared-doc/PointPanel";
import { ResponseBar } from "@/components/shared-doc/ResponseBar";
import { useSharedSession } from "@/components/shared-doc/use-shared-session";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { DocSkeleton } from "@/components/ui/skeletons";
import { tokenFromHash } from "@/lib/call-link";
import { fechaYHora } from "@/lib/fechas";
import { parsePoints } from "@/lib/doc-points";
import { useT } from "@/lib/i18n";
import {
  childrenOf,
  citedAttachmentIds,
  fetchSharedAttachment,
  pageIdOf,
  rewriteAttachmentUrls,
  sharedAttachmentId,
  type PublicMessage,
  type SharedPage,
} from "@/lib/shared-doc";
import { messagesOf, pendingFor } from "@/lib/shared-points";
import { cn } from "@/lib/utils";

/**
 * Una página de docs compartida con un enlace: `/app/shared#<token>`.
 *
 * Como `JoinCall`, fuera de `ProtectedRoute` y sin sesión: lo que abre es el
 * token. Con un enlace de **leer**, la página y sus subpáginas con los
 * adjuntos que citan. Con uno de **responder** (command-and-control-577),
 * además, cada punto de la página se puede aprobar, rechazar, elegir o
 * contestar, y se ve lo que dijeron los demás.
 */
export default function SharedDoc() {
  const { t } = useT();
  const [token] = useState(() => tokenFromHash(window.location.hash));
  const session = useSharedSession(token);
  const { doc, messages } = session;
  const [current, setCurrent] = useState<string | null>(null);
  const [openId, setOpenId] = useState<string | null>(null);

  useEffect(() => {
    if (doc && !doc.pages.some((p) => p.id === current)) setCurrent(doc.pages[0]?.id ?? null);
  }, [doc, current]);

  if (session.failure || !doc) {
    return (
      <div className="flex min-h-dvh flex-col items-center justify-center gap-6 bg-background px-4 py-8">
        <Brand />
        <Card className="w-full max-w-md">
          {session.failure === "gone" ? (
            <CardHeader>
              <CardTitle>{t("work:sharedDoc.goneTitle")}</CardTitle>
              <CardDescription role="alert">{t("work:sharedDoc.goneBody")}</CardDescription>
            </CardHeader>
          ) : session.failure === "failed" ? (
            <CardHeader>
              <CardDescription role="alert">{t("work:sharedDoc.failed")}</CardDescription>
            </CardHeader>
          ) : (
            <CardContent className="py-6">
              <DocSkeleton label={t("work:sharedDoc.loading")} />
            </CardContent>
          )}
        </Card>
      </div>
    );
  }

  const respond = doc.mode === "respond";
  const roster = doc.roster ?? [];
  const page = doc.pages.find((p) => p.id === current) ?? doc.pages[0];
  const pagePoints = new Map((session.points[page.id] ?? []).map((p) => [p.id, p]));
  // El orden de la página lo da el parser, no el registro: «siguiente» sigue lo que se lee.
  const order = parsePoints(page.body).points.map((p) => p.id);
  const pending = pendingFor(order, pagePoints, messages, page.id);
  const open = openId ? pagePoints.get(openId) : undefined;
  const baseHash = page.bodyHash ?? "";
  const retired = [...pagePoints.values()].filter((p) => p.retired && messagesOf(messages, page.id, p.id).length > 0);
  const goTo = (id: string) => {
    setCurrent(id);
    setOpenId(null);
  };
  const sent = (m: PublicMessage) => {
    session.addMessage(m);
    void session.poll();
  };
  const chip = (id: string) => (
    <PointChip
      id={id}
      point={pagePoints.get(id)}
      thread={messagesOf(messages, page.id, id)}
      interactive={respond && pagePoints.has(id)}
      active={openId === id}
      onOpen={() => setOpenId(id)}
    />
  );
  const next = () => {
    const at = openId ? order.indexOf(openId) : -1;
    setOpenId(pending.find((id) => order.indexOf(id) > at) ?? pending[0] ?? null);
  };

  return (
    <div className="min-h-dvh bg-background">
      <header className="flex flex-wrap items-center gap-x-4 gap-y-1 border-b px-4 py-3">
        <Brand />
        <span className="text-xs text-muted-foreground">
          {respond ? t("work:sharedDoc.respond.toAnswer") : t("work:sharedDoc.readOnly")} ·{" "}
          {t("work:sharedDoc.expires", { when: fechaYHora(doc.expiresAt) })}
        </span>
      </header>
      {respond && (
        <ResponseBar audience={doc.audience} name={session.name} roster={roster} pending={pending.length} onName={session.setName} onNext={next} />
      )}
      {session.changed && (
        <div role="status" className="flex flex-wrap items-center gap-3 border-b bg-amber-500/10 px-4 py-2 text-sm">
          {t("work:sharedDoc.respond.changed")}
          <Button type="button" size="sm" variant="outline" onClick={() => void session.reload().catch(() => undefined)}>
            {t("work:sharedDoc.respond.seeNew")}
          </Button>
        </div>
      )}
      <div className="mx-auto flex max-w-6xl flex-col gap-6 px-4 py-6 md:flex-row">
        {doc.pages.length > 1 && (
          <nav aria-label={t("work:sharedDoc.pages")} className="shrink-0 md:w-60">
            <PageTree pages={doc.pages} current={page.id} onPick={goTo} />
          </nav>
        )}
        <main className="prose-doc min-w-0 flex-1">
          <h1 className="mb-4 text-2xl font-semibold">{page.title}</h1>
          <PageBody
            key={page.id}
            token={token}
            body={page.body}
            chip={chip}
            onPage={(id) => {
              if (doc.pages.some((p) => p.id === id)) goTo(id);
            }}
          />
          {respond && retired.length > 0 && (
            <section className="mt-8 flex flex-wrap items-center gap-1" aria-label={t("work:sharedDoc.respond.retiredTitle")}>
              <span className="text-xs text-muted-foreground">{t("work:sharedDoc.respond.retiredTitle")}</span>
              {retired.map((p) => (
                <span key={p.id}>{chip(p.id)}</span>
              ))}
            </section>
          )}
          {respond && (
            <GeneralComment
              token={token}
              pageId={page.id}
              baseHash={baseHash}
              thread={messagesOf(messages, page.id, "")}
              name={session.name}
              roster={roster}
              onName={session.setName}
              onSent={sent}
            />
          )}
          {respond && <p className="mt-6 text-xs text-muted-foreground">{t("work:sharedDoc.respond.rule")}</p>}
        </main>
      </div>
      {respond && open && (
        <PointPanel
          token={token}
          pageId={page.id}
          baseHash={baseHash}
          point={open}
          thread={messagesOf(messages, page.id, open.id)}
          name={session.name}
          roster={roster}
          onName={session.setName}
          onSent={sent}
          onClose={() => setOpenId(null)}
        />
      )}
    </div>
  );
}

function PageTree({ pages, current, onPick }: { pages: SharedPage[]; current: string; onPick: (id: string) => void }) {
  const kids = useMemo(() => childrenOf(pages), [pages]);
  const branch = (parent: string | null, depth: number) =>
    (kids.get(parent) ?? []).map((p) => (
      <li key={p.id}>
        <button
          type="button"
          aria-current={p.id === current ? "page" : undefined}
          onClick={() => onPick(p.id)}
          style={{ paddingLeft: `${depth * 12 + 8}px` }}
          className={cn(
            "flex w-full items-center gap-1.5 rounded-md py-1 pr-2 text-left text-sm hover:bg-muted",
            p.id === current ? "bg-muted font-medium" : "text-muted-foreground",
          )}
        >
          <FileText className="size-3.5 shrink-0" />
          <span className="truncate">{p.title}</span>
        </button>
        {kids.has(p.id) && <ul>{branch(p.id, depth + 1)}</ul>}
      </li>
    ));
  return <ul className="flex flex-col gap-0.5">{branch(null, 0)}</ul>;
}

/**
 * El cuerpo de una página, con sus adjuntos ya bajados. Se pinta cuando han
 * terminado todos —bien o mal—: pintarlo antes mostraría cada imagen como
 * borrada hasta que llegara.
 */
function PageBody({ token, body, chip, onPage }: { token: string; body: string; chip: (id: string) => ReactNode; onPage: (id: string) => void }) {
  const { t } = useT();
  const ids = useMemo(() => citedAttachmentIds(body), [body]);
  const [urls, setUrls] = useState<Record<string, string | undefined> | null>(ids.length ? null : {});

  useEffect(() => {
    if (!ids.length) return;
    let alive = true;
    const made: string[] = [];
    Promise.all(
      ids.map((id) =>
        fetchSharedAttachment(token, id)
          .then((blob) => {
            const url = URL.createObjectURL(blob);
            if (alive) made.push(url);
            else URL.revokeObjectURL(url);
            return [id, url] as const;
          })
          .catch(() => [id, undefined] as const),
      ),
    ).then((pairs) => {
      if (alive) setUrls(Object.fromEntries(pairs));
    });
    return () => {
      alive = false;
      made.forEach((u) => URL.revokeObjectURL(u));
    };
  }, [ids, token]);

  const text = useMemo(() => rewriteAttachmentUrls(body), [body]);
  if (!urls) {
    return <DocSkeleton label={t("work:sharedDoc.loading")} />;
  }
  const blobOf = (src: string) => {
    const id = sharedAttachmentId(src);
    return id ? (urls[id] ?? null) : src;
  };
  return (
    <Markdown
      imageSrc={blobOf}
      pointChip={chip}
      onInternalLink={(href) => {
        // Nada de aquí navega la pestaña: quien lee no tiene sesión, y un
        // enlace de dentro de la app (`cac:`, `/tasks?…`) le llevaría al login.
        // Sólo se sigue lo que es de fuera, un adjunto ya bajado y una página
        // del propio árbol.
        const pageId = pageIdOf(href);
        const blob = sharedAttachmentId(href) ? blobOf(href) : null;
        if (pageId) onPage(pageId);
        else if (blob) window.open(blob, "_blank", "noopener,noreferrer");
        else if (/^https?:/.test(href) && !href.startsWith(window.location.origin + "/")) {
          window.open(href, "_blank", "noopener,noreferrer");
        }
        return true;
      }}
    >
      {text}
    </Markdown>
  );
}
