/* tslint:disable */
/* eslint-disable */
/**
 * The `ReadableStreamType` enum.
 *
 * *This API requires the following crate features to be activated: `ReadableStreamType`*
 */

export type ReadableStreamType = "bytes";

/** What the browser does for a call. Going in is with the microphone closed: the core opens it. */
export interface CallEngine {
    /** Answers one's identity in the room; fails with an `Error` whose message is the code. */
    join(url: string, token: string, noise: boolean): Promise<string>;
    leave(): Promise<void>;
    setMic(on: boolean): void;
    setDeaf(on: boolean): void;
    setNoiseSuppression(on: boolean): void;
    setCamera(on: boolean): void;
    shareScreen(): void;
    stopShare(): void;
}


/**
 * A dónde lleva pulsar el aviso.
 */
export interface NoticeTarget {
    conversation: Conversation;
    /**
     * La organización de esa conversación, si se sabe: el aviso puede ser de
     * otra que la que se mira.
     */
    orgId: string | null;
    /**
     * El mensaje del que avisa, si se sabe: al llegar a la conversación se
     * lleva la vista a él.
     */
    messageId?: string | null;
}

/**
 * A failure with its `code`, which is what a screen can tell apart.
 */
export interface LibraryError {
    code: string;
    status: number;
    message: string;
}

/**
 * A notice to show, already written in each language the page has.
 */
export interface AnnouncementView {
    announcement: Announcement;
    en: AnnouncementText;
    es: AnnouncementText;
}

/**
 * A qué ha acotado el árbol esta vista, si a algo.
 */
export interface WorkScope {
    kind: ScopeKind;
    id: string;
    name: string;
    /**
     * De qué organización es esta lista, carpeta o espacio. Viaja con el filtro
     * porque la pregunta al cargar es «¿lo que hay puesto es de aquí?», y
     * sin sello un ámbito no se tiraría nunca al cambiar de organización.
     */
    orgId: string | null;
}

/**
 * A save that lost to another device: the text went to a page of its own.
 */
export interface LibraryNoteConflict {
    noteId: string;
    conflictId: string;
    conflictTitle: string;
}

/**
 * Algo salió mal. `code` es la etiqueta (`voice-no-mic`); `message`, lo que
 * llegó, para cuando la etiqueta no está en el catálogo.
 */
export interface VoiceError {
    code: string;
    message: string;
    /**
     * De qué canal es: el botón de entrar de cada canal enseña lo suyo y
     * calla lo ajeno.
     */
    space_id: string | null;
}

/**
 * Alguien acaba de llamar a la puerta de una reunión que te toca (estás en
 * ella o la creaste). Quien pinta da un aviso del sistema por cada `guest.id`.
 * Van en una lista (`VoiceState.knocks`) y no en un solo hueco: dos
 * llegadas antes de un pintado darían un solo aviso.
 */
export interface GuestKnock {
    invite_id: string;
    title: string;
    guest: WaitingGuest;
}

/**
 * Alguien de fuera que espera (`domain.WaitingGuest`).
 */
export interface WaitingGuest {
    id?: string;
    name?: string;
    createdAt?: string;
}

/**
 * Alguien dentro de una llamada.
 */
export interface CallOccupant {
    identity: string;
    name?: string;
}

/**
 * Alguien en una sala.
 */
export interface VoicePeer {
    identity?: string;
    name?: string;
}

/**
 * Alguien se adelantó: la grabación ya había empezado cuando se pulsó.
 * `by` es la identidad de quien la empezó; vacía si no se sabe.
 */
export interface RecordingNote {
    by: string;
}

/**
 * Cuántos hay de una conversación en **toda** la bandeja.
 */
export interface GroupTally {
    key?: string;
    label?: string;
    total?: number;
    unread?: number;
}

/**
 * Cómo fue el fichado de una tarjeta.
 */
export type Filed = "No" | "Filing" | "Done" | "Failed";

/**
 * Cómo va algo que publicas tú (tu cámara, tu pantalla).
 *
 * **Encender no es optimista** (como en Tauri): abrir una cámara o pedir una
 * pantalla tarda y falla de verdad (ocupada, sin permiso, el diálogo sin
 * contestar), y un botón encendido que no publica nada es mentir. Así que
 * pulsar pasa a `Starting`, y sólo el motor lo pasa a `On`. Apagar sí es
 * inmediato: el motor no puede fallar en soltar algo que ya tiene.
 */
export type Publishing = "Off" | "Starting" | "On";

/**
 * De quién se miran.
 */
export type RequestScope = "mine" | "team";

/**
 * De qué es un vídeo: la cámara de alguien o la pantalla que comparte.
 */
export type VideoSource = "Camera" | "Screen";

/**
 * De qué tarea depende otra. Espejo de `domain.TaskBlocker`.
 */
export interface TaskBlocker {
    id: string;
    ref?: string;
    title: string;
    status?: string;
    /**
     * Si sigue abierta: mientras lo esté, la que depende de ella espera.
     */
    open?: boolean;
}

/**
 * Dónde cae un nodo soltado sobre otro: antes, después (hermanos) o dentro
 * (sólo una carpeta). Son las tres zonas de `Reorderable` en
 * `SpacesNavigator.tsx`.
 */
export type DropWhere = "before" | "after" | "inside";

/**
 * Each piece of it, whole, every time it changes.
 */
export type CommsEvent = { piece: "lists"; state: CommsView } | { piece: "thread"; state: ThreadState } | { piece: "inbox"; state: InboxState } | { piece: "wall"; state: WallState } | { piece: "requests"; state: RequestsView } | { piece: "announce"; state: AnnouncementView };

/**
 * El chat de la sala abierta.
 */
export interface CallChat {
    messages: CallMessage[];
    /**
     * Mensajes de otros desde la última vez que se miró el panel.
     */
    unread: number;
    /**
     * El panel está abierto: lo que llega se ve, no se cuenta.
     */
    open: boolean;
    /**
     * Ya se pidió una vez: la primera carga es el historial, no novedades.
     */
    loaded: boolean;
}

/**
 * El muro, como lo pinta una pantalla.
 */
export interface WallState {
    posts: WallPost[];
    nextCursor: string | null;
    /**
     * `false` mientras la primera página no ha llegado.
     */
    loaded: boolean;
    loading: boolean;
    /**
     * La última carga falló: lo que hubiera se queda.
     */
    failed: boolean;
    /**
     * La publicación abierta, con sus comentarios.
     */
    open: WallPost | null;
    /**
     * Hay algo publicado desde la última vez que se abrió el muro: el punto
     * de «nuevo» de su fila.
     */
    hasNew: boolean;
}

/**
 * Empieza una reunión de la agenda (`meeting:reminder`, `domain.MeetingRing`):
 * la tarjeta de «Empieza ahora», que se va sola al caducar.
 */
export interface MeetingStart {
    meetingId?: string;
    title?: string;
    /**
     * Puede sonar estando en otra organización.
     */
    orgId?: string;
    /**
     * Sin sala no hay a dónde llevar a nadie: la tarjeta sólo se descarta.
     */
    spaceId?: string;
    spaceName?: string;
    wallTime?: string;
    timezone?: string;
    firesAt?: string;
    expiresAt?: string;
}

/**
 * En qué está la conexión con el servidor.
 */
export type Connection = "idle" | "connecting" | "open" | "down";

/**
 * En qué punto está la llamada.
 */
export type VoicePhase = "Out" | "Joining" | "In";

/**
 * Espejo de `domain.CommentAuthor`.
 */
export interface CommentAuthor {
    kind: string;
    name?: string;
    userId?: string;
    projectId?: string;
    projectName?: string;
    externalId?: string;
}

/**
 * Espejo de `domain.GitSummary`.
 */
export interface GitSummary {
    branches?: number;
    prs?: number;
    commits?: number;
    prBadge?: string;
}

/**
 * Espejo de `domain.ItemAttachment`.
 */
export interface TaskAttachment {
    id: string;
    createdAt?: string;
    updatedAt?: string;
    itemId?: string;
    /**
     * Sin esto es de la tarea; con esto, del comentario donde se puso.
     */
    commentId?: string;
    /**
     * Relativa al servidor (`/api/v1/tasks/…/raw`), y pide sesión.
     */
    url?: string;
    fileName?: string;
    contentType?: string;
    bytes?: number;
    uploadedBy?: string;
}

/**
 * Espejo de `domain.ReleaseRef`.
 */
export interface ReleaseRef {
    tag: string;
    at?: string;
    url?: string;
}

/**
 * Espejo de `domain.TaskCommentResponse`.
 */
export interface TaskComment {
    id: string;
    author?: CommentAuthor;
    authorUserId?: string;
    authorName?: string;
    /**
     * `internal` o `public`: quién lo lee.
     */
    visibility?: string;
    /**
     * `system` son las líneas que escribió el servidor («status: x → y»).
     */
    kind?: string;
    /**
     * De dónde vino una línea de sistema escrita desde fuera (`gh`, `deploy`).
     */
    source?: string;
    /**
     * `mcp` si lo escribió un agente con el token de `author_name`: esas
     * notas van aparte del hilo (command-and-control-359).
     */
    via?: string;
    /**
     * Con `via: mcp`, el agente de quién y cuál.
     */
    agent?: AgentSignature;
    body?: string;
    /**
     * Con algo dentro, este comentario es el que se registró como decisión.
     */
    decisionId?: string;
    attachments?: TaskAttachment[];
    createdAt: string;
    updatedAt?: string;
}

/**
 * Espejo de `domain.TaskGitLinks`.
 */
export interface TaskGitLinks {
    summary?: GitSummary;
    branches?: TaskGitLink[];
    prs?: TaskGitLink[];
    commits?: TaskGitLink[];
}

/**
 * Espejo de `domain.TaskTag`.
 */
export interface TaskTag {
    id: string;
    createdAt?: string;
    updatedAt?: string;
    orgId?: string;
    name: string;
    color?: string;
}

/**
 * Everything that can be asked for.
 *
 * `turn` goes with what changes what is being looked at. The screen shows
 * that at once and numbers it; the state says which number it already counts
 * with, so that one told from before does not take the screen back.
 */
export type LibraryAsk = { ask: "loadNotes" } | { ask: "openNote"; id: string; turn: number } | { ask: "closeNote"; turn: number } | { ask: "createNote"; parentId: string | null; title: string } | { ask: "renameNote"; id: string; title: string } | { ask: "toggleNoteFavorite"; id: string } | { ask: "saveNote"; id: string; body: string; from: string | null; turn: number } | { ask: "drainNotes" } | { ask: "dismissNoteConflict" } | { ask: "deleteNote"; id: string } | { ask: "loadNoteTrash" } | { ask: "restoreNote"; id: string } | { ask: "purgeNote"; id: string } | { ask: "emptyNoteTrash" } | { ask: "dropNote"; id: string; target: string; at: LibraryDrop } | { ask: "stepNote"; id: string; up: boolean } | { ask: "findNotes"; query: string } | { ask: "adoptNotes"; record: unknown } | { ask: "loadDocMarks"; orgId: string } | { ask: "openDoc"; owner: LibraryOwner; turn: number } | { ask: "closeDoc"; turn: number } | { ask: "patchDoc"; owner: LibraryOwner; fields: unknown } | { ask: "saveDocTab"; owner: LibraryOwner; tab: string; body: string; baseHash: string | null } | { ask: "appendToDocTab"; owner: LibraryOwner; tab: string; text: string } | { ask: "addDecision"; owner: LibraryOwner; decision: unknown } | { ask: "linkDecision"; decisionId: string; taskIds: string[]; sectionIds: string[] } | { ask: "unlinkDecision"; decisionId: string; linkId: string } | { ask: "docTabVersions"; owner: LibraryOwner; tab: string } | { ask: "restoreDocTab"; owner: LibraryOwner; versionId: string } | { ask: "findDocSections"; orgId: string; query: string } | { ask: "findDocs"; orgId: string | null; query: string } | { ask: "findDocPages"; orgId: string; query: string } | { ask: "loadPages"; owner: LibraryOwner } | { ask: "peekPages"; owner: LibraryOwner } | { ask: "enterPages"; owner: LibraryOwner; turn: number } | { ask: "leavePages"; turn: number } | { ask: "openPage"; owner: LibraryOwner; pageId: string; turn: number } | { ask: "closePage"; turn: number } | { ask: "createPage"; owner: LibraryOwner; parentId: string | null; title: string } | { ask: "savePage"; owner: LibraryOwner; pageId: string; title: string | null; body: string | null; baseHash: string | null } | { ask: "movePage"; owner: LibraryOwner; pageId: string; to: LibraryMove } | { ask: "dropPage"; owner: LibraryOwner; pageId: string; target: string; at: LibraryDrop } | { ask: "trashPage"; owner: LibraryOwner; pageId: string } | { ask: "loadPageTrash"; owner: LibraryOwner } | { ask: "restorePage"; owner: LibraryOwner; pageId: string } | { ask: "pageVersions"; owner: LibraryOwner; pageId: string } | { ask: "restorePageVersion"; owner: LibraryOwner; pageId: string; versionId: string } | { ask: "loadRepoDocs"; spaceId: string; force: boolean } | { ask: "openRepoDoc"; id: string; turn: number } | { ask: "closeRepoDoc"; turn: number } | { ask: "findRepoDoc"; orgId: string | null; url: string } | { ask: "forgetRepoLinks" } | { ask: "repoDocsChanged"; spaceId: string; repoId: number };

/**
 * Everything the page can ask for.
 */
export type CommsAction = { do: "paint" } | { do: "followOrg"; orgId: string | null } | { do: "catchUp"; afterCut: boolean } | { do: "heard"; event: string; data: string } | { do: "look"; at: CommsPlace } | { do: "olderMessages" } | { do: "openDirect"; orgId: string; userId: string } | { do: "reloadDirects" } | { do: "sendMessage"; conversation: Conversation; body: string; replyToId: string | null } | { do: "editMessage"; conversation: Conversation; messageId: string; body: string } | { do: "withdrawMessage"; conversation: Conversation; messageId: string } | { do: "react"; conversation: Conversation; messageId: string; emoji: string; on: boolean } | { do: "setFollowing"; spaceId: string; on: boolean } | { do: "openTab"; tab: PageTab; spaceId: string; query: string } | { do: "moreOfTab"; tab: PageTab } | { do: "markRead"; ids: string[] } | { do: "markGroupRead"; key: string } | { do: "markAllRead" } | { do: "loadPrefs" } | { do: "savePrefs"; prefs: NotificationPrefs } | { do: "loadWall" } | { do: "moreWall" } | { do: "openWall" } | { do: "openPost"; id: string } | { do: "closePost" } | { do: "createPost"; post: NewPost } | { do: "updatePost"; id: string; title: string; body: string; audience: PostAudience } | { do: "removePost"; id: string } | { do: "publishPost"; id: string } | { do: "pinPost"; id: string; pinned: boolean } | { do: "reactPost"; id: string; emoji: string; on: boolean } | { do: "commentPost"; id: string; body: string } | { do: "removeComment"; postId: string; commentId: string } | { do: "reactComment"; postId: string; commentId: string; emoji: string; on: boolean } | { do: "loadRequests"; highlight: string | null } | { do: "setRequestScope"; scope: RequestScope } | { do: "countRequests" } | { do: "answerRequest"; code: string; draft: AnswerDraft } | { do: "placeOfRequest"; code: string } | { do: "requestShown"; code: string; nonce: string };

/**
 * La bandeja de la organización que se mira.
 */
export interface InboxState {
    /**
     * De qué organización es lo de abajo.
     */
    orgId: string | null;
    /**
     * `false` mientras no ha llegado nada.
     */
    loaded: boolean;
    /**
     * La primera lectura de esta organización falló y sigue sin haber nada
     * que enseñar. Una relectura que falla con la bandeja ya llegada no lo
     * pone: se queda lo que había.
     */
    failed: boolean;
    feed: InboxFeed;
}

/**
 * La conversación que se tiene delante, tal como se pinta.
 */
export interface ThreadState {
    /**
     * De qué conversación es todo lo de abajo. `None` si no hay ninguna.
     */
    conversation: Conversation | null;
    /**
     * Del más viejo al más nuevo: el orden en que se leen.
     */
    messages: ThreadMessage[];
    /**
     * Se está trayendo la primera página.
     */
    loading: boolean;
    /**
     * Se está trayendo una página de antes.
     */
    loadingOlder: boolean;
    /**
     * Queda historia por encima de lo cargado.
     */
    hasMore: boolean;
    /**
     * La conversación no se pudo leer: se dice, y no se marca leída.
     */
    failed: boolean;
    /**
     * La página de antes no se pudo traer.
     */
    olderFailed: boolean;
    /**
     * Cuántas veces ha llegado algo nuevo por el final desde que se abrió.
     * Quien pinta lo compara con el anterior para saber si avisar de
     * «mensajes nuevos»; un mensaje retirado o editado no lo mueve.
     */
    arrivals: number;
    /**
     * En un directo, hasta dónde leyó el otro.
     */
    otherReadAt: string | null;
    /**
     * Quien mira puede escribir aquí. En un canal, no quien sólo mira la
     * organización (`viewer`); en un directo, siempre.
     */
    canWrite: boolean;
    /**
     * Se puede nombrar a alguien con `@`: en un canal, que es donde el
     * servidor avisa a quien se nombra. En un directo sólo hay dos.
     */
    mentionsAllowed: boolean;
    /**
     * Lo escrito en esta conversación está de camino al servidor.
     */
    sending: boolean;
    /**
     * El mensaje al que un aviso pulsado pidió llevar esta conversación,
     * ya con la lectura que lo trae puesta. Viaja con los mensajes para que
     * quien pinta nunca lo vea antes que ellos; lo suelta con
     * `Notices::clear_focus`.
     */
    focus: string | null;
    /**
     * El primer mensaje que quien mira no había leído al abrir la conversación.
     * Se fija al llegar la primera página y no se mueve con lo que llegue
     * después: encima de él va la raya «Nuevos».
     */
    firstUnread: string | null;
    /**
     * It is a private group: nobody in particular has read what one wrote.
     */
    group?: boolean;
}

/**
 * La identidad del token que escribió una línea (`domain.MessageAgent`).
 * Se copia al escribir: renombrar el token no repinta lo viejo.
 */
export interface MessageAgent {
    name: string;
}

/**
 * La marca «no debió llegarme» de un pedido.
 */
export interface RequestMisrouted {
    reason?: string;
    note?: string;
    at?: string;
}

/**
 * La reunión a la que se mudó una llamada.
 */
export interface MovedCall {
    inviteId?: string;
    title?: string;
}

/**
 * La tarea de la que cuelga.
 */
export interface RequestTask {
    id?: string;
    ref?: string;
    title?: string;
    priority?: string;
    status?: string;
}

/**
 * La tarea en sí. Espejo de `domain.Item`.
 */
export interface Task {
    id: string;
    createdAt: string;
    updatedAt: string;
    orgId?: string;
    listId: string;
    spaceId?: string;
    /**
     * Con algo dentro, la tarea vive en el canal de un cliente.
     */
    projectId?: string;
    seq: number;
    title: string;
    description?: string;
    /**
     * El estado crudo: `pending`, `in_progress`, `resolved`, `closed`.
     */
    status: string;
    category?: string;
    /**
     * Con el nombre de la API: la media es `normal`. El core la normaliza al
     * leer (`canonical_priority`), venga como venga.
     */
    priority?: string;
    area?: string;
    origin?: string;
    url?: string;
    userAgent?: string;
    viewport?: string;
    telemetryPurgeAt?: string;
    reporterName?: string;
    reporterEmail?: string;
    reporterId?: string;
    assigneeUserId?: string;
    /**
     * `internal` o `public`: si el cliente del canal la ve.
     */
    visibility?: string;
    parentId?: string;
    startAt?: string;
    /**
     * Una fecha guardada como instante. **No se lee**: está `due_day`.
     */
    dueAt?: string;
    /**
     * El día del vencimiento, `YYYY-MM-DD`. Lo pone el core; el servidor no
     * lo manda.
     */
    dueDay?: string;
    resolvedAt?: string;
    /**
     * El «dónde quedó» de la última sesión que la tocó.
     */
    handoff?: string;
    handoffAt?: string;
    handoffById?: string;
    /**
     * Cuánto puede hacer un agente solo: `manual`, `approve` o `auto`
     * (command-and-control-501). El servidor la manda siempre.
     */
    autonomy?: string;
    /**
     * La meta de la que es pieza, si lo es (command-and-control-606).
     */
    goalId?: string;
    /**
     * Las rutas o módulos que la pieza declara tocar.
     */
    touches?: string[];
    /**
     * Quién fusionará su PR.
     */
    reviewerUserId?: string;
    createdById?: string;
    archivedAt?: string;
}

/**
 * La voz, entera: la sala en la que estás, el timbre y quién anda por los
 * canales.
 */
export interface VoiceState {
    phase: VoicePhase;
    /**
     * El canal cuya sala está abierta. **En una reunión es `None`**, aunque
     * la reunión cuelgue de un canal: el botón de entrar de ese canal tiene
     * que ver que no estás en él.
     */
    space_id: string | null;
    /**
     * La reunión en la que estás.
     */
    meet_id: string | null;
    /**
     * El canal del que cuelga la reunión.
     */
    meet_space_id: string | null;
    /**
     * La llamada guardada de la sala, de la que cuelga su chat.
     */
    session_id: string | null;
    /**
     * El título de la reunión.
     */
    title: string | null;
    /**
     * In with a link and no account (`call_guest`). It outlives a cut, so
     * that the screen of after knows there is a call to go back to.
     */
    visitor: boolean;
    /**
     * A guest reads and writes the chat of the call with their own pass,
     * without a `session_id`.
     */
    guest_chat: boolean;
    /**
     * De qué organización y canal es la sala: la llamada sigue al cambiar
     * de organización, y entonces el árbol ya no sabe cómo se llama.
     */
    org_id: string | null;
    space_name: string | null;
    /**
     * La sala ocupa la pantalla. Minimizar sólo quita esto.
     */
    stage_open: boolean;
    /**
     * Quién está dentro, tú incluido.
     */
    people: VoicePeer[];
    /**
     * Quién habla, de los demás.
     */
    speaking: string[];
    self_speaking: boolean;
    /**
     * Quién tiene el micrófono cerrado. Un mapa: «no sé» y «abierto» no son
     * lo mismo.
     */
    muted: Record<string, boolean>;
    latency_ms: number | null;
    /**
     * Tu identidad en la sala.
     */
    me: string | null;
    mic: boolean;
    /**
     * La persona cerró su micrófono (silenciándose o ensordeciéndose). Manda
     * también antes de estar dentro y al pasar de una sala a otra: sólo lo
     * borra abrirlo o colgar.
     */
    self_muted: boolean;
    /**
     * Dentro sólo a escuchar, y por qué (la etiqueta del fallo del
     * micrófono). Mientras dura, el micrófono no se abre.
     */
    listen_only: string | null;
    deaf: boolean;
    recording: VoiceRecording | null;
    /**
     * El servidor tiene la grabación montada para esta sala: sin ello no hay
     * botón (`call_recording`).
     */
    recording_enabled: boolean;
    /**
     * Empezar o parar está en camino.
     */
    recording_busy: boolean;
    /**
     * Por qué no se pudo empezar o parar (el código del servidor).
     */
    recording_error: string | null;
    /**
     * Pulsaste empezar y otra persona ya lo había hecho.
     */
    recording_note: RecordingNote | null;
    /**
     * La grabación cuya franja de aviso ya se leyó.
     */
    recording_seen: string | null;
    /**
     * Sube con cada `call:status`: quien lista grabaciones las vuelve a pedir.
     */
    recordings_rev: number;
    error: VoiceError | null;
    /**
     * A quién estás llamando.
     */
    outgoing: OutgoingRing | null;
    /**
     * Quién te llama.
     */
    incoming: IncomingRing | null;
    /**
     * La llamada se mudó a una reunión y te fuiste con ella. Quien pinta lo
     * dice una vez y lo limpia (`clear_moved`).
     */
    moved: MovedCall | null;
    /**
     * La reunión que empieza ahora, si suena alguna.
     */
    meeting_start: MeetingStart | null;
    /**
     * Quién está en la voz de cada canal de la organización que se mira,
     * sin haber entrado.
     */
    occupancy: Record<string, VoicePeer[]>;
    /**
     * Si se quiere la supresión de ruido. Se recuerda en esta máquina.
     */
    noise_suppression: boolean;
    /**
     * Tu cámara y tu pantalla, como las ve tu botón. Que se vean en la sala
     * lo dicen `cameras` y `screens`, igual que las de los demás.
     */
    camera: Publishing;
    /**
     * Tu cámara estaba encendida y se apagó al dejar de verse la app
     * (`Voice::pause_camera`). No vuelve sola.
     */
    camera_paused: boolean;
    sharing: Publishing;
    /**
     * Hay varias pantallas o ventanas y se está eligiendo cuál compartir.
     */
    picking: ScreenSources | null;
    /**
     * Quién tiene la cámara encendida, tú incluido cuando el motor lo
     * confirma.
     */
    cameras: string[];
    /**
     * Quién comparte pantalla, por orden de llegada. La primera es la del
     * escenario: una segunda no le quita el sitio, y si la primera para,
     * pasa la siguiente.
     */
    screens: string[];
    /**
     * Lo que se llevó al escenario a mano. Manda sobre la pantalla
     * compartida; si su dueño lo apaga o se va, se suelta solo.
     */
    focus: VoiceFocus | null;
    /**
     * Las caras del escenario como tira al lado, en vez de la píldora de
     * iniciales. Se olvida al acabar el escenario.
     */
    faces_out: boolean;
    /**
     * Quién espera para entrar a cada reunión de la organización
     * (`call_lobby`). Sobrevive a colgar: a quien creó una reunión se le
     * avisa aunque no esté dentro.
     */
    lobbies: MeetingLobby[];
    /**
     * Las últimas llegadas a reuniones que te tocan, para el aviso del
     * sistema: una por persona, con tope (`call_lobby`).
     */
    knocks: GuestKnock[];
    /**
     * El chat de la llamada de la sala abierta (`call_chat`).
     */
    chat: CallChat;
}

/**
 * La última línea de un canal, para su fila en la lista. Espejo de
 * `domain.ChatLatest`. El texto llega recortado: es un adelanto.
 */
export interface ChatLatest {
    spaceId: string;
    authorUserId?: string;
    authorName?: string;
    kind?: string;
    body?: string;
    createdAt: string;
    /**
     * The agent that wrote it, if its token has a name.
     */
    agentName?: string;
}

/**
 * Las preguntas que se le hacen a «Mi trabajo».
 */
export type WorkLens = "assigned" | "created" | "watching" | "clients" | "all";

/**
 * Live documentation page returned by `GET /api/v1/docs/pages`.
 */
export interface DocPageHit {
    id: string;
    title?: string;
    ownerKind?: string;
    ownerId?: string;
    ownerName?: string;
    path?: string;
    url?: string;
}

/**
 * Live metadata for a documentation page linked from a task.
 */
export interface TaskDocPage {
    pageId: string;
    title?: string;
    ownerKind?: string;
    ownerId?: string;
    path?: string;
    url?: string;
}

/**
 * Lo que alguien llevó al escenario pulsando su recuadro.
 */
export interface VoiceFocus {
    identity: string;
    source: VideoSource;
}

/**
 * Lo que contesta `GET /api/v1/task-lists/{id}/board`.
 */
export interface ListBoardData {
    list: ListHead;
    statuses?: TaskStatus[];
    tasks?: TaskCard[];
}

/**
 * Lo que contesta el servidor (`domain.NotificationFeed`).
 */
export interface InboxFeed {
    items?: InboxItem[];
    unread?: number;
    groups?: GroupTally[];
}

/**
 * Lo que cuenta el motor de lo que pasa en la sala. Los mismos que el motor
 * de Tauri (`VoiceEvent` en `app/src-tauri/src/voice.rs`).
 */
export type VoiceEvent = { kind: "connected"; identity: string } | { kind: "joined"; identity: string; name: string } | { kind: "left"; identity: string } | { kind: "speaking"; identities: string[] } | { kind: "selfSpeaking"; speaking: boolean } | { kind: "muted"; identity: string; muted: boolean } | { kind: "latency"; ms: number } | { kind: "recording"; active: boolean; id: string; by: string; since: string } | { kind: "disconnected"; reason: string } | { kind: "video"; identity: string; source: VideoSource; enabled: boolean } | { kind: "videoFailed"; source: VideoSource; code: string } | { kind: "micUnavailable"; code: string };

/**
 * Lo que dejó invitar desde la llamada: el enlace y a cuántos del canal se
 * llevó consigo.
 */
export interface MovedInvite {
    invite: CallInvite;
    movedWithMe: number;
}

/**
 * Lo que el agente dejó, según el tipo (`domain.RequestBody`).
 */
export interface RequestBody {
    draft?: string;
    destination?: string;
    destinationUrl?: string;
    url?: string;
    steps?: string[];
    expected?: string;
    question?: string;
    options?: RequestOption[];
    command?: string;
    /**
     * `where` en el cable: `camelCase` se come el guion bajo.
     */
    where?: string;
    undo?: string;
    what?: string;
    from?: string;
    /**
     * Ficheros de texto con su contenido, en cualquier tipo
     * (command-and-control-567). Un pedido viejo no los trae.
     */
    files?: RequestFile[];
}

/**
 * Lo que el servidor guarda. Los `*_quiet` están invertidos a propósito: una
 * columna nueva sobre filas que ya existen nace en el cero de su tipo, y al
 * derecho habría llegado apagada a quien ya tenía preferencias.
 */
export interface NotificationPrefs {
    mentions?: boolean;
    dms?: boolean;
    comments?: boolean;
    reports?: boolean;
    messages?: boolean;
    workQuiet?: boolean;
    meetingsQuiet?: boolean;
    ciQuiet?: boolean;
    telemetryQuiet?: boolean;
    backupsQuiet?: boolean;
    pushQuiet?: boolean;
    pushCi?: boolean;
}

/**
 * Lo que se cambia de una tarea. Sólo viaja lo que se puso.
 */
export interface TaskPatch {
    title?: string | null;
    description?: string | null;
    priority?: string | null;
    due?: DueChange;
    /**
     * La lista entera de etiquetas; vacía las quita todas.
     */
    tagIds?: string[] | null;
    /**
     * La lista entera de responsables; vacía los quita todos.
     */
    assigneeIds?: string[] | null;
    /**
     * La lista entera de identidades de agente; vacía las quita todas.
     */
    agentIds?: string[] | null;
    /**
     * Llevarla a otra lista.
     */
    listId?: string | null;
    /**
     * El «dónde quedó», entero; vacío lo quita.
     */
    handoff?: string | null;
    /**
     * `internal` la retira de la vista del cliente; `public` se la enseña.
     */
    visibility?: string | null;
}

/**
 * Lo que se contesta (`domain.RequestAnswer`). Lo que no va, no se manda:
 * el servidor valida por tipo con lo que llega.
 */
export interface RequestAnswer {
    approved?: boolean;
    finalText?: string;
    edited?: boolean;
    reason?: string;
    works?: boolean;
    screenshotUrl?: string;
    option?: string;
    output?: string;
    note?: string;
}

/**
 * Lo que se edita de las reglas del canal, tal como está en las cajas.
 */
export interface ChannelRules {
    name?: string;
    perHour?: string;
    perReporter?: string;
    webhookUrl?: string;
    webhookSecret?: string;
}

/**
 * Lo que se escribe en «Publicar».
 */
export interface NewPost {
    announce: boolean;
    audience: PostAudience;
    title: string;
    body: string;
}

/**
 * Lo que se manda al crear o editar. Lo que no se nombra no se toca.
 */
export interface MeetingDraft {
    title?: string;
    wallTime?: string;
    timezone?: string;
    freq?: string;
    interval?: number;
    weekdays?: string;
    monthDay?: number;
    anchor?: string;
    spaceId?: string;
}

/**
 * Lo que se manda al guardar. Omitir un campo lo deja como está.
 */
export interface ProjectPatch {
    name?: string;
    rateLimitPerHour?: number;
    rateLimitPerReporterPerHour?: number;
    webhookUrl?: string;
    webhookSecret?: string;
    defaultAssigneeUserId?: string;
    listId?: string;
    isActive?: boolean;
    telemetryConfig?: unknown;
}

/**
 * Lo que se manda al soltar: la columna de destino y sus vecinos.
 */
export interface MovePlan {
    taskId: string;
    statusId: string;
    afterId: string | null;
    beforeId: string | null;
}

/**
 * Lo que se pinta de Actividad.
 */
export interface ActivityState {
    orgId: string;
    filter: ActivityFilter;
    entries: ActivityEntry[];
    hasMore: boolean;
    loading: boolean;
    /**
     * Si ya llegó la primera página: sin ella, «nada todavía» sería mentira.
     */
    loaded: boolean;
    error: string | null;
    /**
     * `error` whole: its code finds the phrase, its status says if it is the server.
     */
    failure: AskError | null;
}

/**
 * Lo que se puede compartir, en dos grupos: así se enseña en el selector.
 */
export interface ScreenSources {
    screens: ScreenSource[];
    windows: ScreenSource[];
}

/**
 * Lo que se pulsó, antes de volverlo respuesta.
 */
export type AnswerDraft = { kind: "approve"; edited: string | null; original: string } | { kind: "reject"; reason: string } | { kind: "works"; note: string; screenshotUrl: string } | { kind: "fails"; note: string; screenshotUrl: string } | { kind: "choose"; option: string; note: string } | { kind: "done"; note: string; output: string };

/**
 * Lo que se sabe del documento de un nodo sin cargarlo. Espejo de
 * `domain.DocMark`.
 */
export interface DocMark {
    /**
     * Si hay algo escrito. Una portada vacía con páginas debajo **está**
     * escrita: lo decide el servidor.
     */
    written?: boolean;
    /**
     * La línea que el documento fija sobre el tablero de su lista.
     */
    pinnedLine?: string;
    /**
     * Lleva demasiado sin que nadie lo confirme.
     */
    stale?: boolean;
    maintainerId?: string;
    maintainerName?: string;
    reviewedAt?: string;
    /**
     * Si alguien pidió cambios y no se ha vuelto a pedir revisión.
     */
    changesRequested?: DocChangesRequested;
    pages?: number;
}

/**
 * Lo que una clase 4 trae para contestarse sin preguntar «¿qué dice?»
 * (`domain.RequestContext`).
 */
export interface RequestContext {
    why?: string;
    checked?: string;
    ifYes?: string;
    ifNo?: string;
    whyNotAgent?: string;
    links?: string[];
}

/**
 * Lo que una respuesta enseña de lo que cita. Espejo de `domain.MessageQuote`.
 */
export interface MessageQuote {
    id: string;
    authorName?: string;
    /**
     * Recortado en el servidor. Vacío si `gone`.
     */
    body?: string;
    /**
     * Lo citado se retiró: la respuesta sigue y dice que ya no está.
     */
    gone?: boolean;
    /**
     * The token identity that wrote the quoted line, so the quote signs like the line.
     */
    agent?: MessageAgent;
}

/**
 * Lo sin leer de un canal. Espejo de `domain.ChatUnread`.
 */
export interface ChatUnread {
    spaceId: string;
    count: number;
}

/**
 * Los cambios pedidos de un documento, como los dice el servidor fuera de
 * él: en su marca del índice y en una de sus páginas. Espejo de
 * `domain.DocChangesRequested`.
 */
export interface DocChangesRequested {
    at: string;
    byName?: string;
    note?: string;
}

/**
 * Los pedidos abiertos que te esperan en una organización que no se mira.
 */
export interface RequestsElsewhere {
    orgId: string;
    orgName: string;
    count: number;
}

/**
 * One piece of the library, whole.
 */
export type LibraryChange = { part: "notes"; state: LibraryNotes } | { part: "document"; state: LibraryDocument } | { part: "marks"; state: LibraryMarks } | { part: "pages"; state: LibraryPages } | { part: "repo"; state: LibraryRepo };

/**
 * One typed link of a task. `rel` is `satisfies`, `planned_in` or `documents`.
 */
export interface TaskDocLink {
    id: string;
    rel: string;
    pageId?: string;
    tab?: string;
    sectionId?: string;
    ownerKind?: string;
    ownerId?: string;
    /**
     * The current title and heading; a removed target keeps its last one.
     */
    title?: string;
    heading?: string;
    /**
     * The requirement itself: only on `satisfies` links to a section, capped.
     */
    text?: string;
    textTruncated?: boolean;
    path?: string;
    url?: string;
    /**
     * The version read when linking, or when last reviewed.
     */
    linkedHash?: string;
    linkedAt?: string;
    changed?: boolean;
    removed?: boolean;
    reviewedAt?: string;
    reviewedBy?: string;
    inherited?: boolean;
    fromTaskId?: string;
    fromTaskRef?: string;
}

/**
 * Por qué se avisa. El orden es el peso: en una tanda gana el primero.
 */
export type NoticeKind = "Mention" | "Reply" | "Direct" | "ChannelMessage";

/**
 * Quién escribió un comentario: alguien del equipo, el cliente o el sistema.
 * Espejo de `domain.AgentSignature`: lo escribió un agente con el token de
 * `of`, y cuál, si lo dijo (command-and-control-522).
 */
export interface AgentSignature {
    /**
     * The token's own identity (`foundry-jose`); without one the comment is signed as its owner's agent.
     */
    name?: string;
    of?: string;
    role?: string;
    model?: string;
    session?: string;
}

/**
 * Quién espera en una reunión.
 */
export interface MeetingLobby {
    invite_id: string;
    title: string;
    /**
     * Quién la creó: a esa persona se le avisa aunque no esté dentro.
     */
    created_by: string;
    guests: WaitingGuest[];
}

/**
 * Quién está dentro. Espejo de `domain.Session` del backend.
 */
export interface Session {
    id: string;
    username: string;
    /**
     * Cómo se le llama. Puede faltar: quien pinte cae al usuario.
     */
    name?: string;
    email?: string;
    superadmin?: boolean;
    mustChangePassword?: boolean;
    /**
     * Lo que puede hacer, cuando quien entra es un token personal. Una
     * persona con su contraseña no los trae.
     */
    scopes?: string[];
    /**
     * En qué idioma lee cac; vacío es «pregúntale a la máquina».
     */
    locale?: string;
}

/**
 * Quién está en un espacio. Espejo de `domain.SpacePerson`.
 */
export interface SpacePerson {
    userId: string;
    /**
     * Para buscar, mencionar e identificar.
     */
    username: string;
    /**
     * Para enseñar. Puede faltar: quien pinte cae al usuario.
     */
    name?: string;
}

/**
 * Quién graba la llamada, para el chip REC.
 */
export interface VoiceRecording {
    id: string;
    by: string;
    since: string;
}

/**
 * Quién llama (`domain.VoiceCaller`).
 */
export interface VoiceCaller {
    id?: string;
    name?: string;
}

/**
 * Qué parte de la actividad se pide. Vacío es toda la organización.
 */
export interface ActivityFilter {
    /**
     * `owner/repo`.
     */
    repo?: string;
    deployableId?: string;
}

/**
 * Qué se hace con el vencimiento en un cambio.
 */
export type DueChange = "keep" | { set: { day: string } } | "clear";

/**
 * Qué se le pide a la persona.
 */
export type RequestKind = "approve_message" | "test" | "decide" | "run" | "obtain" | "unknown";

/**
 * Recorded outbound message tied to an approved `approve_message` request on a task.
 */
export interface OutboundMessage {
    requestCode: string;
    destination?: string;
    destinationUrl?: string;
    finalText?: string;
    edited?: boolean;
    approvedById?: string;
    approvedBy?: string;
    approvedAt?: string;
    approvedVia?: string;
    sentUrl?: string;
    sentAt?: string;
}

/**
 * Somebody named in a [`GroupEvent`], as they were called then.
 */
export interface GroupPerson {
    id?: string;
    name?: string;
}

/**
 * Te llaman (`domain.VoiceRing`, el evento `voice.ring`).
 */
export interface IncomingRing {
    ringId?: string;
    spaceId?: string;
    /**
     * La organización del canal: te puede llamar alguien de otra.
     */
    orgId?: string;
    spaceName?: string;
    from?: VoiceCaller;
    /**
     * RFC 3339. Pasada esa hora la tarjeta se va sola.
     */
    expiresAt?: string;
    /**
     * Te llaman a una reunión, no a la sala del canal: aceptar lleva a ella.
     */
    inviteId?: string;
    title?: string;
}

/**
 * Text that has not reached the server.
 */
export interface PendingWrite {
    body: string;
    baseHash: string;
    queuedAt: number;
}

/**
 * The activity as a screen on the other side of a bridge paints it: with the
 * attempts of a run already in one row.
 */
export interface ActivityView {
    orgId: string;
    filter: ActivityFilter;
    rows: ActivityRow[];
    /**
     * The name of the service of the filter, if a row says it.
     */
    deployableName: string;
    hasMore: boolean;
    loading: boolean;
    loaded: boolean;
    error: string | null;
    failure: AskError | null;
}

/**
 * The new place of a page, as the server takes it.
 */
export interface LibraryMove {
    /**
     * `null` is the front page, and has to be said.
     */
    parentId: string | null;
    afterId?: string;
    beforeId?: string;
}

/**
 * The node a document hangs from.
 */
export interface LibraryOwner {
    kind: LibraryOwnerKind;
    id: string;
}

/**
 * The pages of the open document, and a copy to paint of the others seen.
 * Only `tree` is ever changed: a page created from the branch of another
 * document would end up in this one.
 */
export interface LibraryPages {
    revision: number;
    turn: number;
    owner: LibraryOwner | null;
    tree: DocPageItem[];
    activePageId: string | null;
    view: unknown;
    loadingPage: boolean;
    trash: DocPageItem[];
    loadingTrash: boolean;
    pagesByOwner: Record<string, DocPageItem[]>;
}

/**
 * The tabs of a channel that are read by pages.
 */
export type PageTab = "media" | "links" | "search";

/**
 * Todo lo que enseña el detalle de una tarea. Espejo de `domain.TaskDetail`.
 *
 * `telemetry` es el rastro de un reporte de fallo: un JSON sin forma fija,
 * que aquí se guarda como texto y `telemetry_view` lee.
 */
export interface TaskDetail {
    task: Task;
    listName?: string;
    spaceName?: string;
    /**
     * La columna en la que está.
     */
    status: TaskStatus;
    tags?: TaskTag[];
    assignees?: UserSummary[];
    /**
     * Las identidades de token a las que se asignó. Sin pintar todavía.
     */
    agents?: TaskAgent[];
    comments?: TaskComment[];
    attachments?: TaskAttachment[];
    subtasks?: TaskCard[];
    /**
     * Si ésta es una subtarea, su madre.
     */
    parent?: TaskCard;
    /**
     * El número que ve el cliente (`portento-89`), si entró por su canal.
     */
    folio?: string;
    projectSlug?: string;
    /**
     * Cómo se nombra en un commit para que cac la enlace (`proteus-12`).
     */
    ref?: string;
    /**
     * Las claves de fuera que nombra (`PROTEUS-165`).
     */
    keys?: string[];
    /**
     * De ésas, las que son su ticket.
     */
    tickets?: string[];
    /**
     * Quién escribió el «dónde quedó», con su nombre visible.
     */
    handoffBy?: string;
    /**
     * Si el «dónde quedó» lo escribió un agente con el token de `handoff_by`,
     * cuál. Sin pintar todavía.
     */
    handoffAgent?: AgentSignature;
    blockedBy?: TaskBlocker[];
    decisions?: DecisionRef[];
    git?: TaskGitLinks;
    telemetry?: unknown;
    pages?: TaskDocPage[];
    outboundMessages?: OutboundMessage[];
    /**
     * Typed links to pages and sections (command-and-control-764).
     */
    links?: TaskDocLink[];
    /**
     * Linked requirements whose text did not fit under the total cap.
     */
    requirementsWithoutText?: number;
}

/**
 * Un aviso de la bandeja (`domain.Notification`).
 */
export interface InboxItem {
    id?: string;
    orgId?: string;
    kind?: string;
    title?: string;
    body?: string;
    link?: string;
    readAt?: string | null;
    createdAt?: string;
    /**
     * Quién lo causó: vacío la app, `mcp` un agente. Lo declara el cliente
     * que escribió: informa, no acredita.
     */
    via?: string | null;
    /**
     * De qué conversación es, para plegarlo con los suyos.
     */
    groupKey?: string | null;
    /**
     * Cómo se llama esa conversación: «#portento», «Ana», el título de la
     * tarea.
     */
    groupLabel?: string | null;
}

/**
 * Un aviso del sistema, listo para enseñar.
 *
 * Los textos se escriben al enseñarlo, en el idioma de quien lo lee
 * (`title` y `body`), y no al decidirlo: el core no sabe en qué idioma
 * pinta cada plataforma.
 */
export interface Announcement {
    kind: NoticeKind;
    /**
     * Uno por conversación: `chat:<espacio>` o `dm:<conversación>`.
     */
    tag: string;
    target: NoticeTarget;
    /**
     * El nombre del canal, sin la almohadilla, o el del grupo. Vacío en un
     * directo, o si no se sabe.
     */
    place: string;
    /**
     * Quien escribió. Vacío en una línea del sistema.
     */
    author: string;
    /**
     * El adelanto del texto. Siempre vacío en un directo: lo privado no
     * viaja en un aviso.
     */
    preview: string;
}

/**
 * Un despliegue como lo enseña la actividad: con el servicio al que
 * pertenece.
 */
export interface ActivityDeployment extends Deployment {
    orgId?: string;
    deployableName?: string;
    deployableEnv?: string;
    /**
     * El run que lo disparó, si vino de la GitHub App.
     */
    workflowRunId?: string;
}

/**
 * Un despliegue. El log no viene en el historial: llega por el stream o al
 * pedir uno.
 */
export interface Deployment {
    id?: string;
    createdAt?: string;
    deployableId?: string;
    serverId?: string;
    image?: string;
    finalImage?: string;
    previousImage?: string;
    /**
     * `user`, `ci` o `github`.
     */
    requestedBy?: string;
    requestedByUserId?: string;
    /**
     * Sólo en el historial: el evento no lo trae.
     */
    requestedByName?: string | null;
    status?: DeployStatus;
    error?: string;
    startedAt?: string | null;
    finishedAt?: string | null;
    rollbackOfId?: string;
}

/**
 * Un emoji de un mensaje, ya contado. Espejo de `domain.ReactionSummary`.
 */
export interface ReactionSummary {
    emoji: string;
    count: number;
    /**
     * Si quien pregunta está entre ellos: se pinta marcado y pulsarlo lo quita.
     */
    mine: boolean;
    /**
     * Quiénes, en el orden en que reaccionaron.
     */
    names?: string[];
}

/**
 * Un enlace que se pegó en el canal, con las palabras que le pusieron.
 * Espejo de `domain.ChatLinkItem`.
 */
export interface ChatLinkItem {
    url: string;
    label?: string | null;
    messageId?: string;
    postedAt?: string;
    authorName?: string | null;
}

/**
 * Un espacio entero. Espejo de `domain.SpaceTree`.
 */
export interface SpaceTree {
    id: string;
    /**
     * La clave con la que se nombran sus tareas (`command-and-control`).
     */
    key?: string;
    orgId: string;
    name: string;
    color?: string;
    projectId?: string;
    /**
     * `general` es la sala general de la organización: un canal, sin tareas.
     */
    kind?: string;
    folders?: FolderTree[];
    lists?: ListSummary[];
    people?: SpacePerson[];
}

/**
 * Un evento del servidor, tal como llegó.
 */
export interface ServerEvent {
    /**
     * `task:move`, `report:new`…; `message` si vino sin nombre.
     */
    event: string;
    /**
     * Casi siempre JSON, sin leer.
     */
    data: string;
}

/**
 * Un fichero adjunto a un pedido (`domain.RequestFile`).
 */
export interface RequestFile {
    name?: string;
    /**
     * Vacío en la lista de pedidos: el contenido sólo viaja en el detalle
     * (`files_of`), para no bajar hasta 1 MB por pedido con cada evento.
     */
    content?: string;
    /**
     * `apply` (junto al comando), `undo` (bajo «Para deshacer») o vacío.
     */
    role?: string;
    /**
     * Bytes del contenido, también en la lista.
     */
    size?: number;
}

/**
 * Un fichero que enseña un mensaje vivo del canal. Espejo de
 * `domain.ChatMediaItem`.
 */
export interface ChatMediaItem {
    id: string;
    url: string;
    fileName: string;
    contentType?: string | null;
    bytes?: number | null;
    messageId?: string;
    postedAt?: string;
    authorName?: string | null;
}

/**
 * Un intento de una ejecución de GitHub Actions (`domain.WorkflowRun`).
 */
export interface WorkflowRun {
    id?: string;
    orgId?: string;
    repoFullName?: string;
    runId?: number;
    runAttempt?: number;
    runNumber?: number;
    workflowName?: string;
    /**
     * `.github/workflows/prod.yml`.
     */
    path?: string;
    event?: string;
    /**
     * requested | queued | in_progress | waiting | pending | completed.
     */
    status?: string;
    /**
     * Sólo con `completed`.
     */
    conclusion?: string;
    headSha?: string;
    headBranch?: string;
    commitTitle?: string;
    actor?: string;
    htmlUrl?: string;
    /**
     * El `created_at` del run en GitHub: ordena el feed y no se mueve.
     */
    occurredAt?: string;
}

/**
 * Un mensaje de la conversación, sea de un canal o de un directo.
 */
export interface ThreadMessage {
    id: string;
    /**
     * Siempre una persona, también en una línea del sistema: quien la provocó.
     */
    authorUserId: string;
    authorName: string;
    /**
     * La puso cac, no una persona. En un directo, nunca.
     */
    system: boolean;
    via: string | null;
    /**
     * El nombre del agente que la escribió, si su token lo tiene.
     */
    agentName: string | null;
    body: string;
    /**
     * Tal como llegó: es el cursor de la página anterior.
     */
    createdAt: string;
    updatedAt: string;
    reactions: ReactionSummary[];
    replyTo: MessageQuote | null;
    /**
     * Se retiró y queda su lápida: sin texto, sin acciones.
     */
    withdrawn: boolean;
    /**
     * La lápida lo firma así: lo había escrito un agente.
     */
    withdrawnByAgent: boolean;
    /**
     * What a line of cac says in a group, whose `body` is empty
     * (`ThreadLine::event_text`). `None` in everything else.
     */
    event?: GroupEvent | null;
}

/**
 * Un mensaje de la llamada (`domain.CallMessage`).
 */
export interface CallMessage {
    id?: string;
    sessionId?: string;
    authorUserId?: string | null;
    authorGuestId?: string | null;
    authorName?: string;
    body?: string;
    createdAt?: string;
    reactions?: ReactionSummary[];
}

/**
 * Un pedido tal como lo leen las apps (`domain.RequestView`).
 */
export interface AgentRequest {
    id?: string;
    /**
     * `req-…`: lo que se copia para seguirlo desde la terminal.
     */
    code?: string;
    orgId?: string;
    task?: RequestTask;
    kind?: RequestKind;
    summary?: string;
    body?: RequestBody;
    version?: number;
    status?: RequestStatus;
    requestedOf?: RequestPerson;
    requestedBy?: RequestPerson;
    via?: string;
    createdAt?: string;
    answer?: RequestAnswer | null;
    answeredBy?: RequestPerson | null;
    answeredAt?: string | null;
    answeredVia?: string;
    publishedUrl?: string;
    publishedAt?: string;
    /**
     * Quien mira es a quien se le pidió y sigue abierto. En «Equipo» se ven
     * los de los demás sin poder contestarlos por ellos.
     */
    canAnswer?: boolean;
    /**
     * Lo que declaró el pedido y lo que calculó el mapa de autoridad
     * (command-and-control-605). Un pedido de antes no trae nada de esto, y
     * `class` en 0 quiere decir «sin clase».
     */
    action?: string;
    surface?: string;
    class?: number;
    ruleId?: string;
    context?: RequestContext | null;
    routedReason?: string;
    misrouted?: RequestMisrouted | null;
}

/**
 * Una carpeta: listas y más carpetas. Espejo de `domain.FolderTree`.
 */
export interface FolderTree {
    id: string;
    name: string;
    folders?: FolderTree[];
    lists?: ListSummary[];
}

/**
 * Una columna a la que se podría mover la tarea abierta, y si se puede.
 */
export interface StatusOption {
    status: TaskStatus;
    /**
     * Si la máquina de la tarea deja ir ahí desde donde está. Una que no se
     * puede se enseña apagada: ofrecerla es un botón que contesta 409.
     */
    allowed: boolean;
    /**
     * Por qué no se puede, con el código del catálogo de errores
     * (`bad-transition`, `subtasks-open`). Sin él, una opción apagada es un
     * «no» que no dice por qué.
     */
    refusal?: string;
}

/**
 * Una columna de una lista. Espejo de `domain.TaskStatus`.
 */
export interface TaskStatus {
    id: string;
    createdAt?: string;
    updatedAt?: string;
    listId?: string;
    name: string;
    color?: string;
    /**
     * `open`, `active` o `done`. `done` mete lo resuelto y lo cerrado en el
     * mismo saco: para decidir se mira `status`.
     */
    kind?: string;
    /**
     * El estado crudo al que corresponde la columna.
     */
    status?: string;
}

/**
 * Una conversación privada en la lista: con quién, y si ha dicho algo que
 * no se ha leído. Espejo de `domain.DMSummary`.
 *
 * **Es de una organización** (`org_id`): dos personas que trabajan juntas en
 * dos tienen dos conversaciones, y el servidor las manda todas.
 */
export interface DmSummary {
    conversationId: string;
    orgId: string;
    /**
     * El otro.
     */
    userId?: string;
    username?: string;
    /**
     * Para enseñar: su nombre y, si no lo ha puesto, su usuario. Un servidor
     * anterior no lo manda, y entonces se cae al usuario.
     */
    name?: string;
    unread?: number;
    lastMessageAt?: string;
    /**
     * Del otro: si anda por aquí.
     */
    lastSeenAt?: string;
    /**
     * El último mensaje, recortado, y de quién es.
     */
    lastBody?: string;
    lastAuthorId?: string;
    /**
     * Hasta dónde leyó el otro: lo propio escrito antes está leído.
     */
    otherReadAt?: string;
    /**
     * Empty in a pair, [`crate::dm_group::GROUP_KIND`] in a private group:
     * then there is no other, and `name` is the group's.
     */
    kind?: string;
    memberCount?: number;
    /**
     * Only in a group: who wrote `last_body`.
     */
    lastAuthorName?: string;
}

/**
 * Una conversación: el canal de un espacio o un directo con alguien.
 */
export type Conversation = { kind: "channel"; spaceId: string } | { kind: "direct"; conversationId: string };

/**
 * Una decisión enlazada. Espejo de `domain.DecisionRef`.
 */
export interface DecisionRef {
    id: string;
    title: string;
    ownerKind?: string;
    ownerId?: string;
    decidedAt?: string;
    /**
     * Con algo dentro, otra decisión la sustituyó.
     */
    supersededById?: string;
}

/**
 * Una fila del navegador: sin cuerpo, para que listar todo el árbol cueste
 * poco. Espejo de `domain.NoteTreeItem`.
 */
export interface NoteTreeItem {
    id: string;
    parentId?: string | null;
    /**
     * Su puesto entre hermanas. Puede haber huecos.
     */
    position?: number;
    title?: string;
    hasBody?: boolean;
    favorite?: boolean;
}

/**
 * Una fila del árbol, sin cuerpo. Espejo de `domain.DocPageTreeItem`.
 */
export interface DocPageItem {
    id: string;
    /**
     * Sin madre cuelga de la portada.
     */
    parentId?: string;
    rank?: string;
    title?: string;
    hasBody?: boolean;
    updatedAt?: string;
    /**
     * Sólo en la papelera, que aquí todavía no se enseña.
     */
    deletedAt?: string;
    subpages?: number;
}

/**
 * Una grabación de una llamada del canal. Espejo de
 * `domain.RecordingResponse`, con lo que la lista usa.
 */
export interface Recording {
    id: string;
    spaceId?: string;
    startedBy?: string;
    startedByName?: string | null;
    /**
     * `recording`, `finalizing`, `ready`, `partial` o `failed`.
     */
    status: string;
    startedAt?: string;
    endedAt?: string | null;
    /**
     * `video/mp4` o `audio/mp4`.
     */
    finalContentType?: string | null;
    finalBytes?: number | null;
    durationMs?: number | null;
    hasScreen?: boolean;
    /**
     * Why it failed, as the server told it.
     */
    error?: string | null;
}

/**
 * Una identidad de token en una tarea (`domain.TaskAgent`): el nombre del
 * agente y de quién es el token.
 */
export interface TaskAgent {
    id: string;
    name: string;
    ownerId?: string;
    ownerName?: string;
}

/**
 * Una lista de tareas, con sus cuentas. Espejo de `domain.ListSummary`.
 */
export interface ListSummary {
    id: string;
    name: string;
    openCount?: number;
    /**
     * Si la lista es el canal de un cliente, cuál: lo ve alguien de fuera.
     */
    projectId?: string;
    taskCount?: number;
}

/**
 * Una llamada con invitados, para un miembro. Espejo de
 * `domain.CallInviteResponse`.
 */
export interface CallInvite {
    id: string;
    orgId?: string;
    spaceId?: string | null;
    title: string;
    expiresAt?: string;
    /**
     * El token del enlace. Sólo lo ve un miembro.
     */
    link?: string;
    occupants?: CallOccupant[];
}

/**
 * Una llamada tuya que todavía no ha contestado nadie.
 */
export interface OutgoingRing {
    user_id: string;
    name: string;
    /**
     * Cuándo empezó a sonar (RFC 3339), para el contador.
     */
    started_at: string;
    /**
     * Se rindió: veinte segundos sin respuesta, o el otro dijo que no.
     */
    unanswered: boolean;
}

/**
 * Una línea del canal de un espacio. Espejo de `domain.ChatMessageResponse`.
 */
export interface ChatMessage {
    id: string;
    spaceId: string;
    /**
     * Siempre una persona, también en una línea del sistema: quien la provocó.
     */
    authorUserId: string;
    authorName?: string;
    /**
     * `user` o `system`: quién habla, no quién puede escribir.
     */
    kind?: string;
    /**
     * Por dónde entró: `mcp` es un agente con el token de esa persona.
     */
    via?: string;
    /**
     * El token que la escribió, si tiene nombre propio. Sin pintar todavía.
     */
    agent?: MessageAgent;
    body: string;
    createdAt: string;
    updatedAt: string;
    reactions?: ReactionSummary[];
    replyTo?: MessageQuote;
    /**
     * La lápida de un mensaje retirado: sin texto. Sólo llega si se pidió
     * con `withTombstones`.
     */
    withdrawnAt?: string;
    /**
     * Lo había escrito un agente con el token de esa persona.
     */
    withdrawnByAgent?: boolean;
}

/**
 * Una línea del feed: o un run (con los despliegues que disparó) o un
 * despliegue suelto. `at` es por lo que van ordenadas.
 */
export interface ActivityEntry {
    /**
     * `run` o `deployment`.
     */
    kind?: string;
    at?: string;
    run?: WorkflowRun | null;
    deployments?: ActivityDeployment[];
    deployment?: ActivityDeployment | null;
}

/**
 * Una línea tal como se pinta: los intentos de un mismo run, juntos.
 */
export interface ActivityRow {
    entry: ActivityEntry;
    /**
     * Los intentos anteriores del mismo run, del primero al penúltimo.
     */
    earlier: WorkflowRun[];
}

/**
 * Una opción de «decidir», con su consecuencia.
 */
export interface RequestOption {
    label?: string;
    consequence?: string;
    recommended?: boolean;
}

/**
 * Una organización, vista por quien pregunta. Espejo de
 * `domain.OrganizationResponse`.
 */
export interface Organization {
    id: string;
    name: string;
    slug: string;
    /**
     * El papel de quien pregunta en esta organización: `admin`, `member` o
     * `viewer`.
     */
    role: string;
    memberCount?: number;
    createdAt: string;
    domain?: string;
    defaultInviteRole?: string;
    clientsSeeOnlyTheirSpace?: boolean;
    guestsCanUseDevTools?: boolean;
    doneNeedsSubtasksDone?: boolean;
    /**
     * La zona horaria de la organización (`America/Mexico_City`). Vacía es
     * «no la han puesto»: entonces «hoy» es el de quien mira.
     */
    timezone?: string;
}

/**
 * Una pantalla o una ventana que se puede compartir. `id` es del motor y
 * sólo vale mientras dura la llamada; `title` puede venir vacío.
 */
export interface ScreenSource {
    id: string;
    title: string;
}

/**
 * Una persona, lo justo para enseñarla. Espejo de `domain.UserSummary`.
 */
export interface UserSummary {
    id: string;
    /**
     * Para buscar, mencionar e identificar.
     */
    username: string;
    /**
     * Para enseñar. Puede faltar: quien pinte cae al usuario.
     */
    name?: string;
}

/**
 * Una publicación (`domain.PostResponse`). Con `comment_list` si viene del
 * detalle; la lista del muro no la trae.
 */
export interface WallPost {
    id?: string;
    kind?: PostKind;
    audience?: PostAudience;
    orgId?: string | null;
    orgName?: string | null;
    authorId?: string;
    authorName?: string;
    title?: string;
    body?: string;
    createdAt?: string;
    comments?: number;
    reactions?: ReactionSummary[];
    /**
     * Publicado después de la última vez que abriste el muro.
     */
    unseen?: boolean;
    canDelete?: boolean;
    /**
     * Sólo su autor la edita.
     */
    canEdit?: boolean;
    /**
     * Sólo un superadmin fija.
     */
    canPin?: boolean;
    pinned?: boolean;
    editedAt?: string | null;
    /**
     * `mcp`: la publicó un agente con el token de su autor.
     */
    via?: string | null;
    /**
     * Redactado y sin publicar: sólo lo ve su autor.
     */
    draft?: boolean;
    /**
     * Es un borrador tuyo y lo puedes publicar.
     */
    canPublish?: boolean;
    commentList?: WallComment[];
}

/**
 * Una rama, una PR o un commit enlazado. Espejo de `domain.TaskGitLink`.
 */
export interface TaskGitLink {
    id: string;
    createdAt?: string;
    updatedAt?: string;
    itemId?: string;
    repoId?: number;
    repoFullName?: string;
    /**
     * `branch`, `pr` o `commit`.
     */
    kind: string;
    /**
     * El nombre de la rama, el número de la PR o el sha del commit.
     */
    key: string;
    title?: string;
    htmlUrl?: string;
    authorLogin?: string;
    state?: string;
    headBranch?: string;
    baseBranch?: string;
    headSha?: string;
    via?: string;
    mergedAt?: string;
    /**
     * En una PR fusionada, el login de GitHub de quien la fusionó.
     */
    mergedByLogin?: string;
    occurredAt?: string;
    /**
     * En un commit, la release en la que salió.
     */
    releasedIn?: ReleaseRef;
}

/**
 * Una reunión periódica. Espejo de `Meeting` en `meetings.store.ts`.
 */
export interface Meeting {
    id: string;
    orgId?: string;
    title: string;
    /**
     * «09:00», hora de pared en `timezone`.
     */
    wallTime: string;
    timezone: string;
    /**
     * `daily`, `weekly` o `monthly`.
     */
    freq: string;
    interval?: number;
    /**
     * Días de la semana (0 domingo) separados por coma: «1,3,5». Sólo semanal.
     */
    weekdays?: string | null;
    monthDay?: number | null;
    anchor?: string | null;
    spaceId?: string | null;
    spaceName?: string | null;
    nextFireAt?: string;
    paused?: boolean;
    /**
     * A quién **no** le llega. Todos los demás están convocados.
     */
    excludedUserIds?: string[];
}

/**
 * Una tarea abierta, tal como la cuenta `GET /api/v1/tasks/`.
 */
export interface OpenTask {
    id: string;
    seq: number;
    title: string;
    /**
     * La media se guarda `medium` y la API de tareas la contesta `normal`.
     * Quien compare pasa por `canonical_priority`, llegue como llegue.
     */
    priority: string;
    /**
     * Una fecha guardada como instante. **No se lee**: para saber en qué día
     * cae está `due_day`, ya calculado.
     */
    dueAt?: string;
    /**
     * El día del vencimiento, `YYYY-MM-DD`. Lo pone el core
     * (`dates::due_day`); el servidor no lo manda.
     */
    dueDay?: string;
    /**
     * El estado crudo. Con éste se agrupa, no con `status_kind`: la clase
     * mete `done` y `closed` en el mismo saco.
     */
    status: string;
    /**
     * Qué máquina de estados la gobierna (cliente o interna).
     */
    flow?: string;
    statusName: string;
    statusKind: string;
    listId: string;
    listName: string;
    spaceId: string;
    spaceName: string;
    updatedAt: string;
    /**
     * `manual`, `approve` o `auto` (command-and-control-501).
     */
    autonomy?: string;
    subtasksDone?: number;
    subtasksTotal?: number;
    /**
     * Si es una subtarea, de qué tarea es.
     */
    parentSeq?: number;
    parentTitle?: string;
    /**
     * El responsable principal, por nombre.
     */
    assignee?: string;
    /**
     * El número que ve el cliente, cuando entró por su canal.
     */
    folio?: string;
    /**
     * Con qué se filtra, como en la tarjeta del tablero. La clase y el área
     * vienen vacías en lo que nadie clasifica como reporte.
     */
    tags?: TaskTag[];
    category?: string;
    area?: string;
}

/**
 * Una tarea por crear.
 */
export interface NewTask {
    title?: string;
    description?: string | null;
    priority?: string | null;
    dueDay?: string | null;
    assigneeIds?: string[];
    /**
     * Con esto nace como subtarea de ésa.
     */
    parentId?: string | null;
    /**
     * `internal` o `public`, sólo cuando alguien eligió: sin esto decide el
     * servidor, que en la lista de un cliente es «la ve».
     */
    visibility?: string | null;
    /**
     * La columna donde nace (sin ella, la primera de la lista).
     */
    statusId?: string | null;
}

/**
 * Una tarjeta: una subtarea, o la tarea madre. Espejo de `domain.TaskCard`.
 */
export interface TaskCard {
    id: string;
    seq: number;
    title: string;
    priority?: string;
    /**
     * En qué columna está. El estado sale de la columna, no de aquí.
     */
    statusId?: string;
    dueAt?: string;
    hasDescription?: boolean;
    commentCount?: number;
    attachmentCount?: number;
    subtaskCount?: number;
    subtaskDone?: number;
    tags?: TaskTag[];
    assignees?: UserSummary[];
    updatedAt?: string;
    category?: string;
    area?: string;
    createdAt?: string;
    /**
     * Qué máquina la gobierna: `client` o `internal`.
     */
    flow?: string;
    git?: GitSummary;
    keys?: string[];
    /**
     * Who its open requests wait for: the «waiting on…» mark of the card.
     */
    waitingOn?: string[];
}

/**
 * Una vez concreta de una reunión, ya expandida por el servidor
 * (`MeetingOccurrence` en `meetings.store.ts`): la regla, con sus cambios de
 * hora, tiene una sola implementación y no es esta.
 */
export interface MeetingOccurrence {
    meetingId: string;
    title: string;
    spaceName?: string | null;
    timezone?: string;
    paused?: boolean;
    /**
     * El instante, RFC 3339.
     */
    at: string;
}

/**
 * What `GET /api/v1/me/brief` answers.
 */
export interface Brief {
    id: string;
    day: string;
    builtAt: string;
    seenAt?: string;
    counts: BriefCounts;
    sections: BriefSections;
}

/**
 * What a comment also leaves in the decisions of the project.
 */
export interface NewDecision {
    title: string;
    body: string;
    tag: string;
}

/**
 * What a system line of a group says. Mirrors `domain.DMGroupEvent`; who did
 * it is the author of the line. `action` stays a string: a newer server may
 * send one this version does not know.
 */
export interface GroupEvent {
    action?: string;
    people?: GroupPerson[];
    name?: string;
    previousName?: string;
}

/**
 * What came of asking, with the state it left: whoever waits for it does not
 * have to wait for the notice too.
 */
export interface LibraryAnswer {
    value: unknown;
    error: LibraryError | null;
    /**
     * How the last request went: its status, 0 if the server was not
     * reached, nothing if none was made.
     */
    reached: number | null;
    state: LibraryChange[];
}

/**
 * What has been read of a tab.
 */
export interface TabView<T> {
    rows: T[];
    hasMore: boolean;
}

/**
 * What is behind the list, whole: see `Comms::view`. `None` is what has not
 * arrived, which is not the same as nothing.
 */
export interface CommsView {
    unread: ChatUnread[] | null;
    conversations: DmSummary[] | null;
    latest: ChatLatest[] | null;
    following: string[] | null;
}

/**
 * What is in front of whoever looks, as the page tells it.
 */
export type CommsPlace = { on: "elsewhere" } | { on: "wall" } | { on: "conversation"; conversation: Conversation; orgId: string | null };

/**
 * What the public door gives to whoever was let in
 * (`domain.GuestEntryResponse`), and what they chose before coming in.
 */
export interface GuestEntry {
    url: string;
    token: string;
    identity: string;
    pass: string;
    title: string;
    /**
     * The signed link of the invitation.
     */
    inviteToken: string;
    /**
     * Whether they come in with the microphone open, and the camera on.
     */
    mic: boolean;
    camera: boolean;
}

/**
 * What the server answered. An error status is an answer too.
 */
export interface ReplyView {
    status: number;
    body: string;
}

/**
 * Where something lands relative to what it was dropped on.
 */
export type LibraryDrop = "before" | "after" | "inside";

/**
 * Which nodes have something written, for the tree and the index.
 */
export interface LibraryMarks {
    revision: number;
    orgId: string | null;
    marks: Record<string, unknown>;
}

/**
 * Which tasks point at a page or tab, section by section. A section with an
 * empty list is one no task covers.
 */
export interface DocCoverage {
    pageId?: string;
    tab?: string;
    title?: string;
    tasks?: CoverageTask[];
    sections?: CoverageSection[];
}

/**
 * Who is in. The access token goes along for uploads; the refresh token
 * never does.
 */
export interface SessionView {
    session: Session | null;
    accessToken: string | null;
}

/**
 * Why something asked was not done: the `code` a catalogue finds its phrase
 * by, and the phrase of the server for a code nobody knows.
 */
export interface AskError {
    code: string;
    status: number;
    message: string;
}

/**
 * Why something asked was not done: the `code` a catalogue finds its phrase
 * by, and the phrase of the server for a code nobody knows.
 */
export interface CallFailure {
    code: string;
    status: number;
    message: string;
}

/**
 * `platform`: su organización y el equipo de cac. `everyone`: todas.
 */
export type PostAudience = "everyone" | "platform";

/**
 * «Mi trabajo», entero: lo que la pantalla pinta.
 */
export interface MyWorkState {
    lens: WorkLens;
    scope: WorkScope | null;
    /**
     * De qué organización son las tareas cargadas, para que un evento pueda
     * pedir la misma lista otra vez.
     */
    orgId: string | null;
    includeClosed: boolean;
    tasks: OpenTask[];
    loading: boolean;
    error: string | null;
    /**
     * Lo que pidió la última carga buena. Con eso `ensure_loaded` sabe si lo
     * que hay ya responde a la pregunta.
     */
    loadedKey: string | null;
    /**
     * Today's brief, if the server built one (command-and-control-601).
     */
    brief: Brief | null;
}

/**
 * «Por atender», with what the page paints of it.
 */
export interface RequestsView {
    scope: RequestScope;
    open: AgentRequest[];
    closed: AgentRequest[];
    loaded: boolean;
    loading: boolean;
    failed: boolean;
    /**
     * How many wait for whoever looks, in this organization.
     */
    mineCount: number;
    elsewhere: RequestsElsewhere[];
}

export interface AnnouncementText {
    title: string;
    body: string;
}

export interface BriefCounts {
    due: number;
    staleHandoff: number;
    awaitingMe: number;
    blocked: number;
    basecampMine: number;
    basecampTeam: number;
    ciRed: number;
    reviews: number;
}

export interface BriefLine {
    orgId: string;
    taskId?: string;
    ref?: string;
    code?: string;
    class?: number;
    title: string;
    link?: string;
    who?: string;
    since?: string;
    due?: string;
    overdue?: boolean;
}

export interface BriefSections {
    due?: BriefLine[];
    staleHandoff?: BriefLine[];
    awaitingMe?: BriefLine[];
    blocked?: BriefLine[];
    basecampMine?: BriefLine[];
    basecampTeam?: BriefLine[];
    ciRed?: BriefLine[];
    reviews?: BriefLine[];
}

export interface CallListsState {
    /**
     * By channel: whether it has Recordings. Missing is not known yet.
     */
    canRecord: Record<string, boolean>;
    /**
     * By channel: what was recorded.
     */
    recordings: Record<string, Recording[]>;
    /**
     * The channels whose recordings are on their way.
     */
    loadingRecordings: string[];
    /**
     * By channel: its open calls with guests.
     */
    invites: Record<string, CallInvite[]>;
    /**
     * The organization the meetings and the agenda are of.
     */
    meetingsOrg: string | null;
    meetings: Meeting[];
    loadingMeetings: boolean;
    agenda: MeetingOccurrence[];
}

export interface ConnectionState {
    status: Connection;
    /**
     * Por qué se cayó, para un log: no es texto para enseñar.
     */
    detail: string | null;
    /**
     * El corte dura: es cuando se avisa. Reconectar es normal y rápido, y
     * un aviso en cada vuelta sería ruido; lo que hay que decir es que la
     * pantalla lleva un rato sin ponerse al día sola (`Config::stream_grace`).
     */
    lasting?: boolean;
    /**
     * Peticiones seguidas que no llegaron (`ConnectionBanner.tsx`): una sola
     * ya se reintenta sola, así que el aviso es desde `REQUESTS_FAILING_FROM`.
     */
    failures?: number;
    /**
     * El último motivo, para el aviso.
     */
    lastError?: string | null;
}

export interface CoverageSection {
    sectionId: string;
    heading?: string;
    level?: number;
    tasks?: CoverageTask[];
}

export interface CoverageTask {
    linkId: string;
    rel: string;
    taskId: string;
    ref?: string;
    title?: string;
    status?: string;
    changed?: boolean;
}

export interface LibraryDocument {
    revision: number;
    turn: number;
    owner: LibraryOwner | null;
    /**
     * As the server sent it: the document, its tabs, its decisions.
     */
    doc: unknown;
    loading: boolean;
}

export interface LibraryNotes {
    revision: number;
    turn: number;
    tree: NoteTreeItem[];
    loadingTree: boolean;
    error: LibraryError | null;
    activeId: string | null;
    /**
     * As the server sent it, with the text that is still waiting on top.
     */
    detail: unknown;
    loadingDetail: boolean;
    savedAt: number | null;
    pendingWrites: Record<string, PendingWrite>;
    conflictNotice: LibraryNoteConflict | null;
    trash: unknown[];
    loadingTrash: boolean;
}

export interface LibraryRepo {
    revision: number;
    turn: number;
    bySpace: Record<string, unknown>;
    open: unknown;
    /**
     * By GitHub address; `null` is one that is not there.
     */
    byUrl: Record<string, unknown>;
}

export interface ListHead {
    id: string;
    name: string;
}

export interface OpenListState {
    listId: string | null;
    board: ListBoardData | null;
    loading: boolean;
    error: string | null;
    /**
     * `error` whole: its code finds the phrase, its status says if it is the server.
     */
    failure: AskError | null;
}

export interface OrgsState {
    orgs: Organization[];
    currentOrgId: string | null;
    loading: boolean;
    error: string | null;
}

export interface RequestPerson {
    id?: string;
    name?: string;
}

export interface TaskState {
    /**
     * La tarea que está abierta, aunque todavía no haya llegado.
     */
    taskId: string | null;
    detail: TaskDetail | null;
    /**
     * Las columnas de su lista, en su orden.
     */
    statuses: StatusOption[];
    /**
     * Las etiquetas de su organización: las que se le pueden poner.
     */
    tags: TaskTag[];
    /**
     * El equipo de su organización: a quién se le puede dar.
     */
    team: UserSummary[];
    /**
     * Las identidades de agente que sus dueños, miembros de la organización,
     * ofrecen: a quién más se le puede dar.
     */
    agents: TaskAgent[];
    loading: boolean;
    error: string | null;
    /**
     * `error` whole: its code finds the phrase, its status says if it is the server.
     */
    failure?: AskError | null;
    /**
     * Si el detalle que no cargó quedó anotado como tarjeta en cac.
     */
    crash: Filed;
}

export interface TreeState {
    /**
     * Los espacios que se pintan: sin la sala general.
     */
    spaces: SpaceTree[];
    /**
     * De qué organización es lo cargado.
     */
    orgId: string | null;
    loading: boolean;
    error: string | null;
    /**
     * Qué nodos tienen documento, por su clave (`doc_key`).
     */
    docMarks?: Record<string, DocMark>;
    /**
     * Lo que alguien abrió (`true`) o cerró (`false`) a mano en esta
     * organización, por id de nodo. Lo demás sigue la regla de `tree_rows`.
     */
    decided?: Record<string, boolean>;
    /**
     * The organization's general room: a channel with no tasks, so it is not
     * among `spaces`. For whoever lists the channels from the tree.
     */
    general?: SpaceTree | null;
    /**
     * `error` whole: its code finds the phrase, its status says if it is the server.
     */
    failure?: AskError | null;
}

export interface WallComment {
    id?: string;
    postId?: string;
    authorId?: string;
    authorName?: string;
    body?: string;
    createdAt?: string;
    canDelete?: boolean;
    reactions?: ReactionSummary[];
    via?: string | null;
}

export type CallAsk = { ask: "joinChannel"; spaceId: string; orgId: string | null; spaceName: string | null } | { ask: "joinMeeting"; inviteId: string } | { ask: "joinAsGuest"; entry: GuestEntry } | { ask: "leave" } | { ask: "openStage" } | { ask: "closeStage" } | { ask: "toggleMic" } | { ask: "toggleDeaf" } | { ask: "toggleCamera" } | { ask: "toggleShare" } | { ask: "pickScreen"; source: ScreenSource } | { ask: "cancelPick" } | { ask: "setNoiseSuppression"; on: boolean } | { ask: "clearError" } | { ask: "clearMoved" } | { ask: "ring"; userId: string; name: string } | { ask: "cancelRing" } | { ask: "acceptRing"; ring: IncomingRing } | { ask: "declineRing"; ring: IncomingRing } | { ask: "watchOccupancy"; orgId: string } | { ask: "unwatchOccupancy" } | { ask: "admitGuest"; inviteId: string; guestId: string } | { ask: "rejectGuest"; inviteId: string; guestId: string } | { ask: "removeGuest"; identity: string } | { ask: "guestLink" } | { ask: "inviteFromCall"; title: string; ttlHours: number } | { ask: "openChat"; open: boolean } | { ask: "sendChat"; body: string } | { ask: "withdrawChat"; messageId: string } | { ask: "reactChat"; messageId: string; emoji: string; on: boolean } | { ask: "messages"; sessionId: string } | { ask: "startRecording" } | { ask: "stopRecording" } | { ask: "clearRecordingNote" } | { ask: "loadCanRecord"; spaceId: string } | { ask: "loadRecordings"; spaceId: string } | { ask: "deleteRecording"; spaceId: string; recordingId: string } | { ask: "loadInvites"; orgId: string; spaceId: string } | { ask: "createInvite"; orgId: string; spaceId: string; title: string; ttlHours: number } | { ask: "closeInvite"; inviteId: string } | { ask: "loadMeetings"; orgId: string } | { ask: "loadAgenda"; orgId: string; days: number } | { ask: "createMeeting"; orgId: string; draft: MeetingDraft } | { ask: "updateMeeting"; orgId: string; id: string; draft: MeetingDraft } | { ask: "pauseMeeting"; orgId: string; id: string; paused: boolean } | { ask: "deleteMeeting"; orgId: string; id: string } | { ask: "excludeFromMeeting"; orgId: string; id: string; userIds: string[] } | { ask: "dismissMeetingStart" } | { ask: "screenOpened" };

export type CoreEvent = { kind: "session"; state: SessionView } | { kind: "orgs"; state: OrgsState } | { kind: "myWork"; state: MyWorkState } | { kind: "library"; state: LibraryChange } | { kind: "tree"; state: TreeState } | { kind: "openList"; state: OpenListState } | { kind: "task"; state: TaskState } | { kind: "activity"; state: ActivityView | null } | { kind: "connection"; state: ConnectionState } | { kind: "comms"; state: CommsEvent } | { kind: "voice"; state: VoiceState } | { kind: "callLists"; state: CallListsState } | { kind: "server"; state: ServerEvent } | { kind: "orgs"; state: OrgsView } | { kind: "users"; state: UsersState } | { kind: "invitations"; state: InvitationsState } | { kind: "orgSkills"; state: OrgSkillsState };

export type DeployStatus = "queued" | "running" | "succeeded" | "failed" | "rolled_back" | "unknown";

export type LibraryOwnerKind = "space" | "folder" | "list";

export type NodeKind = "space" | "folder" | "list";

export type PostKind = "announcement" | "feedback";

export type RequestStatus = "open" | "answered" | "withdrawn";

export type ScopeKind = "space" | "folder" | "list";

export type TaskAsk = { ask: "loadTree"; orgId: string } | { ask: "createSpace"; name: string } | { ask: "openGeneralRoom" } | { ask: "createNode"; parent: NodeKind; parentId: string; kind: NodeKind; name: string } | { ask: "renameNode"; kind: NodeKind; id: string; name: string } | { ask: "setSpaceColor"; id: string; color: string } | { ask: "setSpaceKey"; id: string; key: string } | { ask: "deleteNode"; kind: NodeKind; id: string } | { ask: "stepNode"; kind: NodeKind; id: string; up: boolean } | { ask: "dropNode"; kind: NodeKind; id: string; targetKind: NodeKind; targetId: string; at: DropWhere } | { ask: "sortChildren"; kind: NodeKind; id: string } | { ask: "duplicateFolder"; id: string } | { ask: "moveToSpace"; kind: NodeKind; id: string; spaceId: string } | { ask: "channel"; kind: NodeKind; id: string } | { ask: "bindChannel"; kind: NodeKind; id: string; name: string; projectId: string } | { ask: "openChannel"; spaceId: string } | { ask: "updateChannel"; kind: NodeKind; id: string; rules: ChannelRules } | { ask: "rotateChannelKey"; kind: NodeKind; id: string } | { ask: "projects"; orgId: string } | { ask: "createProject"; orgId: string; name: string } | { ask: "updateProject"; id: string; patch: ProjectPatch } | { ask: "rotateProjectKey"; id: string } | { ask: "deleteProject"; id: string } | { ask: "selectList"; listId?: string | null } | { ask: "refreshBoard" } | { ask: "moveTask"; plan: MovePlan } | { ask: "dropOnStatus"; taskId: string; status: string } | { ask: "columns"; listId: string } | { ask: "setDueDay"; taskId: string; day?: string | null } | { ask: "openTask"; taskId: string } | { ask: "closeTask" } | { ask: "refreshTask" } | { ask: "createTask"; listId: string; task: NewTask } | { ask: "updateTask"; taskId: string; patch: TaskPatch } | { ask: "deleteTask"; taskId: string } | { ask: "addComment"; taskId: string; body: string; visibility?: string | null; decision?: NewDecision | null } | { ask: "editComment"; commentId: string; body: string } | { ask: "deleteComment"; commentId: string } | { ask: "deleteAttachment"; attachmentId: string } | { ask: "linkPullRequest"; url: string } | { ask: "createTag"; orgId: string; name: string; color: string } | { ask: "setTagColor"; id: string; color: string } | { ask: "people"; orgId: string } | { ask: "transitions" } | { ask: "openActivity"; orgId: string; filter: ActivityFilter } | { ask: "moreActivity" } | { ask: "collections" } | { ask: "collection"; id: string } | { ask: "createCollection"; name: string; orgId?: string | null } | { ask: "renameCollection"; id: string; name: string; description: string } | { ask: "deleteCollection"; id: string } | { ask: "saveCollection"; id: string; nodes: unknown[]; now: boolean } | { ask: "collectionShares"; id: string } | { ask: "shareCollection"; id: string; username: string; permission: string } | { ask: "unshareCollection"; id: string; userId: string };


/**
 * The core of this tab. One per page.
 */
export class CacCore {
    askOrg(ask: OrgAsk): Promise<unknown>;
    forgetTask(taskId: string): void;
    invitations(): InvitationsState;
    orgSkills(): OrgSkillsState;
    setDueLocal(taskId: string, dueAt?: string | null): string | undefined;
    users(): UsersState;
    free(): void;
    [Symbol.dispose](): void;
    activity(): ActivityView | null;
    askCall(ask: CallAsk): Promise<any>;
    /**
     * What it answers depends on what is asked; most answer `null`.
     */
    askTasks(ask: TaskAsk): Promise<unknown>;
    /**
     * What the engine heard in the room.
     */
    callEvent(event: VoiceEvent): void;
    callLists(): CallListsState;
    /**
     * Answers what only matters to whoever asked; the rest comes as
     * `CoreEvent`.
     */
    comms(action: CommsAction): Promise<unknown>;
    connection(): ConnectionState;
    /**
     * Only if what is there does not answer the question already.
     */
    ensureMyWork(orgId?: string | null): Promise<void>;
    /**
     * A core for someone from outside: nobody's session, and nothing of this
     * browser's read or written. Whoever has an account and opens an
     * invitation is, in that page, a guest.
     */
    static guest(base_url: string, on_event: (event: CoreEvent) => void): CacCore;
    /**
     * It never throws for what the server says: that comes in `error`, along
     * with the state it left.
     */
    libraryAsk(ask: LibraryAsk): Promise<LibraryAnswer>;
    library(): LibraryChange[];
    /**
     * Today's brief comes in the state of my work.
     */
    loadBrief(): Promise<void>;
    loadMyWork(orgId?: string | null): Promise<void>;
    loadOrgs(): Promise<void>;
    login(username: string, password: string): Promise<Session>;
    logout(): Promise<void>;
    markBriefSeen(day: string): Promise<void>;
    /**
     * Asks again who is in.
     */
    me(): Promise<Session>;
    myWork(): MyWorkState;
    /**
     * Starts with the session that was stored, if any, also the one of the web
     * app before the core: `session()` answers right away, before the first
     * paint.
     */
    constructor(baseUrl: string, onEvent: (event: CoreEvent) => void);
    openList(): OpenListState;
    /**
     * Opens the event stream and brings what someone who is in needs.
     */
    openWorkspace(): Promise<void>;
    orgs(): OrgsState;
    /**
     * A new access token, for whoever was refused one outside the core (an
     * upload): `refused` is that one. `undefined` if there is none to give,
     * also when it was of someone who is not in any more.
     */
    refresh(refused: string): Promise<string | undefined>;
    /**
     * Any call to the server, with the session on and renewed if it expired.
     * It is what lets each store move to the core on its own.
     */
    request(method: string, path: string, body: string | null | undefined, auth: boolean): Promise<ReplyView>;
    session(): SessionView;
    /**
     * The engine of this page. The same one for the whole page.
     */
    setCallEngine(engine: CallEngine): void;
    /**
     * Only which one is being looked at: whoever calls it brings what they
     * show of it. `false` if it is not one of theirs, as far as is known.
     */
    setCurrentOrg(orgId: string): boolean;
    setMyWorkIncludeClosed(on: boolean): void;
    setMyWorkLens(lens: WorkLens): void;
    setMyWorkScope(scope: WorkScope | null): void;
    setWatching(taskId: string, on: boolean): Promise<void>;
    /**
     * Someone came in some other way: an invitation, a changed password.
     */
    signIn(session: Session, accessToken: string, refreshToken: string): void;
    startStream(): void;
    stopStream(): void;
    /**
     * The same, and brings everything the core keeps of it. `false` if it is
     * not one of theirs, or something half written is holding it back.
     */
    switchOrg(orgId: string): Promise<boolean>;
    task(): TaskState;
    /**
     * What there is now of each piece, for whoever starts listening late.
     */
    tree(): TreeState;
    updateSession(session: Session): void;
    voice(): VoiceState;
}

export class IntoUnderlyingByteSource {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    cancel(): void;
    pull(controller: ReadableByteStreamController): Promise<any>;
    start(controller: ReadableByteStreamController): void;
    readonly autoAllocateChunkSize: number;
    readonly type: ReadableStreamType;
}

export class IntoUnderlyingSink {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    abort(reason: any): Promise<any>;
    close(): Promise<any>;
    write(chunk: any): Promise<any>;
}

export class IntoUnderlyingSource {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    cancel(): void;
    pull(controller: ReadableStreamDefaultController): Promise<any>;
}

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_caccore_free: (a: number, b: number) => void;
    readonly __wbg_intounderlyingbytesource_free: (a: number, b: number) => void;
    readonly __wbg_intounderlyingsink_free: (a: number, b: number) => void;
    readonly __wbg_intounderlyingsource_free: (a: number, b: number) => void;
    readonly caccore_activity: (a: number) => any;
    readonly caccore_askCall: (a: number, b: any) => any;
    readonly caccore_askTasks: (a: number, b: any) => any;
    readonly caccore_callEvent: (a: number, b: any) => [number, number];
    readonly caccore_callLists: (a: number) => any;
    readonly caccore_comms: (a: number, b: any) => any;
    readonly caccore_connection: (a: number) => any;
    readonly caccore_ensureMyWork: (a: number, b: number, c: number) => any;
    readonly caccore_guest: (a: number, b: number, c: any) => [number, number, number];
    readonly caccore_library: (a: number) => any;
    readonly caccore_libraryAsk: (a: number, b: any) => any;
    readonly caccore_loadBrief: (a: number) => any;
    readonly caccore_loadMyWork: (a: number, b: number, c: number) => any;
    readonly caccore_loadOrgs: (a: number) => any;
    readonly caccore_login: (a: number, b: number, c: number, d: number, e: number) => any;
    readonly caccore_logout: (a: number) => any;
    readonly caccore_markBriefSeen: (a: number, b: number, c: number) => any;
    readonly caccore_me: (a: number) => any;
    readonly caccore_myWork: (a: number) => any;
    readonly caccore_new: (a: number, b: number, c: any) => [number, number, number];
    readonly caccore_openList: (a: number) => any;
    readonly caccore_openWorkspace: (a: number) => any;
    readonly caccore_orgs: (a: number) => any;
    readonly caccore_refresh: (a: number, b: number, c: number) => any;
    readonly caccore_request: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly caccore_session: (a: number) => any;
    readonly caccore_setCallEngine: (a: number, b: any) => void;
    readonly caccore_setCurrentOrg: (a: number, b: number, c: number) => number;
    readonly caccore_setMyWorkIncludeClosed: (a: number, b: number) => void;
    readonly caccore_setMyWorkLens: (a: number, b: any) => [number, number];
    readonly caccore_setMyWorkScope: (a: number, b: any) => [number, number];
    readonly caccore_setWatching: (a: number, b: number, c: number, d: number) => any;
    readonly caccore_signIn: (a: number, b: any, c: number, d: number, e: number, f: number) => [number, number];
    readonly caccore_startStream: (a: number) => void;
    readonly caccore_stopStream: (a: number) => void;
    readonly caccore_switchOrg: (a: number, b: number, c: number) => any;
    readonly caccore_task: (a: number) => any;
    readonly caccore_tree: (a: number) => any;
    readonly caccore_updateSession: (a: number, b: any) => [number, number];
    readonly caccore_voice: (a: number) => any;
    readonly intounderlyingbytesource_autoAllocateChunkSize: (a: number) => number;
    readonly intounderlyingbytesource_cancel: (a: number) => void;
    readonly intounderlyingbytesource_pull: (a: number, b: any) => any;
    readonly intounderlyingbytesource_start: (a: number, b: any) => void;
    readonly intounderlyingbytesource_type: (a: number) => number;
    readonly intounderlyingsink_abort: (a: number, b: any) => any;
    readonly intounderlyingsink_close: (a: number) => any;
    readonly intounderlyingsink_write: (a: number, b: any) => any;
    readonly intounderlyingsource_cancel: (a: number) => void;
    readonly intounderlyingsource_pull: (a: number, b: any) => any;
    readonly wasm_bindgen___convert__closures_____invoke___js_sys___Function_fn_wasm_bindgen___JsValue_____wasm_bindgen___sys__Undefined___js_sys___Function_fn_wasm_bindgen___JsValue_____wasm_bindgen___sys__Undefined_______true_: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen___convert__closures_____invoke___wasm_bindgen___JsValue__core___result__Result_____wasm_bindgen___JsError___true_: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen___convert__closures_____invoke___wasm_bindgen___JsValue______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen___convert__closures_____invoke___web_sys___features__gen_StorageEvent__StorageEvent______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen___convert__closures_____invoke___js_sys___Promise__true_: (a: number, b: number) => any;
    readonly wasm_bindgen___convert__closures_____invoke_______true_: (a: number, b: number) => void;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_destroy_closure: (a: number, b: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;

/**
 * A same-org active decision resolved when rendering a skill.
 */
export interface OrgSkillDecisionRef {
    id?: string;
    resolvedFromId?: string;
    title?: string;
    body?: string;
    decidedAt?: string;
    superseded?: boolean;
}

/**
 * A text file under `scripts/` or `references/` bundled with an organization skill.
 */
export interface OrgSkillFile {
    path?: string;
    content?: string;
}

/**
 * Alguien de la organización. Espejo de `domain.MemberResponse`.
 */
export interface OrgMember {
    userId: string;
    username: string;
    name?: string | null;
    email?: string | null;
    role: string;
    lastSeenAt?: string | null;
    /**
     * Dada de alta por correo y sin terminar el registro: su usuario es
     * provisional y no se enseña.
     */
    setupPending?: boolean;
}

/**
 * Alguien de la plataforma, para invitarlo.
 */
export interface PersonHit {
    id: string;
    username: string;
}

/**
 * Decision search hit candidate for linking into a skill.
 */
export interface OrgSkillDecisionCandidate {
    id?: string;
    title?: string;
    place?: string | null;
}

/**
 * Full organization skill detail returned by `GET /api/v1/orgs/{orgId}/skills/{slugOrId}`.
 */
export interface OrgSkillDetail {
    id?: string;
    orgId?: string;
    spaceId?: string;
    slug?: string;
    name?: string;
    description?: string;
    body?: string;
    enabled?: boolean;
    version?: number;
    effectiveVersion?: number;
    renderedMarkdown?: string;
    renderedSha256?: string;
    decisionIds?: string[];
    resolvedDecisions?: OrgSkillDecisionRef[];
    files?: OrgSkillFile[];
    versions?: OrgSkillVersionSummary[];
    createdById?: string;
    updatedById?: string;
    createdAt?: string;
    updatedAt?: string;
}

/**
 * La ficha de un espacio en la pestaña Espacios.
 */
export interface SpaceCard {
    id: string;
    name: string;
    color: string;
    tasks: number;
    open: number;
    access: SpaceAccess;
    /**
     * Quienes cargan trabajo abierto, hasta cuatro.
     */
    people: SpaceFace[];
    /**
     * Cuántos más hay que no caben.
     */
    more: number;
}

/**
 * La identidad con que habla un token (`domain.TokenAgent`).
 */
export interface TokenAgent {
    name?: string;
}

/**
 * Las invitaciones que esperan a quien mira.
 */
export interface InvitationsState {
    pending: Invitation[];
    loading: boolean;
}

/**
 * Lightweight metadata for a version snapshot in skill history.
 */
export interface OrgSkillVersionSummary {
    id?: string;
    version?: number;
    renderedSha256?: string;
    changeNote?: string;
    createdById?: string;
    createdByName?: string;
    createdAt?: string;
}

/**
 * Lo escrito al editar. Una contraseña vacía no se cambia.
 */
export interface EditUserForm {
    name?: string;
    email?: string;
    password?: string;
    isSuperadmin?: boolean;
}

/**
 * Lo escrito en el alta.
 */
export interface NewUserForm {
    username?: string;
    password?: string;
    name?: string;
    email?: string;
    isSuperadmin?: boolean;
}

/**
 * Lo que cambia en un repo; lo que no se nombra se queda como estaba.
 */
export interface RepoChange {
    spaceId?: string | null;
    bareRefs?: boolean | null;
    showDocs?: boolean | null;
}

/**
 * Lo que contesta dar de alta por correo, o reenviar su enlace.
 */
export interface AccountLink {
    /**
     * `created`: cuenta nueva; `invited`: el correo ya tenía cuenta.
     */
    status?: string;
    userId?: string;
    emailSent?: boolean;
    /**
     * Sólo si el correo no salió: el enlace para pasarlo a mano.
     */
    link?: string | null;
}

/**
 * Lo que ya mordió en un servidor, sin cuerpo.
 */
export interface IncidentSummary {
    id: string;
    title: string;
    /**
     * `open` o `fixed`.
     */
    status: string;
    servers?: IncidentServerRef[];
    areas?: string[];
    recordedAt: string;
    fixedAt?: string | null;
}

/**
 * One signed-in device.
 */
export interface DeviceSession {
    id: string;
    kind?: string;
    deviceName?: string;
    deviceOs?: string;
    version?: string;
    signedInAt: string;
    lastUsedAt: string;
    current?: boolean;
}

/**
 * Organization skill summary returned by `GET /api/v1/orgs/{orgId}/skills`.
 */
export interface OrgSkillSummary {
    id?: string;
    orgId?: string;
    spaceId?: string;
    slug?: string;
    name?: string;
    description?: string;
    enabled?: boolean;
    version?: number;
    renderedSha256?: string;
    decisionIds?: string[];
    resolvedDecisions?: OrgSkillDecisionRef[];
    fileCount?: number;
    latestVersion?: OrgSkillVersionSummary | null;
    updatedAt?: string;
    createdAt?: string;
}

/**
 * Payload for creating or updating an organization skill.
 */
export interface OrgSkillInput {
    slug?: string;
    name?: string;
    description?: string;
    body?: string;
    spaceId?: string;
    decisionIds?: string[];
    files?: OrgSkillFile[];
    enabled?: boolean;
    changeNote?: string;
}

/**
 * Quién ve un espacio.
 */
export type SpaceAccess = { kind: "wholeOrg" } | { kind: "client"; name: string } | { kind: "partly" };

/**
 * Qué grupo es, para que quien pinta le ponga su icono.
 */
export type SearchKind = "tasks" | "docs" | "channels" | "dms" | "notes" | "people";

/**
 * Shared organization skills state emitted to listeners on every change.
 */
export interface OrgSkillsState {
    orgId: string | null;
    skills: OrgSkillSummary[];
    loading: boolean;
    error: string | null;
    selectedSlug: string | null;
    selectedVersion: number | null;
    detail: OrgSkillDetail | null;
    detailLoading: boolean;
    detailError: string | null;
}

/**
 * The organizations as a screen needs them, with what may be done in each.
 */
export interface OrgsView extends OrgsState {
    rights: Record<string, OrgRights>;
}

/**
 * The same, with what is said of it.
 */
export interface DeviceRow extends DeviceSession {
    title: string;
    details: string;
}

/**
 * Un cambio en la organización: lo que no se nombra no se toca.
 */
export interface OrgPatch {
    name?: string | null;
    domain?: string | null;
    defaultInviteRole?: string | null;
    clientsSeeOnlyTheirSpace?: boolean | null;
    guestsCanUseDevTools?: boolean | null;
    doneNeedsSubtasksDone?: boolean | null;
    timezone?: string | null;
}

/**
 * Un commit que arregla (o causó) un incidente.
 */
export interface IncidentCommit {
    sha: string;
    url?: string | null;
    title?: string | null;
}

/**
 * Un incidente entero, tal como lo manda `GET /api/v1/incidents/{id}`.
 */
export interface IncidentDetail {
    body?: string;
    commits?: IncidentCommit[];
    /**
     * La prueba que lo guarda, como se busca en el repo.
     */
    guards?: string[];
    via?: string | null;
    authorName?: string | null;
    createdAt?: string;
    originRef?: string | null;
}

/**
 * Un repo de una instalación. `space_id` vacío es «sin enlazar»: no comenta
 * nada.
 */
export interface GitHubRepo {
    id: string;
    fullName?: string;
    spaceId?: string;
    bareRefs?: boolean;
    /**
     * Si sus .md salen en Documentación, bajo su espacio.
     */
    showDocs?: boolean;
    docsSyncedAt?: string | null;
    /**
     * `ok`, `truncated` o `error`; vacío, nunca.
     */
    docsState?: string;
}

/**
 * Un token personal ya creado, como lo lista el servidor: sin su valor, que
 * el servidor no guarda. `preview` es el comienzo que enseña para reconocerlo.
 */
export interface PersonalToken {
    id?: string;
    name?: string;
    preview?: string;
    scopes?: string[];
    createdAt?: string;
    lastUsedAt?: string | null;
    expiresAt?: string | null;
    agent?: TokenAgent | null;
}

/**
 * Un trozo de un fragmento: lo encontrado va resaltado.
 */
export interface SnippetPart {
    text: string;
    found: boolean;
}

/**
 * Una cara en la ficha de un espacio.
 */
export interface SpaceFace {
    initials: string;
    username: string;
}

/**
 * Una instalación de la GitHub App atada a esta organización.
 */
export interface GitHubInstallation {
    id: string;
    installationId: number;
    accountLogin?: string;
}

/**
 * Una instalación que llegó por el webhook y ninguna organización ató: sólo
 * la ve un superadmin en persona.
 */
export interface GitHubUnbound {
    installationId: number;
    accountLogin?: string;
    repos?: string[];
}

/**
 * Una invitación, vista desde la organización (con `invited_user` y su
 * caducidad) o desde quien la recibe. Espejo de `domain.InvitationResponse`.
 */
export interface Invitation {
    id: string;
    orgId?: string;
    orgName?: string;
    role: string;
    status?: string;
    invitedBy?: string;
    invitedUser?: string | null;
    createdAt?: string;
    expiresAt?: string | null;
}

/**
 * Una persona de la plataforma (`domain.UserResponse`).
 */
export interface AdminUser {
    id?: string;
    username?: string;
    email?: string;
    name?: string;
    isSuperadmin?: boolean;
    createdAt?: string;
}

/**
 * What whoever is in may do in one organization.
 */
export interface OrgRights {
    manage: boolean;
    writeSkills: boolean;
    delete: boolean;
    /**
     * The parts of its screen that are for them.
     */
    tabs: string[];
}

export interface GitHubStatus {
    /**
     * Si el servidor tiene la App puesta. Sin ella no hay nada que conectar.
     */
    configured?: boolean;
    installations?: GitHubInstallation[];
    repos?: GitHubRepo[];
    unbound?: GitHubUnbound[];
}

export interface IncidentServerRef {
    id: string;
    name: string;
}

export interface Passkey {
    id: string;
    name?: string;
    createdAt?: string;
    lastUsedAt?: string;
}

export interface SearchRow {
    /**
     * Por el enlace y no por el id: dos pestañas del mismo documento
     * comparten id y son dos aciertos.
     */
    key: string;
    title: string;
    place: string;
    snippet: SnippetPart[];
    link: string;
    orgId: string | null;
}

export interface SearchSection {
    kind: SearchKind;
    label: string;
    rows: SearchRow[];
}

export interface UsersState {
    users: AdminUser[];
    loading: boolean;
    loaded: boolean;
    error: string | null;
}

export type OrgAsk = { ask: "loadOrgs" } | { ask: "lookAtOrg"; orgId: string } | { ask: "rememberedOrg"; orgId: string } | { ask: "reloadMembership" } | { ask: "createOrg"; name: string } | { ask: "saveOrg"; orgId: string; patch: OrgPatch } | { ask: "deleteOrg"; orgId: string } | { ask: "members"; orgId: string } | { ask: "roster"; orgId: string } | { ask: "addOrInvite"; orgId: string; userId: string; role: string } | { ask: "setMemberRole"; orgId: string; userId: string; role: string } | { ask: "removeMember"; orgId: string; userId: string } | { ask: "sentInvitations"; orgId: string } | { ask: "invite"; orgId: string; userId: string; role: string } | { ask: "resendInvitation"; orgId: string; invitationId: string } | { ask: "revokeInvitation"; orgId: string; invitationId: string } | { ask: "createAccount"; orgId: string; name: string; email: string; role: string } | { ask: "resendAccountLink"; orgId: string; userId: string } | { ask: "loadInvitations" } | { ask: "acceptInvitation"; id: string } | { ask: "declineInvitation"; id: string } | { ask: "loadUsers" } | { ask: "createUser"; form: NewUserForm } | { ask: "editUser"; id: string; form: EditUserForm } | { ask: "deleteUser"; id: string } | { ask: "searchPeople"; query: string; orgId?: string | null } | { ask: "loadSkills"; orgId: string } | { ask: "loadSkill"; orgId: string; slug: string; version?: number | null } | { ask: "createSkill"; orgId: string; input: OrgSkillInput } | { ask: "updateSkill"; orgId: string; id: string; input: OrgSkillInput } | { ask: "enableSkill"; orgId: string; id: string; on: boolean } | { ask: "deleteSkill"; orgId: string; id: string } | { ask: "skillSlug"; name: string } | { ask: "searchDecisions"; orgId: string; query: string } | { ask: "gitHub"; orgId: string } | { ask: "gitHubLink"; orgId: string } | { ask: "updateRepo"; orgId: string; repo: GitHubRepo; change: RepoChange } | { ask: "adoptInstallation"; orgId: string; installationId: number } | { ask: "syncRepoDocs"; orgId: string; repoId: string } | { ask: "spaceCards"; spaces: unknown[]; projects: unknown[] } | { ask: "updateProfile"; name: string; email: string } | { ask: "changePassword"; current: string; next: string } | { ask: "setLanguage"; tag: string } | { ask: "forgotPassword"; login: string; locale: string } | { ask: "devices"; locale: string } | { ask: "closeDevice"; id: string } | { ask: "closeOtherDevices" } | { ask: "tokens" } | { ask: "createToken"; name: string; scopes: string[] } | { ask: "setTokenScopes"; id: string; scopes: string[] } | { ask: "revokeToken"; id: string } | { ask: "passkeys" } | { ask: "passkeyProofOptions" } | { ask: "passkeyAddOptions"; proof: unknown } | { ask: "addPasskey"; answer: unknown; name: string } | { ask: "renamePasskey"; id: string; name: string } | { ask: "removePasskey"; id: string; proof: unknown } | { ask: "pushKey" } | { ask: "savePush"; subscription: unknown } | { ask: "dropPush"; endpoint: string } | { ask: "search"; query: string; locale: string; groups?: boolean } | { ask: "nodeIncidents"; node: string } | { ask: "serverIncidents"; serverId: string } | { ask: "incident"; id: string };
