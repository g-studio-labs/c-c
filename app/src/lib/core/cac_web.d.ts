/* tslint:disable */
/* eslint-disable */
/**
 * The `ReadableStreamType` enum.
 *
 * *This API requires the following crate features to be activated: `ReadableStreamType`*
 */

export type ReadableStreamType = "bytes";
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
 * Cuántos hay de una conversación en **toda** la bandeja.
 */
export interface GroupTally {
    key?: string;
    label?: string;
    total?: number;
    unread?: number;
}

/**
 * De quién se miran.
 */
export type RequestScope = "mine" | "team";

/**
 * Each piece of it, whole, every time it changes.
 */
export type CommsEvent = { piece: "lists"; state: CommsView } | { piece: "thread"; state: ThreadState } | { piece: "inbox"; state: InboxState } | { piece: "wall"; state: WallState } | { piece: "requests"; state: RequestsView } | { piece: "announce"; state: AnnouncementView };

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
 * En qué está la conexión con el servidor.
 */
export type Connection = "idle" | "connecting" | "open" | "down";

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
 * Lo que contesta el servidor (`domain.NotificationFeed`).
 */
export interface InboxFeed {
    items?: InboxItem[];
    unread?: number;
    groups?: GroupTally[];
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
 * Lo que se escribe en «Publicar».
 */
export interface NewPost {
    announce: boolean;
    audience: PostAudience;
    title: string;
    body: string;
}

/**
 * Lo que se pulsó, antes de volverlo respuesta.
 */
export type AnswerDraft = { kind: "approve"; edited: string | null; original: string } | { kind: "reject"; reason: string } | { kind: "works"; note: string; screenshotUrl: string } | { kind: "fails"; note: string; screenshotUrl: string } | { kind: "choose"; option: string; note: string } | { kind: "done"; note: string; output: string };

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
 * Los pedidos abiertos que te esperan en una organización que no se mira.
 */
export interface RequestsElsewhere {
    orgId: string;
    orgName: string;
    count: number;
}

/**
 * Por qué se avisa. El orden es el peso: en una tanda gana el primero.
 */
export type NoticeKind = "Mention" | "Reply" | "Direct" | "ChannelMessage";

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
 * Qué se le pide a la persona.
 */
export type RequestKind = "approve_message" | "test" | "decide" | "run" | "obtain" | "unknown";

/**
 * Somebody named in a [`GroupEvent`], as they were called then.
 */
export interface GroupPerson {
    id?: string;
    name?: string;
}

/**
 * The tabs of a channel that are read by pages.
 */
export type PageTab = "media" | "links" | "search";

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
 * What the server answered. An error status is an answer too.
 */
export interface ReplyView {
    status: number;
    body: string;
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

export type CoreEvent = { kind: "session"; state: SessionView } | { kind: "orgs"; state: OrgsState } | { kind: "myWork"; state: MyWorkState } | { kind: "connection"; state: ConnectionState } | { kind: "comms"; state: CommsEvent } | { kind: "server"; state: ServerEvent };

export type PostKind = "announcement" | "feedback";

export type RequestStatus = "open" | "answered" | "withdrawn";

export type ScopeKind = "space" | "folder" | "list";


/**
 * The core of this tab. One per page.
 */
export class CacCore {
    free(): void;
    [Symbol.dispose](): void;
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
    forgetTask(taskId: string): void;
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
     * Only which one is being looked at: whoever calls it brings what they
     * show of it. `false` if it is not one of theirs, as far as is known.
     */
    setCurrentOrg(orgId: string): boolean;
    /**
     * Paints a new due date before the server answers; gives back the one
     * there was, to undo it.
     */
    setDueLocal(taskId: string, dueAt?: string | null): string | undefined;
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
    updateSession(session: Session): void;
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
    readonly caccore_comms: (a: number, b: any) => any;
    readonly caccore_connection: (a: number) => any;
    readonly caccore_ensureMyWork: (a: number, b: number, c: number) => any;
    readonly caccore_forgetTask: (a: number, b: number, c: number) => void;
    readonly caccore_loadBrief: (a: number) => any;
    readonly caccore_loadMyWork: (a: number, b: number, c: number) => any;
    readonly caccore_loadOrgs: (a: number) => any;
    readonly caccore_login: (a: number, b: number, c: number, d: number, e: number) => any;
    readonly caccore_logout: (a: number) => any;
    readonly caccore_markBriefSeen: (a: number, b: number, c: number) => any;
    readonly caccore_me: (a: number) => any;
    readonly caccore_myWork: (a: number) => any;
    readonly caccore_new: (a: number, b: number, c: any) => [number, number, number];
    readonly caccore_openWorkspace: (a: number) => any;
    readonly caccore_orgs: (a: number) => any;
    readonly caccore_refresh: (a: number, b: number, c: number) => any;
    readonly caccore_request: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly caccore_session: (a: number) => any;
    readonly caccore_setCurrentOrg: (a: number, b: number, c: number) => number;
    readonly caccore_setDueLocal: (a: number, b: number, c: number, d: number, e: number) => [number, number];
    readonly caccore_setMyWorkIncludeClosed: (a: number, b: number) => void;
    readonly caccore_setMyWorkLens: (a: number, b: any) => [number, number];
    readonly caccore_setMyWorkScope: (a: number, b: any) => [number, number];
    readonly caccore_setWatching: (a: number, b: number, c: number, d: number) => any;
    readonly caccore_signIn: (a: number, b: any, c: number, d: number, e: number, f: number) => [number, number];
    readonly caccore_startStream: (a: number) => void;
    readonly caccore_stopStream: (a: number) => void;
    readonly caccore_switchOrg: (a: number, b: number, c: number) => any;
    readonly caccore_updateSession: (a: number, b: any) => [number, number];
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
    readonly wasm_bindgen_846ad86bc64749bf___convert__closures_____invoke___js_sys_316b2ab9875ea45d___Function_fn_wasm_bindgen_846ad86bc64749bf___JsValue_____wasm_bindgen_846ad86bc64749bf___sys__Undefined___js_sys_316b2ab9875ea45d___Function_fn_wasm_bindgen_846ad86bc64749bf___JsValue_____wasm_bindgen_846ad86bc64749bf___sys__Undefined_______true_: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen_846ad86bc64749bf___convert__closures_____invoke___wasm_bindgen_846ad86bc64749bf___JsValue__core_d941ad8722425d2e___result__Result_____wasm_bindgen_846ad86bc64749bf___JsError___true_: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_846ad86bc64749bf___convert__closures_____invoke___wasm_bindgen_846ad86bc64749bf___JsValue______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_846ad86bc64749bf___convert__closures_____invoke___web_sys_98c77c7dcb5f426e___features__gen_StorageEvent__StorageEvent______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_846ad86bc64749bf___convert__closures_____invoke___js_sys_316b2ab9875ea45d___Promise__true_: (a: number, b: number) => any;
    readonly wasm_bindgen_846ad86bc64749bf___convert__closures_____invoke_______true_: (a: number, b: number) => void;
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
