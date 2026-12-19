import { showDesktopNotification } from "@/lib/desktop-notify";
import { playNotifySound } from "@/lib/notify-sound";
import { pushActiveHere } from "@/lib/push";
import { isTauri, isWebBuild } from "@/lib/platform";
import { useEffect } from "react";
import { toast } from "sonner";
import {
  isPermissionGranted,
  requestPermission,
} from "@tauri-apps/plugin-notification";
import { apiUrl, refreshAccessToken } from "@/lib/api";
import { adoptarMembresia } from "@/lib/membresia";
import i18next from "i18next";
import type { MessageKey } from "@/lib/i18n";

import { STATUS_LABEL_KEYS, normalizeStatus } from "@/types/report";
import { urlTicket } from "@/lib/url-ticket";
import { nombreDe } from "@/lib/nombres";
import { useAuthStore } from "@/store/auth.store";
import { useCalls, type CallKnock } from "@/store/calls.store";
import { useDeploymentsStore, type DeployLogEvent } from "@/store/deployments.store";
import { useActivityStore } from "@/store/activity.store";
import type { Deployment, ImageBuild } from "@/types/deploy";
import type { WorkflowRun } from "@/types/activity";
import { useReportsStore } from "@/store/reports.store";
import { useTasksStore } from "@/store/tasks.store";
import { useChatStore } from "@/store/chat.store";
import { useDMStore } from "@/store/dm.store";
import { useConnectionStore } from "@/store/connection.store";
import { useNotificationsStore } from "@/store/notifications.store";
import { useBackupsStore } from "@/store/backups.store";
import type { Backup, BackupLogEvent } from "@/types/backups";
import { useInboxStore } from "@/store/inbox.store";
import { meetScope, useRecordings, type Recording } from "@/store/recordings.store";
import { useVoice, type TimbreEntrante } from "@/store/voice.store";
import { useCallChat } from "@/store/call-chat.store";
import { useMeetingsStore, type ReunionEntrante } from "@/store/meetings.store";
import { useMyWorkStore } from "@/store/mywork.store";
import { useRepoDocs } from "@/store/repo-docs.store";
import { usePostsStore } from "@/store/posts.store";
import { useAgentRequestsStore } from "@/store/agent-requests.store";
import { bringToFront } from "@/lib/window-front";

type Payload = {
  reportId?: string;
  folio?: string;
  title?: string;
  status?: string;
  /**
   * Which side caused the event — "team", "reporter", or "project:<slug>". A
   * tenant uses it to ignore its own actions; it names a side, not a person.
   */
  from?: string;
  /**
   * Which *person* caused it, when it was one of ours.
   *
   * Needed because every console in the organization hears "team", including
   * the one that just wrote the comment — so without this you get told about
   * your own reply, which is how this was noticed.
   */
  actorId?: string;
};

async function ensureNotifyPermission(): Promise<boolean> {
  // En el navegador se mira el permiso tal cual, sin pedirlo: pedirlo al
  // arrancar es un aviso que nadie entiende, y el botón de «avisos en este
  // dispositivo» ya lo pide cuando toca. El plugin de Tauri, sin Tauri, lanza.
  if (!isTauri) return typeof Notification !== "undefined" && Notification.permission === "granted";
  try {
    if (await isPermissionGranted()) return true;
    return (await requestPermission()) === "granted";
  } catch {
    return false; // not in a Tauri context / plugin unavailable
  }
}

/**
 * Cómo se llama la ficha de la que va un aviso.
 *
 * El folio primero porque es lo que se cita —«portento-89»— y el título detrás
 * porque es lo que se reconoce. Sin esto, lo mejor que se podía decir era
 * «cambió el estado de un reporte»: cierto, inútil, y con tres abiertos ni
 * siquiera dice cuál — o sea, hay que abrir la app para saber si te importaba,
 * que es lo que un aviso viene a evitar.
 *
 * El servidor manda los dos en **todos** los eventos de ficha justamente para
 * esto. Es el mismo arreglo que ya se hizo con el chat, donde la consola sólo
 * tenía un id de espacio y anunciaba «un mensaje en un canal».
 *
 * Fuera del conmutador y exportada para poder probarla: una copia en la prueba
 * pasaría verde mientras ésta se va por otro lado.
 */
export const nombreDeFicha = (p: { folio?: unknown; title?: unknown }): string =>
  [p.folio, p.title].filter((x) => typeof x === "string" && x).join(" · ");

const inTauri = isTauri;

/*
 * Aquí vivía una puerta: «si la ventana tiene el foco, no mandes nada al
 * escritorio, que ya lo estás viendo». Se ha quitado, y merece contarse porque
 * la idea suena razonable.
 *
 * No lo es, por dos motivos. **Tener el foco no es estar mirando eso**: con cac
 * delante en la pantalla de servidores, un directo que llega es exactamente lo
 * que hay que anunciar, y la puerta lo silenciaba. Y cada rama de abajo ya
 * contesta la pregunta buena —«¿estás mirando *este* canal, *esta*
 * conversación?»— y se salta el aviso ella misma; las menciones se saltan
 * incluso eso, a propósito.
 *
 * Así que la puerta no añadía precisión: le quitaba. Su efecto real era que en
 * un gestor de ventanas donde la app pasa mucho tiempo enfocada no salía ni un
 * aviso del sistema en todo el día, mientras el navegador de al lado sí los
 * sacaba — que es como se descubrió.
 */

// Fallback (browser, no Tauri) only — in the app the stream lives in Rust.
const MAX_BACKOFF_MS = 30_000;
const PING_TIMEOUT_MS = 60_000;

/**
 * ¿Acaba de volver el stream de una caída?
 *
 * Un evento emitido mientras la conexión estaba muerta **no se reenvía** al
 * reconectar. Así que reconectar en silencio deja la pantalla con un hueco que
 * nada delata: los mensajes de ese rato no llegaron y no van a llegar. Quien
 * responde `true` aquí está diciendo «hay que volver a pedir lo que hay a la
 * vista».
 *
 * El primer `open` **no** cuenta: es el arranque, y ahí las pantallas acaban de
 * pedir sus datos. Distinguirlo es toda la razón de que esto tenga estado.
 *
 * Se exporta para poder probarlo de verdad, y lo usan los dos transportes —el
 * de Rust y el de `EventSource`—, que tenían el mismo agujero por separado.
 */
/**
 * ¿Este evento deja fila en la campana?
 *
 * El backend guarda la notificación en su tabla, pero la campana no se entera
 * sola: hay que volver a pedir la bandeja. Sólo lo hacían tres ramas del
 * conmutador —reportes y comentarios de tarea—, así que un mensaje de canal o un
 * directo se guardaban y **no aparecían** hasta que algo recargaba la bandeja
 * por otro motivo: arrancar la app, iniciar sesión o cambiar de organización.
 * Desde fuera parecía que llegaban al entrar en la sección.
 *
 * Se escribe como lista y no repartido por el conmutador para que se pueda leer
 * de un vistazo qué avisa y qué no — que es justo la pregunta que nadie podía
 * contestar cuando esto estaba roto.
 */
const DEJAN_FILA = new Set([
  "report:new",
  // El vigilante de la telemetría: llega ya escrito en la campana.
  "telemetry:alert",
  "report:comment",
  "task:comment",
  "task:assigned",
  "task:status",
  "chat:message",
  "chat:mention",
  "dm:message",
  // Una reunión deja constancia además de sonar: la tarjeta caduca en un
  // minuto, y quien no estaba delante tiene que poder enterarse después de que
  // la hubo.
  "meeting:reminder",
  // Un agente que te avisa (#153): llega ya escrito en tu campana.
  "agent:notice",
  // El muro (#189): un feedback nuevo deja fila en la campana del equipo de
  // cac, y un comentario en la del autor y de quienes comentaron.
  "post:new",
  "post:comment",
]);

/**
 * Los que dejan fila **según lo que traen** (R9): un run del CI sólo cuando
 * termina, y un deploy sólo cuando acaba. Mientras corren se ven en vivo en la
 * Actividad, pero releer la campana en cada paso sería pedir la bandeja tres
 * veces por run sin que haya nada nuevo en ella.
 */
const DEJAN_FILA_SI: Record<string, (p: Record<string, unknown>) => boolean> = {
  "ci:run": (p) => p.status === "completed",
  "deploy:status": (p) => p.status === "succeeded" || p.status === "failed",
  // Un backup que falla deja fila a los admins (#166); uno que va bien, no.
  "backup:status": (p) => p.status === "failed",
};

/** Lo que manda el vigilante de la telemetría por el stream. */
interface TelemetryAlert {
  key: string;
  device: string;
  project: string;
  body?: string;
  link: string;
}

/** La clave que manda el servidor → su frase. Una desconocida no avisa. */
const TELEMETRY_TITLE: Record<string, MessageKey> = {
  "telemetry.silent": "notifications:telemetry.silent",
  "telemetry.back": "notifications:telemetry.back",
  "telemetry.unhealthy": "notifications:telemetry.unhealthy",
  "telemetry.healthy": "notifications:telemetry.healthy",
};

export function tocaLaCampana(evento: string, data?: string): boolean {
  if (DEJAN_FILA.has(evento)) return true;
  const si = DEJAN_FILA_SI[evento];
  if (!si || data === undefined) return false;
  try {
    return si(JSON.parse(data) as Record<string, unknown>);
  } catch {
    return false;
  }
}

export function vigilanteDeReconexion() {
  let caido = false;
  return (estado: "open" | "connecting" | "down"): boolean => {
    if (estado === "down") {
      caido = true;
      return false;
    }
    if (estado === "open" && caido) {
      caido = false;
      return true;
    }
    return false;
  };
}
const WATCHDOG_TICK_MS = 15_000;

/**
 * Subscribes to the backend's org-scoped event stream and keeps the boards live.
 *
 * The stream itself runs in the Rust core: `EventSource` can't set headers, so
 * it forced the access token into the query string — where it ends up in the
 * server's access log — and left reconnection, backoff and the missed-ping
 * watchdog sitting on a connection the webview owned. Rust holds the socket now
 * and forwards each frame; this hook only decides what a frame means.
 *
 * The `EventSource` path below is kept for running the UI in a plain browser.
 */
export function useReportEvents() {
  // The token itself, not a boolean: access tokens live 60 minutes, and Rust is
  // handed the value once at connect time. Depending on `!!accessToken` meant a
  // refresh swapped the token without anything reconnecting — the stream 401'd
  // and stayed down until the app was restarted, roughly once an hour.
  const token = useAuthStore((s) => s.accessToken);

  useEffect(() => {
    const authed = !!token;
    // Guests never subscribe, so the stream is idle rather than broken — without
    // this the connection banner would nag them about live updates being down.
    if (!authed) {
      useConnectionStore.getState().setStream("idle");
      return;
    }
    useConnectionStore.getState().setStream("connecting");

    let stopped = false;
    let canNotify = false;
    ensureNotifyPermission().then((ok) => (canNotify = ok));

    /**
     * Record it, and tell the OS unless the user is already looking at us.
     *
     * The record happens either way. An OS notification that never fires
     * leaves no trace at all, which is exactly what made "it didn't arrive"
     * indistinguishable from "nothing happened" — see the notifications store.
     */
    /**
     * Vuelve a pedir la bandeja del servidor.
     *
     * El backend ya escribe la fila; sin esto, con la app abierta el contador
     * de la campana no se movía hasta cambiar de organización o reiniciar — la
     * notificación existía y no se veía, que es la mitad del fallo original
     * contada al revés.
     *
     * Del `orgId` que la bandeja ya tiene: quien la cargó sabe de qué
     * organización es, y adivinarlo aquí sería una segunda fuente para la misma
     * verdad.
     */
    const releerBandeja = () => {
      const inbox = useInboxStore.getState();
      void inbox.load(inbox.orgId).catch(() => {});
    };

    const notify = (kind: string, title: string, body: string, reportId?: string) => {
      void (async () => {
        const log = useNotificationsStore.getState().add;
        // Con la campana empujada a este navegador (W2), el aviso del sistema
        // lo pone el service worker; ponerlo también aquí lo duplicaría.
        if (isWebBuild && pushActiveHere()) return;
        if (!canNotify) {
          log({ kind, title, body, reportId, delivery: "failed", error: "permission not granted" });
          return;
        }
        try {
          await showDesktopNotification({ title, body });
          playNotifySound(kind);
          log({ kind, title, body, delivery: "os", reportId });
        } catch (e) {
          log({
            kind, title, body, reportId,
            delivery: "failed",
            error: e instanceof Error ? e.message : String(e),
          });
        }
      })();
    };

    /**
     * Volver a pedir lo que hay en pantalla.
     *
     * Se llama al recuperar el foco y —lo que faltaba— **cuando el stream se
     * cae y vuelve**. Un evento emitido mientras nadie escuchaba no se reenvía:
     * si no se recupera aquí, se ha perdido hasta que alguien recargue.
     *
     * Antes sólo miraba los reportes, y por eso el chat se quedaba atrás sin
     * que nada lo delatara: los mensajes llegaban en vivo o no llegaban. Es la
     * causa de tener que recargar para leer lo que te habían escrito, y se nota
     * sobre todo en una llamada, que es cuando pasas media hora sin quitarle el
     * foco a la ventana ni una vez.
     */
    const refresh = () => {
      const store = useReportsStore.getState();
      store.fetchReports();
      if (store.selectedId) store.refreshDetail();

      const chat = useChatStore.getState();
      void chat.fetchUnread();
      // Sólo el canal que está a la vista: recargar los demás sería pedir el
      // historial entero de la organización cada vez que parpadea la red.
      //
      // Y `refrescar`, no `fetch`: éste último vacía la lista —está escrito para
      // cambiar de canal— y usarlo aquí tiraba el historial que alguien había
      // cargado subiendo, cada vez que volvía a la ventana.
      if (chat.panelOpen && chat.spaceId) void chat.refrescar();

      const dm = useDMStore.getState();
      if (dm.conversationId) void dm.refrescar();

      // Y la campana, que faltaba: sin esto un aviso emitido durante una caída
      // no se recuperaba nunca, ni volviendo a la ventana.
      const inbox = useInboxStore.getState();
      void inbox.load(inbox.orgId).catch(() => {});

      // «Mi trabajo» ya no recarga al volver a la pantalla, porque los eventos
      // la mantienen al día; durante una caída no llegó ninguno, así que aquí
      // sí. Sólo si llegó a cargarse.
      const work = useMyWorkStore.getState();
      if (work.loadedKey !== null) void work.load(work.orgId).catch(() => {});
    };

    /**
     * Did this console cause the event?
     *
     * Every console in the organization hears the same stream, so an event has
     * to name the person and not just the side — "team" is true for the one who
     * typed it and for everyone else. Without this you get told about your own
     * comment, your own drag, your own card.
     *
     * The refresh still happens either way: the screen should show what you did.
     * What stops is the announcement.
     */
    const mine = (p: Payload) =>
      Boolean(p.actorId) && p.actorId === useAuthStore.getState().session?.id;

    const parse = (raw: string): Payload => {
      try {
        return JSON.parse(raw);
      } catch {
        return {};
      }
    };

    /** One frame → toasts, notifications and refetches. Transport-agnostic. */
    const handle = (event: string, data: string) => {
      // La campana, en un solo sitio y antes del conmutador.
      //
      // Estaba repartida en tres ramas y faltaba en cinco. Ponerla aquí evita
      // además la trampa que tenía: varias ramas se cortan antes de terminar
      // —«ya estás mirando esa conversación», «no hay lista abierta»— y esos
      // cortes son razones para **no interrumpirte**, no para dejar la campana
      // sin actualizar.
      if (tocaLaCampana(event, data)) releerBandeja();
      switch (event) {
        // Un deploy avanza: lo cuenta el agente del servidor, y aquí se funde
        // con el historial y el log que haya en pantalla, y con la Actividad.
        case "deploy:status": {
          const dep = parse(data) as unknown as Deployment;
          useDeploymentsStore.getState().onStatus(dep);
          useActivityStore.getState().onDeployStatus(dep);
          break;
        }
        // Un run del CI de un repo de la org, en el estado que esté (R9).
        case "ci:run":
          useActivityStore.getState().onRun(parse(data) as unknown as WorkflowRun);
          break;
        case "deploy:log":
          useDeploymentsStore.getState().onLog(parse(data) as unknown as DeployLogEvent);
          break;
        // Un commit nuevo apuntado: la lista de qué desplegar se refresca.
        case "deploy:build":
          useDeploymentsStore.getState().onBuild(parse(data) as unknown as ImageBuild);
          break;
        // Los backups de bases (#166): el historial y el log en vivo de la
        // pestaña Backups. El aviso de un fallo ya lo escribió el servidor.
        case "backup:status":
          useBackupsStore.getState().onStatus(parse(data) as unknown as Backup);
          break;
        case "backup:log":
          useBackupsStore.getState().onLog(parse(data) as unknown as BackupLogEvent);
          break;
        case "report:new": {
          const p = parse(data);
          if (mine(p)) {
            refresh();
            break;
          }
          const desc = `${p.folio ?? ""} ${p.title ?? ""}`.trim();
          toast.info(i18next.t("common:last.newReport"), { description: desc });
          notify("report:new", "New report", desc || "A new report was filed", p.reportId);
          releerBandeja();
          refresh();
          break;
        }
        case "report:status": {
          const moved = parse(data);
          if (mine(moved)) {
            refresh();
            break;
          }
          // Folded through the same map as the board, so the toast can't name a
          // state using the spelling the rest of the UI stopped using.
          const raw = moved.status;
          // `i18next.t` y no el hook: esto no es un componente, es el
          // repartidor de eventos. Lee el idioma que esté puesto en ese
          // momento, que es lo correcto para un aviso que se emite una vez.
          const estado = raw
            ? i18next.t(STATUS_LABEL_KEYS[normalizeStatus(String(raw))])
            : "";
          // Qué cambió arriba y a qué estado abajo. Al revés —«cambió el estado
          // de un reporte» de título— el aviso ocupaba dos líneas para no decir
          // de cuál de los tres abiertos estaba hablando.
          toast.message(
            nombreDeFicha(moved) || i18next.t("common:last.reportStatusChanged"),
            {
              description: estado
                ? i18next.t("common:last.statusNow", { state: estado })
                : i18next.t("common:last.reportStatusChanged"),
            },
          );
          refresh();
          break;
        }
        case "report:comment": {
          const p = parse(data);
          // Not your own. The refresh below still runs — the thread should show
          // your comment — but nothing announces it back at you.
          if (mine(p)) {
            refresh();
            break;
          }
          // Who actually replied, rather than assuming it was the reporter: the
          // same event carries replies from the team and from a tenant's app,
          // and calling all of them "a reporter" made two thirds of them wrong.
          const who =
            p.from === "reporter"
              ? "The reporter replied"
              : p.from && p.from.startsWith("project:")
                ? "The client's app replied"
                : "Someone on the team replied";
          const cual = nombreDeFicha(p);
          toast.message(cual || who, { description: cual ? who : undefined });
          notify("report:comment", cual || "New reply", who, p.reportId);
          refresh();
          break;
        }
        case "report:attachment":
          refresh();
          break;
        // Un push cambió los .md de un repo atado a un espacio (docs as code):
        // el panel, el fichero abierto y los includes de ese repo, al día.
        case "repo-docs:changed": {
          const p = parse(data) as { spaceId?: string; repoId?: string };
          if (p.spaceId && p.repoId) useRepoDocs.getState().refreshRepo(p.spaceId, Number(p.repoId));
          break;
        }
        case "task:new":
        case "task:update":
        case "task:move":
        case "task:delete":
        case "task:comment":
        // Una PR, una rama o un commit de GitHub se enlazó o cambió de estado:
        // el chip de la tarjeta y el panel «Desarrollo» de la tarea abierta.
        case "task:git": {
          // Task board changes ride the same org-scoped stream. Refetch only when
          // the event belongs to the list currently on screen — a busy org would
          // otherwise reload the board on every unrelated card someone touches.
          const p = parse(data) as { listId?: string; taskId?: string };
          const store = useTasksStore.getState();
          // Lo borrado se quita **antes** de mirar la lista en pantalla: «My
          // work» junta tareas de todas las listas, así que un borrado en otra
          // le dejaría la fila puesta y sólo al abrirla se sabría que ya no
          // está. Es local y barato — la fila no puede seguir existiendo.
          if (event === "task:delete" && p.taskId) {
            useMyWorkStore.getState().olvidar(p.taskId);
          } else if (p.taskId) {
            // Lo demás —mover, asignar, cambiar prioridad— también le importa a
            // «My work», que junta tareas de todas las listas. Antes se quedaba
            // fuera porque el corte de abajo mira la lista en pantalla y esta
            // vista no tiene ninguna.
            useMyWorkStore.getState().refrescarSiEsNuestra(p.taskId, event === "task:new");
          }
          // Y los contadores del árbol, que no dependen de qué tablero mires:
          // mover cinco tarjetas a Hecho cambia el «12 abiertas» de esa lista
          // estés donde estés.
          store.marcarArbolViejo();
          if (!store.activeListId) return;
          if (p.listId && p.listId !== store.activeListId) return;
          store.refreshBoard();
          // refreshOpenTask, never openTask: this fires on anyone's edit to any
          // card in the list, so blanking `detail` here would unmount the open
          // drawer — and the description someone is writing in it — because a
          // colleague moved an unrelated card.
          if (store.openTaskId) store.refreshOpenTask();
          break;
        }
        // Una reacción no es un mensaje: no avisa, no suma no leídos ni deja
        // fila en la campana. Sólo se relee lo que está abierto. Tampoco se
        // descarta el eco propio: mis otras pantallas también tienen que
        // verlo, y en esta la cuenta optimista ya coincide con lo que vuelve.
        // El muro (#189): sólo traen ids; el store vuelve a pedir lo que hay en
        // pantalla, y el servidor decide qué se ve.
        case "post:new":
        case "post:updated":
        case "post:comment":
        case "post:reaction":
        case "post:deleted":
          void usePostsStore.getState().onEvent(event, parse(data) as { postId?: string });
          break;
        case "chat:reaction": {
          const p = parse(data) as Payload & { spaceId?: string };
          if (p.spaceId) void useChatStore.getState().onReaction(p.spaceId);
          break;
        }
        case "dm:reaction": {
          const p = parse(data) as Payload & { conversationId?: string };
          if (p.conversationId) void useDMStore.getState().onReaction(p.conversationId);
          break;
        }
        case "chat:message": {
          const p = parse(data) as Payload & {
            spaceId?: string;
            mentions?: string[];
            repliedTo?: string;
            spaceName?: string;
            authorName?: string;
            preview?: string;
            kind?: "user" | "system";
            edited?: boolean;
          };
          if (!p.spaceId) break;
          // Your own line, echoed back by the stream every console hears. The
          // panel already shows it — the post refetched — so there is nothing
          // to do at all here, not even a refresh.
          //
          // **Salvo que la haya puesto cac.** `actorId` de una línea del
          // sistema es quien la provocó —quien grabó—, y esa persona no ha
          // refrescado nada: tomarla por un eco suyo la dejaría sin ver que su
          // grabación ya está, que es justo a quien más le importa.
          //
          // Lo que sí se le ahorra es el anuncio, más abajo: el servidor
          // tampoco le anota el aviso en la bandeja. Refrescar es enseñarle lo
          // que acaba de pasar; anunciarlo es interrumpirle con algo que pidió.
          const own = mine(p);
          if (own && p.kind !== "system") break;
          // La última línea del canal, para su fila en la lista: con lo que
          // trae el evento, sin pedir nada.
          useChatStore.getState().noteLatest({
            spaceId: p.spaceId, authorUserId: p.actorId ?? "", authorName: p.authorName ?? "",
            kind: p.kind, body: p.preview ?? "", createdAt: new Date().toISOString(),
          });
          void useChatStore.getState().onIncoming(p.spaceId);
          // Una línea que ya estaba y cambió (el resumen de una llamada cuando
          // su grabación queda lista): se refresca, pero ya avisó al ponerse.
          if (p.edited) break;
          // Only announce what you aren't already looking at. onIncoming has the
          // same condition; it is repeated rather than returned because the two
          // decisions are different — one updates a badge, one interrupts you.
          // El nombre lo manda el servidor; el árbol local es sólo el respaldo.
          //
          // Antes era al revés y por eso los avisos decían «a channel»: el
          // árbol de espacios sólo está cargado si has abierto esa pantalla, y
          // quien recibe un mensaje con el tablero delante no lo tiene.
          const space = useTasksStore.getState().tree.find((s) => s.id === p.spaceId);
          const nombre = p.spaceName || space?.name;
          const where = nombre ? `#${nombre}` : "a channel";
          // «Quién: qué», que es como se lee un chat.
          // El servidor ya manda `authorName` vacío en una línea del sistema
          // —ahí no hay nadie firmando—, así que esto queda en el adelanto solo
          // sin necesitar una rama propia.
          const linea =
            p.authorName && p.preview
              ? `${p.authorName}: ${p.preview}`
              : p.preview || (p.authorName ? i18next.t("notifications:wrote", { who: p.authorName }) : "New message in the channel");

          // Being named is different from a message arriving: it is addressed
          // to you, so it interrupts even while you are looking at the channel
          // — the one case where the "you can already see it" rule is wrong.
          const me = useAuthStore.getState().session?.id;
          if (me && p.mentions?.includes(me)) {
            toast.message(i18next.t("common:last.mentionedIn", { where }));
            notify("chat:mention", `Mentioned in ${where}`, linea);
            break;
          }
          // Contestarte es hablarte a ti, igual que nombrarte: interrumpe aunque
          // estés mirando el canal. La misma clase de aviso que la mención.
          if (me && p.repliedTo === me && !own) {
            toast.message(i18next.t("common:last.repliedIn", { where }));
            notify("chat:mention", i18next.t("common:last.repliedIn", { where }), linea);
            break;
          }

          const chat = useChatStore.getState();
          if (own || (chat.panelOpen && chat.spaceId === p.spaceId)) break;
          toast.message(i18next.t("common:last.newMessageIn", { where }));
          notify("chat:message", where, linea);
          break;
        }
        /**
         * Te han metido en una organización, o te han sacado.
         *
         * Dirigido por el servidor a **la persona**, que es la única forma de
         * que llegue: el hub reparte por organización y quien acaba de entrar
         * todavía no la está escuchando. Ése era exactamente el fallo.
         *
         * Lo que hay que hacer al oírlo está en `adoptarMembresia`, con nombre
         * propio: el orden es la regla y ahí se puede comprobar.
         */
        case "org:membership": {
          const p = parse(data) as Payload & {
            orgId?: string;
            orgName?: string;
            joined?: boolean;
          };
          void adoptarMembresia();
          // El nombre lo manda el servidor porque quien lo recibe no puede
          // consultarlo: al entrar todavía no tiene permiso, y al salir ya no.
          const donde = p.orgName || i18next.t("common:misc.organization");
          toast.info(
            p.joined
              ? i18next.t("org:membership.added", { org: donde })
              : i18next.t("org:membership.removed", { org: donde }),
          );
          break;
        }
        /**
         * Te han cambiado el papel en una organización.
         *
         * Va aparte de `org:membership`: aquél se lee como «te han añadido».
         * Lo que se hace es lo mismo —renovar el token, que lleva el papel, y
         * releer las organizaciones— y por eso comparte `adoptarMembresia`.
         */
        case "org:role": {
          const p = parse(data) as Payload & { orgName?: string; role?: string };
          void adoptarMembresia();
          toast.info(
            i18next.t("org:membership.roleChanged", {
              org: p.orgName || i18next.t("common:misc.organization"),
              role: p.role ?? "",
            }),
          );
          break;
        }
        // Un mensaje en el chat de una llamada. Sin texto: si es la llamada en
        // la que estás, se vuelve a pedir el chat; si no, nada.
        case "call:message": {
          const c = parse(data) as { sessionId?: string } | null;
          if (c?.sessionId) void useCallChat.getState().onIncoming(c.sessionId);
          break;
        }
        // El otro leyó la conversación: lo tuyo pasa a leído (las palomitas).
        case "dm:read": {
          const r = parse(data) as { conversationId?: string; at?: string } | null;
          if (r?.conversationId && r.at) useDMStore.getState().onRead(r.conversationId, r.at);
          break;
        }
        case "dm:message": {
          // Addressed by the server to one person, so arriving at all means it
          // is yours — the hub does the filtering that `mine()` does for the
          // org-wide streams. The actor check stays anyway: you are told about
          // your own message on no channel.
          const p = parse(data) as Payload & {
            conversationId?: string;
            authorName?: string;
            viaAgent?: boolean;
          };
          if (!p.conversationId) break;
          // Lo que un agente escribió con tu token no tiene copia optimista en
          // esta consola: se refresca, sin aviso ni campana por tus propias palabras.
          if (mine(p)) {
            if (p.viaAgent) void useDMStore.getState().onIncoming(p.conversationId);
            break;
          }
          void useDMStore.getState().onIncoming(p.conversationId);

          const dm = useDMStore.getState();
          if (dm.conversationId === p.conversationId) break;
          // El nombre lo manda el servidor; la lista local es sólo el respaldo.
          //
          // Antes era al revés, y `conversations` sólo está cargada si has
          // abierto la sección de directos. Quien recibe un directo con el
          // tablero delante no la tiene, y el aviso decía «Direct message» —
          // indistinguible de cualquier otro.
          const matched = dm.conversations.find((c) => c.conversationId === p.conversationId);
          const who = p.authorName || (matched ? nombreDe(matched) : undefined);
          toast.message(who ? `${who} wrote to you` : "New direct message");
          // Sin cuerpo: el texto de un directo no sale de la conversación, ni
          // aquí ni en la fila de la bandeja. Con el nombre en el título basta
          // para saber a dónde ir, que es para lo que sirve un aviso.
          notify("dm:message", who ? `${who} wrote to you` : "New direct message", "");
          break;
        }
        // ── El timbre de la voz ─────────────────────────────────────────
        //
        // Dirigidos a una persona por el servidor, igual que un directo: que
        // lleguen ya significa que son tuyos. Y no pasan por `notify` con un
        // texto cualquiera — la llamada tiene tarjeta propia, y la notificación
        // del sistema es sólo para cuando la ventana no está delante.
        // La llamada de un canal se mudó a una reunión con gente de fuera.
        // Llega a toda la organización; se muda sólo quien está en esa
        // llamada, y no quien la mudó, que ya va de camino.
        case "voice.moved": {
          const m = parse(data) as { spaceId?: string; inviteId?: string; title?: string; actorId?: string } | null;
          if (!m?.spaceId || !m.inviteId) break;
          if (m.actorId && m.actorId === useAuthStore.getState().session?.id) break;
          void useVoice.getState().seguirMudanza(m.spaceId, m.inviteId, m.title ?? "");
          break;
        }
        case "voice.ring": {
          const t = parse(data) as unknown as TimbreEntrante | null;
          if (!t?.ringId) break;
          useVoice.getState().alTimbrar(t);
          notify("voice.ring", `${t.from.name} is calling`, t.inviteId ? (t.title ?? "") : `Voice call in #${t.spaceName}`);
          break;
        }
        // La reunión periódica: tarjeta propia con su timbre, como una llamada,
        // y fila en la campana —a diferencia de la llamada— porque el aviso
        // caduca solo y no deja rastro de otra forma.
        // El vigilante: un dispositivo dejó de latir, volvió, o su estado
        // incumple (o dejó de incumplir) una regla de error. El backend ya
        // escribió la fila; esto es el aviso del sistema, con el título en el
        // idioma de quien lo lee. Respeta el interruptor de la campana: el
        // servidor no escribe la fila si está apagado, y aquí no se avisa.
        case "telemetry:alert": {
          const a = parse(data) as unknown as TelemetryAlert | null;
          const titulo = a ? TELEMETRY_TITLE[a.key] : undefined;
          if (!a || !titulo || useInboxStore.getState().prefs?.telemetryQuiet) break;
          notify("telemetry:alert", i18next.t(titulo, { device: a.device }), [a.project, a.body].filter(Boolean).join(" · "));
          break;
        }
        // Un agente que trabaja con tu token te pide mirar algo (#153). Sólo
        // llega a ti: el servidor lo dirige a una persona.
        case "agent:notice": {
          const a = parse(data) as { title?: string; body?: string } | null;
          // Se calla con lo mismo que el servidor para la fila: es trabajo
          // que te llega (`WorkQuiet`).
          if (!a?.title || useInboxStore.getState().prefs?.workQuiet) break;
          notify("agent:notice", a.title, a.body ?? "");
          break;
        }
        // Los pedidos de los agentes (command-and-control-504): la bandeja y su
        // contador se repintan solos.
        case "request:created":
        case "request:updated":
        case "request:answered":
        case "request:withdrawn":
          useAgentRequestsStore.getState().onChange();
          break;
        // Un agente pide que la persona mire un pedido ya: la ventana al
        // frente y «Por atender» con él abierto. El «lo abrí» lo manda la
        // pantalla al enseñarlo (`usePendingRequestOpen`).
        case "request:open": {
          const o = parse(data) as { code?: string; nonce?: string } | null;
          if (!o?.code || !o.nonce) break;
          useAgentRequestsStore.getState().askToOpen(o.code, o.nonce);
          void bringToFront();
          break;
        }
        case "meeting:reminder": {
          const t = parse(data) as unknown as ReunionEntrante | null;
          if (!t?.meetingId) break;
          useMeetingsStore.getState().alSonar(t);
          notify(
            "meeting:reminder",
            t.title,
            t.spaceName ? `Starting now in #${t.spaceName}` : "Starting now",
          );
          break;
        }
        /**
         * El estado de una grabación cambió: empezó, paró, o ya está montada.
         *
         * **No enciende el chip REC** — de eso se encarga el metadata de la
         * sala, que llega por el motor de voz y también a quien entra tarde.
         * Esto es para las pantallas que **no** están en la llamada: la lista
         * de grabaciones del canal pasa de «procesando…» a reproducible sola,
         * sin que nadie recargue.
         */
        case "call:status": {
          const c = parse(data) as unknown as {
            spaceId?: string;
            inviteId?: string | null;
            recording?: Recording | null;
          } | null;
          if (!c?.spaceId) break;
          // Una reunión con invitados se graba aparte del canal del que
          // cuelga: su política va por su sala, y la fila se lista en el canal.
          if (c.inviteId) useRecordings.getState().onStatus(meetScope(c.inviteId), c.recording ?? null, c.spaceId);
          else useRecordings.getState().onStatus(c.spaceId, c.recording ?? null);
          break;
        }
        // La sala de espera de una reunión: alguien pide entrar, u otro
        // miembro ya decidió. Se avisa a quien está en esa reunión y a quien
        // la abrió; al resto de la organización no le concierne.
        case "call:knock": {
          const k = parse(data) as unknown as CallKnock | null;
          if (!k?.inviteId) break;
          useCalls.getState().onKnock(k);
          const v = useVoice.getState();
          const aqui = v.meetId === k.inviteId && v.estado !== "fuera";
          const mia = k.createdBy === useAuthStore.getState().session?.id;
          if (k.status === "waiting" && (aqui || mia)) {
            notify("call:knock", i18next.t("calls:knockTitle", { name: k.guest.name }), k.title);
          }
          break;
        }
        case "voice.ring.cancel": {
          const c = parse(data) as unknown as { from?: string } | null;
          if (!c?.from) break;
          useVoice.getState().alColgarTimbre(c.from);
          break;
        }
        case "voice.ring.answered": {
          const a = parse(data) as unknown as { spaceId?: string; inviteId?: string } | null;
          if (!a) break;
          useVoice.getState().onRingAnsweredElsewhere(a);
          break;
        }
        case "voice.ring.declined": {
          const d = parse(data) as unknown as { spaceId?: string; inviteId?: string; from?: string } | null;
          if (!d) break;
          useVoice.getState().onRingDeclinedElsewhere(d);
          break;
        }
        default:
          break; // `ping` and anything new: proof of life, nothing to do
      }
    };

    // ── Rust-owned stream ────────────────────────────────────────────────────
    if (inTauri) {
      const unlisten: Array<() => void> = [];
      const volvio = vigilanteDeReconexion();
      void (async () => {
        const [{ invoke }, { listen }] = await Promise.all([
          import("@tauri-apps/api/core"),
          import("@tauri-apps/api/event"),
        ]);
        if (stopped) return;

        unlisten.push(
          await listen<{ event: string; data: string }>("sse://message", (e) =>
            handle(e.payload.event, e.payload.data),
          ),
        );
        unlisten.push(
          await listen<{ state: string; detail?: string }>("sse://status", (e) => {
            const s = e.payload.state;
            useConnectionStore
              .getState()
              .setStream(s === "open" ? "open" : s === "connecting" ? "connecting" : "down");

            // Rust reconecta solo, y eso bastaba para que el stream volviera
            // a estar vivo — pero lo emitido mientras estaba muerto no se
            // reenvía. Sin esto la reconexión era silenciosa y perfecta salvo
            // por el detalle de que faltaban mensajes.
            if (volvio(s === "open" ? "open" : s === "connecting" ? "connecting" : "down")) {
              refresh();
            }

            // Rust stops retrying on an auth failure — retrying with the same
            // token would just fail again. Getting a fresh one is the UI's job,
            // and swapping it in the store re-runs this effect with the new
            // token, which reconnects.
            if (s === "down" && /401|403/.test(e.payload.detail ?? "")) {
              void refreshAccessToken();
            }
          }),
        );

        // The token goes to Rust, which sends it as an Authorization header.
        await invoke("sse_connect", { url: apiUrl("/api/v1/events"), token });
      })();

      // Coming back after the app sat idle is when the user expects fresh data;
      // the stream's own health is Rust's problem now.
      const onVisible = () => {
        if (!document.hidden && !stopped) refresh();
      };
      document.addEventListener("visibilitychange", onVisible);
      window.addEventListener("focus", onVisible);

      return () => {
        stopped = true;
        useConnectionStore.getState().setStream("idle");
        document.removeEventListener("visibilitychange", onVisible);
        window.removeEventListener("focus", onVisible);
        for (const off of unlisten) off();
        void import("@tauri-apps/api/core").then(({ invoke }) => invoke("sse_disconnect"));
      };
    }

    // ── Browser fallback ─────────────────────────────────────────────────────
    let es: EventSource | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let watchdog: ReturnType<typeof setInterval> | null = null;
    let lastSeenAt = Date.now();
    let attempts = 0;
    const volvio = vigilanteDeReconexion();

    const connect = async () => {
      if (stopped) return;
      if (!useAuthStore.getState().accessToken) return;
      // Un pase del stream, nuevo en cada conexión: el token de acceso ya no
      // viaja en la URL (ver lib/url-ticket.ts). Si no se puede pedir, se
      // reintenta como cualquier otro corte.
      let ticket: string;
      try {
        ticket = await urlTicket("events");
      } catch {
        if (!stopped) scheduleRetry();
        return;
      }
      if (stopped) return;

      es = new EventSource(apiUrl(`/api/v1/events?token=${encodeURIComponent(ticket)}`));
      lastSeenAt = Date.now();
      es.onopen = () => {
        attempts = 0;
        lastSeenAt = Date.now();
        useConnectionStore.getState().setStream("open");
        if (volvio("open")) refresh();
      };

      const seen = () => {
        lastSeenAt = Date.now();
      };
      es.onmessage = seen;
      for (const kind of [
        "ping",
        "report:new",
        "report:status",
        "report:comment",
        "report:attachment",
        "task:new",
        "task:update",
        "task:move",
        "task:delete",
        "task:comment",
        "task:git",
        "repo-docs:changed",
        "meeting:reminder",
        // Faltaban (docs/notifications.md §4.2): en el escritorio da igual,
        // porque Rust reenvía cada trama, pero en un navegador se perdían.
        "chat:message",
        "dm:message",
        "dm:read",
        "call:message",
        "chat:reaction",
        "dm:reaction",
        "org:membership",
        "org:role",
        "call:status",
        // Faltaban también: en la web no sonaba ningún timbre. Daba igual
        // mientras la web no tenía voz (W3).
        "voice.ring",
        "voice.ring.cancel",
        "voice.ring.answered",
        "voice.ring.declined",
        "voice.moved",
        "call:knock",
        "deploy:status",
        "deploy:log",
        "deploy:build",
        "post:new",
        "post:updated",
        "post:comment",
        "post:reaction",
        "post:deleted",
        "ci:run",
        "telemetry:alert",
        "agent:notice",
        "backup:status",
        "backup:log",
        "request:created",
        "request:updated",
        "request:answered",
        "request:withdrawn",
        "request:open",
      ]) {
        es.addEventListener(kind, (e) => {
          seen();
          handle(kind, (e as MessageEvent).data ?? "");
        });
      }

      es.onerror = () => {
        useConnectionStore.getState().setStream("down");
        volvio("down");
        es?.close();
        es = null;
        if (stopped) return;
        scheduleRetry();
      };
    };

    function scheduleRetry() {
      const delay = Math.min(MAX_BACKOFF_MS, 1000 * 2 ** attempts);
      attempts += 1;
      timer = setTimeout(() => void connect(), delay);
    }

    const reconnect = () => {
      useConnectionStore.getState().setStream("connecting");
      es?.close();
      es = null;
      if (stopped) return;
      attempts = 0;
      void connect();
    };

    void connect();

    watchdog = setInterval(() => {
      if (stopped || !es) return;
      if (Date.now() - lastSeenAt > PING_TIMEOUT_MS) reconnect();
    }, WATCHDOG_TICK_MS);

    const onVisible = () => {
      if (document.hidden || stopped) return;
      if (Date.now() - lastSeenAt > PING_TIMEOUT_MS) reconnect();
      refresh();
    };
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("focus", onVisible);

    return () => {
      stopped = true;
      useConnectionStore.getState().setStream("idle");
      if (timer) clearTimeout(timer);
      if (watchdog) clearInterval(watchdog);
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("focus", onVisible);
      es?.close();
    };
  }, [token]);
}
