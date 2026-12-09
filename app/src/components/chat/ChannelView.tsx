import { usePresence } from "@/lib/use-presence";
import TabIndicator from "@/components/ui/tab-indicator";
import { useSlidingIndicator } from "@/lib/use-sliding-indicator";
import { MessagesSkeleton } from "@/components/ui/skeletons";
import { nombreDe } from "@/lib/nombres";
import { useAnclajeDeScroll } from "@/hooks/use-anclaje-de-scroll";
import { horaCorta } from "@/lib/fechas";
import i18next from "i18next";
import { useT } from "@/lib/i18n";
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { sameVoice } from "@/lib/same-voice";
import { ArrowLeft, Bell, BellOff, Bot, ChevronDown, CornerUpLeft, Film, Image, Link2, Loader2, MessageSquare, Pencil, Plus, Search, Send, Trash2, UserPlus, Volume2, X } from "lucide-react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Button } from "@/components/ui/button";
import MarkdownEditor, { type MarkdownEditorHandle } from "@/components/markdown/MarkdownEditor";
import FileDropZone from "@/components/FileDropZone";
import MessageToDoc from "@/components/chat/MessageToDoc";
import { ReactionPicker, Reactions } from "@/components/chat/Reactions";
import { ReplyingBar, ReplyQuote } from "@/components/chat/ReplyQuote";
import CallSummaryCard from "@/components/chat/CallSummaryCard";
import { callIdInBody } from "@/components/markdown/card-menu";
import Markdown from "@/components/markdown/Markdown";
import { openInternalRef } from "@/lib/open-ref";
import { useConfirm } from "@/components/ConfirmDialog";
import { useChatStore } from "@/store/chat.store";
import { usePeopleStore } from "@/store/people.store";
import type { ChatMessage } from "@/store/chat.store";
import { useAuthStore } from "@/store/auth.store";
import { useOrgsStore } from "@/store/orgs.store";
import { activo } from "@/lib/desde";
import VoiceBar from "@/components/chat/VoiceBar";
import GuestInviteDialog from "@/components/voice/GuestInviteDialog";
import VoiceStage from "@/components/voice/VoiceStage";
import { joinNames } from "@/lib/people-list";
import { useVoice } from "@/store/voice.store";
import { useTasksStore } from "@/store/tasks.store";
import { api } from "@/lib/api";
import { cn } from "@/lib/utils";
import RecordingsPanel from "@/components/recordings/RecordingsPanel";
import MediaTab from "@/components/chat/MediaTab";
import LinksTab from "@/components/chat/LinksTab";
import ThreadSearch from "@/components/chat/ThreadSearch";
import { useRecordings } from "@/store/recordings.store";
import type { ItemVisibility } from "@/types/task";

/**
 * Las pestañas de un canal.
 *
 * Sustituyen a la alternancia con las grabaciones que había aquí, que era un
 * apaño y lo decía en su propio comentario: este panel ya es el carril derecho,
 * así que el botón de Grabaciones tapaba el hilo entero para enseñar una bySpace.
 * Con pestañas, tapar el hilo es lo que se ha pedido.
 *
 * Buscar dentro de cada una está fuera de esta tanda a propósito: hacerlo sobre
 * lo que la pestaña tenga cargado encontraría sólo lo de la última ventana, que
 * es exactamente el fallo que estas listas existen para no tener.
 */
type Tab = "thread" | "media" | "recordings" | "links";

/**
 * The space's channel, beside the board rather than on top of it.
 *
 * A panel and not a tab, because the whole reason to build this instead of
 * using Slack is proximity: you talk about the cards while looking at them. A
 * tab would have made it a worse Slack in a window you have to leave.
 *
 * Known collision, accepted for v1: the task drawer also opens on the right and
 * covers this. Opening a card from the chat therefore hides the chat. Fixing it
 * properly means a two-column right rail, which is a layout change larger than
 * the feature.
 */
export default function ChannelView({
  spaceId,
  spaceName,
  onBack,
}: {
  spaceId: string;
  spaceName: string;
  /** Sólo en el teléfono: volver a la lista de canales. */
  onBack?: () => void;
}) {
  const { t } = useT();
  const messages = useChatStore((s) => s.messages);
  const loading = useChatStore((s) => s.loading);
  const hasMore = useChatStore((s) => s.hasMore);
  const loadingOlder = useChatStore((s) => s.loadingOlder);
  const openSpaceId = useChatStore((s) => s.spaceId);
  const fetch = useChatStore((s) => s.fetch);
  const fetchOlder = useChatStore((s) => s.fetchOlder);
  const markRead = useChatStore((s) => s.markRead);
  const post = useChatStore((s) => s.post);
  const following = useChatStore((s) => s.following);
  const fetchFollowing = useChatStore((s) => s.fetchFollowing);
  const setFollowing = useChatStore((s) => s.setFollowing);
  const sigo = following.includes(spaceId);
  // Dos condiciones y no una: se puede estar conectado a esta sala con la
  // pantalla minimizada, y entonces lo que toca ver es el hilo con el botón de
  // volver — no la llamada.
  const enLlamada = useVoice((s) => s.escenario && s.spaceId === spaceId && s.estado !== "fuera");

  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  // A qué se contesta, si se contesta a algo. Lo de otro canal no viaja:
  // cambiar de canal lo suelta.
  const [replyingTo, setReplyingTo] = useState<ChatMessage | null>(null);
  useEffect(() => setReplyingTo(null), [spaceId]);
  const myId = useAuthStore((s) => s.session?.id);
  // El compositor, para que la zona para soltar le entregue los ficheros.
  const composer = useRef<MarkdownEditorHandle>(null);
  const [tab, setTab] = useState<Tab>("thread");
  const tabBar = useSlidingIndicator<HTMLElement>(tab);
  const [invitados, setInvitados] = useState(false);
  const orgDelCanal = useOrgsStore((s) => s.currentOrgId);
  /**
   * Lo que se busca, **por pestaña activa y sólo en este canal**.
   *
   * Una caja y no cuatro: lo que cambia es dónde mira, no qué se escribe. Se
   * vacía al cambiar de pestaña porque «factura» quiere decir otra cosa en
   * Multimedia que en la conversación, y arrastrarla daría cero aciertos sin
   * explicar por qué.
   *
   * La búsqueda global de la paleta sigue siendo la otra pregunta —«¿dónde está
   * esto, en toda la organización?»—; ésta contesta «¿dónde lo dijimos, aquí?».
   */
  const [query, setQuery] = useState("");
  const searching = query.trim() !== "";
  const switchTab = (t: Tab) => {
    setTab(t);
    setQuery("");
  };
  // De esto depende que el botón exista: sin grabación montada en el servidor,
  // no se pinta nada.
  const politica = useRecordings((s) => s.policy[spaceId]);
  const loadPolicy = useRecordings((s) => s.loadPolicy);
  useEffect(() => {
    void loadPolicy(spaceId);
  }, [spaceId, loadPolicy]);
  // Reads the store at call time — see the `cards` prop on MarkdownEditor.
  const citableCards = useCallback(
    () =>
      (useTasksStore.getState().board?.tasks ?? []).map((t) => ({
        id: t.id,
        seq: t.seq,
        title: t.title,
      })),
    [],
  );
  // Colleagues for the `@` picker, read at trigger time like the cards.
  const fetchPeople = usePeopleStore((s) => s.fetchPeople);
  const people = useCallback(() => usePeopleStore.getState().current(), []);
  useEffect(() => {
    fetchPeople().catch(() => {});
    fetchFollowing().catch(() => {});
  }, [fetchPeople, fetchFollowing]);

  // Following the space the person navigated to.
  useEffect(() => {
    if (openSpaceId === spaceId) return;
    fetch(spaceId)
      .then(() => markRead(spaceId))
      .catch((e) => toast.error(String(e)));
  }, [spaceId, openSpaceId, fetch, markRead]);

  const { caja, enScroll, alFinal, hayNuevos } = useAnclajeDeScroll({
    items: messages,
    hayMas: hasMore,
    cargando: loadingOlder,
    cargarAnteriores: () => {
      fetchOlder().catch((e) => toast.error(String(e)));
    },
  });
  const pill = usePresence(hayNuevos);

  const send = async () => {
    const body = draft.trim();
    if (!body || sending) return;
    setSending(true);
    try {
      await post(spaceId, body, replyingTo?.id);
      setDraft("");
      setReplyingTo(null);
    } catch (e) {
      // The draft stays in the box: losing what someone typed because the
      // network blinked is worse than the failure itself.
      toast.error(String(e));
    } finally {
      setSending(false);
    }
  };

  const upload = async (file: File) => {
    const form = new FormData();
    form.append("file", file);
    try {
      const res = await api.postForm<{ data: { url: string; fileName: string } }>(
        `/api/v1/task-spaces/${spaceId}/chat/attachments`,
        form,
      );
      return { url: res.data.url, fileName: res.data.fileName };
    } catch (e) {
      toast.error(String(e));
      return null;
    }
  };

  // La llamada de *este* canal, abierta. Ocupa el sitio del hilo en vez de
  // flotar encima: una llamada tapada a medias por lo que hay detrás se lee
  // como un diálogo que se puede cerrar sin consecuencias, y colgar no lo es.
  if (enLlamada) return <VoiceStage spaceName={spaceName} />;

  return (
    // Toda la conversación es zona para soltar (como WhatsApp): lo soltado
    // va al compositor.
    <FileDropZone className="flex min-h-0 min-w-0 flex-1 flex-col bg-background" onFiles={(fs) => composer.current?.insertFiles(fs)}>
      <header className="flex h-12 shrink-0 items-center gap-2 border-b px-3">
        {onBack && (
          <button
            className="text-muted-foreground hover:text-foreground"
            aria-label={t("common:misc.backToChannels")}
            onClick={onBack}
          >
            <ArrowLeft className="size-4" />
          </button>
        )}
        <h2 className="min-w-0 truncate text-sm font-medium">#{spaceName}</h2>
        <QuienAnda />
        <VoiceBar spaceId={spaceId} />
        {/* Una reunión aparte para gente de fuera (W3). Al lado de la voz del
            canal y no dentro de ella: son dos salas distintas. */}
        {orgDelCanal && (
          <>
            <button
              onClick={() => setInvitados(true)}
              title={t("calls:dialogTitle")}
              className="motion-press flex h-8 shrink-0 items-center gap-1.5 rounded-lg border px-2.5 text-[13px] font-semibold text-muted-foreground hover:bg-accent hover:text-foreground"
            >
              <UserPlus className="size-3.5" /> {t("calls:inviteButton")}
            </button>
            <GuestInviteDialog
              open={invitados}
              onOpenChange={setInvitados}
              orgId={orgDelCanal}
              spaceId={spaceId}
            />
          </>
        )}
        {/* Salirse de un canal es pedir que lo corriente deje de avisar; las
            menciones llegan igual. Vive aquí y no en preferencias porque es una
            decisión por canal: los que te importan los sabes estando dentro. */}
        <button
          onClick={() => setFollowing(spaceId, !sigo).catch((e) => toast.error(String(e)))}
          title={
            sigo
              ? t("chat:followingTitle")
              : t("chat:notFollowingTitle")
          }
          className={cn(
            "motion-press ml-auto flex shrink-0 items-center gap-1 rounded-md border px-2 py-1 text-xs",
            sigo
              ? "border-primary/40 text-primary"
              : "text-muted-foreground hover:text-foreground",
          )}
        >
          {sigo ? <Bell className="size-3" /> : <BellOff className="size-3" />}
          {sigo ? t("chat:following") : t("chat:follow")}
        </button>
      </header>

      {/* Las pestañas en su propia fila y no dentro de la cabecera: ésa mide
          48px y ya lleva el nombre del canal, quién anda, la voz y el botón de
          seguir. Una fila más de 28px es más barata que perder el nombre del
          canal, que es lo que la gente viene a leer. */}
      <nav ref={tabBar.ref} role="tablist" className="relative flex shrink-0 items-center gap-1 border-b px-2 py-1">
        <TabIndicator rect={tabBar.rect} first={tabBar.first} variant="pill" className="bg-primary/10" />
        <TabButton slid={!!tabBar.rect} current={tab} value="thread" onPick={switchTab} icon={MessageSquare}>
          {t("chat:tabConversation")}
        </TabButton>
        <TabButton slid={!!tabBar.rect} current={tab} value="media" onPick={switchTab} icon={Image}>
          {t("chat:tabMedia")}
        </TabButton>
        {/* Sólo si el servidor graba. Sin política no hay pestaña, igual que
            antes no había botón: una instalación sin grabación montada no debe
            enseñar una bySpace que siempre va a estar vacía. */}
        {politica?.enabled && (
          <TabButton slid={!!tabBar.rect} current={tab} value="recordings" onPick={switchTab} icon={Film}>
            {t("recordings:panelTitle")}
          </TabButton>
        )}
        <TabButton slid={!!tabBar.rect} current={tab} value="links" onPick={switchTab} icon={Link2}>
          {t("chat:tabLinks")}
        </TabButton>
        {/* La caja a la derecha de las pestañas, en la misma fila: es un
            modificador de la pestaña activa, no una pantalla aparte. Las
            grabaciones no se buscan —son cuatro filas con fecha y quién
            grabó— así que ahí no se ofrece. */}
        {tab !== "recordings" && (
          <div className="ml-auto flex min-w-0 flex-1 items-center gap-1 pl-2">
            <Search className="size-3 shrink-0 text-muted-foreground" />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t("chat:searchHere", { name: spaceName })}
              className="min-w-0 flex-1 bg-transparent text-xs outline-none placeholder:text-muted-foreground"
            />
            {searching && (
              <button
                onClick={() => setQuery("")}
                aria-label={t("chat:clearSearch")}
                className="shrink-0 text-muted-foreground hover:text-foreground"
              >
                <X className="size-3" />
              </button>
            )}
          </div>
        )}
      </nav>

      {tab !== "thread" || searching ? (
        <div className="min-h-0 flex-1 overflow-y-auto">
          {/* Buscando, el hilo se sustituye por sus aciertos en vez de
              filtrarse en el sitio: el hilo tiene anclaje de deslizamiento y se
              refresca solo al llegar un mensaje, y filtrarlo ahí movería lo que
              estás leyendo cada vez que alguien escribe. Ver `ThreadSearch`. */}
          {tab === "thread" && <ThreadSearch spaceId={spaceId} query={query} />}
          {tab === "recordings" && <RecordingsPanel spaceId={spaceId} />}
          {tab === "media" && <MediaTab spaceId={spaceId} query={query} />}
          {tab === "links" && <LinksTab spaceId={spaceId} query={query} />}
        </div>
      ) : (
      <>
      <div className="relative flex min-h-0 flex-1 flex-col">
      <div ref={caja} onScroll={enScroll} data-thread className="min-h-0 flex-1 overflow-y-auto p-3">
        {loadingOlder && (
          <div className="flex justify-center pb-2">
            <Loader2 className="size-4 animate-spin text-muted-foreground" />
          </div>
        )}
        {loading && messages.length === 0 ? (
          <MessagesSkeleton label={t("chat:loading")} />
        ) : messages.length === 0 ? (
          <p className="pt-6 text-center text-xs text-muted-foreground">
            {t("chat:emptyTeamOnly")}
          </p>
        ) : (
          <div className="space-y-3">
            {messages.map((m, i) => (
              <Message
                key={m.id}
                m={m}
                spaceId={spaceId}
                spaceName={spaceName}
                onUpload={upload}
                cards={citableCards}
                people={people}
                // Una línea del sistema cita la grabación con `cac:recording/…`,
                // y pulsarla salta a su pestaña en vez de sacar a nadie al
                // navegador con una URL que sólo significa algo aquí dentro.
                onOpenRecordings={() => switchTab("recordings")}
                onReply={() => {
                  setReplyingTo(m);
                  composer.current?.focus();
                }}
                // Consecutive lines from one person read as one turn of speech.
                grouped={sameVoice(messages[i - 1], m)}
              />
            ))}
          </div>
        )}
      </div>
      {/* «Nuevos ↓», y sólo cuando llega algo mientras lees hacia arriba.
          
          Es la mitad que hace usable leer historia: sin ella, o te arranca de
          donde estás en cada mensaje, o se acumulan sin que lo sepas. Flota
          sobre la bySpace para no empujar el contenido y mover lo que estás
          leyendo, que sería el mismo fallo por otro camino. */}
      {pill.present && (
        <button
          onClick={alFinal}
          data-closing={pill.closing || undefined}
          className="motion-press motion-pop-in absolute bottom-3 left-1/2 z-10 flex -translate-x-1/2 items-center gap-1 [--pop-origin:bottom_center]
                     rounded-full border bg-primary px-3 py-1 text-xs font-medium
                     text-primary-foreground shadow-lg"
        >
          {t("chat:newMessages")} <ChevronDown className="size-3" />
        </button>
      )}
      </div>

      <VozEnCurso spaceId={spaceId} />

      <div className="shrink-0 border-t p-2">
        {replyingTo && (
          <ReplyingBar
            authorName={replyingTo.authorUserId === myId && !replyingTo.agent?.name ? t("chat:you") : replyingTo.agent?.name || replyingTo.authorName}
            body={replyingTo.body}
            onCancel={() => setReplyingTo(null)}
          />
        )}
        <MarkdownEditor
          ref={composer}
          value={draft}
          onChange={setDraft}
          onUpload={upload}
          // The cards of whichever board is open, read when `#` is typed rather
          // than captured now: the composer outlives the board it was mounted
          // beside.
          cards={citableCards}
          people={people}
          minHeight="3rem"
          maxHeight="40vh"
          onSubmit={send}
          // The rule that keeps the four ways of writing in cac apart, said
          // where the decision is actually made rather than in a doc nobody
          // opens. If people don't know where to write, the feature failed.
          placeholder={t("chat:placeholder")}
        />
        <div className="mt-1 flex justify-end">
          <Button size="sm" onClick={send} disabled={sending || !draft.trim()}>
            {sending ? (
              <Loader2 className="mr-1 size-3 animate-spin" />
            ) : (
              <Send className="mr-1 size-3" />
            )}
            {t("chat:send")}
          </Button>
        </div>
      </div>
      </>
      )}
    </FileDropZone>
  );
}

function Message({
  m,
  spaceId,
  spaceName,
  grouped,
  onUpload,
  cards,
  people,
  onOpenRecordings,
  onReply,
}: {
  m: ChatMessage;
  spaceId: string;
  spaceName: string;
  grouped: boolean;
  // Editing is composing: the same citation picker and the same image upload,
  // or fixing a typo in a message that has an image would drop it.
  onUpload: (file: File) => Promise<{ url: string; fileName: string } | null>;
  cards: () => { id: string; seq: number; title: string }[];
  people: () => { id: string; username: string }[];
  onOpenRecordings: () => void;
  onReply: () => void;
}) {
  const { t } = useT();
  const session = useAuthStore((s) => s.session);
  const edit = useChatStore((s) => s.edit);
  const withdraw = useChatStore((s) => s.withdraw);
  const react = useChatStore((s) => s.react);
  const reaccionar = (emoji: string, on: boolean) => react(spaceId, m.id, emoji, on);
  const confirm = useConfirm();

  // Una tarjeta, un documento o una grabación citados se abren dentro. Ver
  // `openInternalRef`.
  const openCited = (href: string) => openInternalRef(href, { onOpenRecordings });

  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(m.body);
  const [saving, setSaving] = useState(false);

  /**
   * Una línea que puso cac, no una persona.
   *
   * **Esto va antes que `mine`, y por eso existe.** La fila lleva de autor a
   * quien provocó la línea —quien grabó—, así que sin esta rama esa persona
   * vería su propio aviso automático a la derecha, firmado con su nombre y con
   * Editar y Retirar encima. Un mensaje que parece infalsificable y cuyo texto
   * se puede cambiar es peor que no tenerlo; el servidor lo rechaza de todas
   * formas (`not-a-user-message`), y aquí lo que se evita es ofrecerlo.
   *
   * Un backend anterior a la columna no manda `kind` y entonces esto es
   * `false`: todo vuelve a ser de una persona, que es como era.
   */
  const fromSystem = m.kind === "system";

  // Only the author edits or withdraws. A superadmin may too, but the button is
  // not offered — the server allows it for cleanup, the UI doesn't invite it.
  const agentName = m.agent?.name;
  const mine = !fromSystem && !agentName && session?.id === m.authorUserId;
  const edited = !fromSystem && m.updatedAt && m.updatedAt !== m.createdAt;

  const save = async () => {
    const body = draft.trim();
    if (!body) return;
    setSaving(true);
    try {
      await edit(spaceId, m.id, body);
      setEditing(false);
    } catch (e) {
      toast.error(String(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    // Lo propio a la derecha, lo demás a la izquierda: la señal se lee antes
    // que cualquier nombre, que es lo que hace falta en una conversación
    // rápida.
    //
    // Sólo el globo propio se limita en ancho. Partir la columna por la mitad
    // dejaría los mensajes de terceros a media anchura sin ganar nada —son los
    // que más se leen—, así que los ajenos siguen ocupando la línea entera y es
    // el mío el que se aparta.
    <div data-msg-id={m.id} className={cn("group flex flex-col", mine && "items-end")}>
      {!grouped && (
        <div
          className={cn(
            "mb-0.5 flex items-center gap-2 text-xs text-muted-foreground",
            mine && "flex-row-reverse",
          )}
        >
          {fromSystem ? (
            // Un chip en vez de un nombre. No es «de nadie»: es de cac, y
            // decirlo con la misma tipografía que una persona lo haría pasar
            // por una.
            <span
              title={t("chat:systemTitle")}
              className="rounded border border-muted-foreground/30 px-1 font-medium uppercase tracking-wide"
            >
              {t("chat:systemAuthor")}
            </span>
          ) : (
            <span className={cn("font-medium", mine ? "text-primary" : "text-foreground")}>
              {mine ? "You" : agentName || m.authorName || "unknown"}
            </span>
          )}
          {/* Lo escribió un agente con el token de esta persona: el nombre es
              el suyo, pero no lo tecleó ella. Ver `sameVoice`. */}
          {(m.via === "mcp" || agentName) && (
            <span className="flex items-center gap-1" data-testid="via-agent">
              <Bot className="size-3" />
              {t("common:feedback.viaAgent")}
            </span>
          )}
          <span>
            {horaCorta(m.createdAt)}
          </span>
          {edited && <span className="italic">edited</span>}
        </div>
      )}
      <div
        className={cn(
          // El hueco de la flecha y de la carita de reaccionar. Sin él el texto
          // pasa por debajo y los iconos tapan justo las primeras letras de la
          // línea que ibas a leer; reservarles el sitio es lo que hace que no
          // cubran nada nunca. Una línea del sistema sólo lleva la carita.
          "relative min-w-0 rounded-md py-1 pl-2 hover:bg-muted/40",
          fromSystem ? "pr-7" : "pr-12",
          grouped && "mt-0.5",
          mine
            ? "max-w-[75%] rounded-tr-sm border border-primary/25 bg-primary/10"
            : "w-full",
        )}
      >
        {editing ? (
          <div className="space-y-2">
            <MarkdownEditor
              value={draft}
              onChange={setDraft}
              onUpload={onUpload}
              cards={cards}
              people={people}
              minHeight="3rem"
              autoFocus
            />
            <div className="flex gap-2">
              <Button size="sm" onClick={save} disabled={saving || !draft.trim()}>
                {saving && <Loader2 className="mr-1 size-3 animate-spin" />}
                {t("chat:save")}
              </Button>
              <Button size="sm" variant="outline" onClick={() => setEditing(false)}>
                {t("chat:cancel")}
              </Button>
            </div>
          </div>
        ) : (
          <>
            {m.replyTo && <ReplyQuote quote={m.replyTo} />}
            {/* El resumen de una llamada es una tarjeta, no una frase. Con
                `key` en el cuerpo: cuando la grabación queda lista el
                servidor reescribe la línea, y la tarjeta se vuelve a pedir. */}
            {fromSystem && callIdInBody(m.body) ? (
              <CallSummaryCard
                key={m.body}
                sessionId={callIdInBody(m.body)!}
                body={m.body}
                onOpenRecording={onOpenRecordings}
                onInternalLink={openCited}
              />
            ) : (
              <Markdown onInternalLink={openCited}>{m.body}</Markdown>
            )}
            {/* Poner la primera reacción: al pasar por encima, junto a la
                flecha. También en una línea del sistema —celebrar que la
                grabación ya está es para lo que sirven—, y entonces ocupa el
                sitio de la flecha, que ahí no hay. */}
            <ReactionPicker
              reactions={m.reactions}
              onReact={(e, on) => reaccionar(e, on).catch(() => toast.error(t("chat:reactFailed")))}
              className={cn(
                "absolute top-1 rounded p-0.5 opacity-0 transition-opacity focus:opacity-100 group-hover:opacity-100 data-[popup-open]:opacity-100",
                fromSystem ? "right-1" : "right-6",
              )}
            />
            {/* Con aire: iban a `px-1` y `gap-1` sobre iconos de 12px, así que
                las tres acciones formaban un solo borrón imposible de acertar.
                Cada botón tiene ahora su propia zona de pulsación. */}
            {/* Una flecha, y las opciones dentro. La barra flotante ponía
                tres iconos de 12px sobre el texto: había que acertarle a uno
                de tres blancos diminutos que además tapaban lo escrito. Una
                sola diana abre una bySpace con los nombres de las cosas. */}
            {/* Y sin desplegable ninguno en una línea del sistema: volverla
                tarea o documento copiaría un aviso automático, y Editar y
                Retirar no son suyos. Gobernado por `kind` y **no** por `mine`,
                que en esta fila dice que sí. */}
            {!fromSystem && (
            <DropdownMenu>
              <DropdownMenuTrigger
                aria-label={t("chat:messageActions")}
                className="absolute right-1 top-1 rounded p-0.5 text-muted-foreground opacity-0 transition-opacity hover:bg-accent hover:text-foreground focus:opacity-100 group-hover:opacity-100 data-[popup-open]:opacity-100"
              >
                <ChevronDown className="size-3.5" />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="min-w-40">
                <DropdownMenuItem onClick={onReply}>
                  <CornerUpLeft className="size-4" />
                  {t("chat:reply")}
                </DropdownMenuItem>
                <MessageToTask body={m.body} spaceId={spaceId} spaceName={spaceName} />
                <MessageToDoc
                  body={m.body}
                  messageId={m.id}
                  spaceId={spaceId}
                  spaceName={spaceName}
                />
                {mine && (
                  <>
                    <DropdownMenuItem
                      onClick={() => {
                        setDraft(m.body);
                        setEditing(true);
                      }}
                    >
                      <Pencil className="size-4" />
                      {t("chat:edit")}
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      variant="destructive"
                      onClick={async () => {
                        const ok = await confirm({
                          title: t("chat:withdrawTitle"),
                          description: t("chat:withdrawBody"),
                          confirmText: t("chat:withdraw"),
                          destructive: true,
                        });
                        if (!ok) return;
                        withdraw(spaceId, m.id).catch((e) => toast.error(String(e)));
                      }}
                    >
                      <Trash2 className="size-4" />
                      {t("chat:withdraw")}
                    </DropdownMenuItem>
                  </>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
            )}
          </>
        )}
      </div>
      <Reactions reactions={m.reactions} onReact={reaccionar} align={mine ? "end" : "start"} />
    </div>
  );
}

/**
 * Una pestaña. Un `<button role="tab">` y no un enlace: esto no cambia de
 * pantalla ni de URL, sólo de lo que ocupa el carril.
 */
function TabButton({
  slid,
  current,
  value,
  onPick,
  icon: Icon,
  children,
}: {
  current: Tab;
  value: Tab;
  /** Si la pastilla que se desliza ya marca la activa. */
  slid?: boolean;
  onPick: (t: Tab) => void;
  icon: typeof Film;
  children: React.ReactNode;
}) {
  const active = current === value;
  return (
    <button
      role="tab"
      aria-selected={active}
      onClick={() => onPick(value)}
      className={cn(
        // `relative` para quedar encima de la pastilla que se desliza.
        "motion-press relative flex shrink-0 items-center gap-1 rounded-md px-2 py-1 text-xs",
        active
          ? cn("font-medium text-primary", !slid && "bg-primary/10")
          : "text-muted-foreground hover:text-foreground",
      )}
    >
      <Icon className="size-3" />
      {children}
    </button>
  );
}

/**
 * Turn a message into a card in the list currently open.
 *
 * Deliberately no list picker: the target is the board you are looking at, and
 * the button says so. A picker would be a second tree to navigate inside a
 * 320px panel to save one drag.
 *
 * It goes through the same visibility question the board asks, rather than
 * around it. A message written in an internal channel becoming a card a client
 * can read is exactly the leak this whole feature was designed to make
 * impossible, and skipping the prompt "because chat is internal" would be the
 * one code path that does it.
 */
function MessageToTask({
  body,
  spaceId,
  spaceName,
}: {
  body: string;
  spaceId: string;
  spaceName: string;
}) {
  const { t } = useT();
  const activeListId = useTasksStore((s) => s.activeListId);
  const tree = useTasksStore((s) => s.tree);
  const createTask = useTasksStore((s) => s.createTask);
  const confirm = useConfirm();

  // The list has to belong to this space: a card made from #portento's channel
  // landing on a list of another client's board is a mistake with a blast
  // radius, so it is refused rather than warned about.
  const space = tree.find((s) => s.id === spaceId);
  const inThisSpace = Boolean(
    space &&
      activeListId &&
      (space.lists.some((l) => l.id === activeListId) ||
        space.folders.some((f) => f.lists.some((l) => l.id === activeListId))),
  );

  const channelOfList = (() => {
    if (!space || !activeListId) return undefined;
    for (const l of space.lists) if (l.id === activeListId) return l.projectId ?? space.projectId;
    for (const f of space.folders) {
      for (const l of f.lists) if (l.id === activeListId) return l.projectId ?? space.projectId;
    }
    return undefined;
  })();

  const title = firstLine(body);

  return (
    <DropdownMenuItem
      disabled={!inThisSpace}
      title={
        inThisSpace
          ? undefined
          : `Open a list in #${spaceName} to turn messages into tasks`
      }
      onClick={async () => {
        if (!inThisSpace) return;
        let visibility: ItemVisibility | undefined;
        if (channelOfList) {
          const share = await confirm({
            title: t("chat:clientSeesTitle"),
            description: t("chat:clientSeesBody"),
            confirmText: t("chat:visibleToThem"),
            cancelText: t("chat:internal"),
          });
          visibility = share ? "public" : "internal";
        }
        // The whole message becomes the body, not just the title line — the
        // detail is usually in the lines after the first, and a card that
        // dropped them would send people back to the channel to re-read it.
        const description = `${body}\n\n— from the #${spaceName} channel`;
        createTask(title, undefined, visibility, description).catch((e) =>
          toast.error(String(e)),
        );
      }}
    >
      <Plus className="size-4" />
      {t("chat:createTask")}
    </DropdownMenuItem>
  );
}

/** A card needs a title, and a message's first line is the closest thing it has. */
function firstLine(body: string): string {
  const line = body.split("\n").find((l) => l.trim().length > 0)?.trim() ?? i18next.t("common:misc.message");
  return line.length > 120 ? line.slice(0, 117) + "…" : line;
}

/**
 * Quién de esta organización anda por aquí.
 *
 * En la cabecera y no junto a cada mensaje: un punto por línea es ruido, y la
 * pregunta que un canal contesta es «¿hay alguien ahora mismo?». Se lee de la
 * misma bySpace de colegas que ya alimenta el selector de `@`, así que no cuesta
 * ninguna petición nueva.
 *
 * Sale con cuentagotas —tres caras y un contador— porque la cabecera mide 48px
 * y una fila de veinte iniciales tapa el nombre del canal, que es lo que la
 * gente viene a leer.
 */
function QuienAnda() {
  const orgId = useOrgsStore((s) => s.currentOrgId);
  const gente = usePeopleStore((s) => (orgId ? s.byOrg[orgId] : undefined)) ?? [];
  const yo = useAuthStore((s) => s.session?.id);
  const aqui = gente.filter((p) => p.id !== yo && activo(p.lastSeenAt));
  if (aqui.length === 0) return null;

  return (
    <span
      className="flex shrink-0 items-center gap-1 text-xs text-muted-foreground"
      title={`Active recently: ${aqui.map(nombreDe).join(", ")}`}
    >
      <span className="size-1.5 rounded-full bg-success" />
      {aqui.slice(0, 3).map(nombreDe).join(", ")}
      {aqui.length > 3 && ` +${aqui.length - 3}`}
    </span>
  );
}

/**
 * «Están hablando aquí ahora mismo».
 *
 * Pegado al hilo y no sólo en la cabecera porque el hilo es donde está la
 * mirada: se llega a un canal a leer lo que se dijo, y sin este aviso te enteras
 * de la conversación en curso media hora tarde, cuando ya terminó. El botón de
 * la cabecera lo dice también, pero lo dice arriba y en pequeño.
 *
 * Desaparece en cuanto entras: dentro de la llamada, contarte que la llamada
 * existe es ruido.
 */
function VozEnCurso({ spaceId }: { spaceId: string }) {
  // Todos los hooks **antes** del primer return, sin excepción.
  //
  // `useT` estaba debajo del corte de abajo, y eso es lo que rompía: cuando no
  // hay nadie en la sala este componente salía con cuatro hooks, y cuando
  // entraba alguien corría cinco. React lleva la cuenta por posición, así que
  // el sexto render lanzaba «rendered more hooks than during the previous
  // render» y se caía la pantalla entera de canales.
  const dentro = useVoice((s) => s.ocupacion[spaceId]);
  const enSala = useVoice((s) => s.spaceId);
  const estado = useVoice((s) => s.estado);
  const entrar = useVoice((s) => s.entrar);
  const { t, i18n } = useT();
  if (!dentro?.length || (enSala === spaceId && estado !== "fuera")) return null;

  const nombres = dentro.map((p) => p.name || p.identity);

  return (
    <div className="mx-3 mb-2 flex shrink-0 items-center gap-2.5 rounded-lg border border-dashed border-success/30 bg-success/5 px-3 py-2.5 text-[13px] text-muted-foreground">
      <Volume2 className="size-[15px] shrink-0 text-success" />
      {/* La frase entera, con su plural, sale del catálogo: el verbo concuerda
          con cuántos son y partirla por la mitad la deja sin arreglo posible en
          un idioma que ordene distinto. */}
      <span className="min-w-0 truncate">
        {t("common:voice.inChannel", {
          people: joinNames(nombres, i18n.language),
          count: nombres.length,
        })}
      </span>
      <button
        onClick={() => void entrar(spaceId)}
        className="ml-auto shrink-0 font-semibold text-success hover:underline"
      >
        {t("common:voice.join")}
      </button>
    </div>
  );
}
