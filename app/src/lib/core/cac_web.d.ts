/* tslint:disable */
/* eslint-disable */
/**
 * The `ReadableStreamType` enum.
 *
 * *This API requires the following crate features to be activated: `ReadableStreamType`*
 */

export type ReadableStreamType = "bytes";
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
 * Cómo fue el fichado de una tarjeta.
 */
export type Filed = "No" | "Filing" | "Done" | "Failed";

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
 * En qué está la conexión con el servidor.
 */
export type Connection = "idle" | "connecting" | "open" | "down";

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
 * Lo que contesta `GET /api/v1/task-lists/{id}/board`.
 */
export interface ListBoardData {
    list: ListHead;
    statuses?: TaskStatus[];
    tasks?: TaskCard[];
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
 * What the server answered. An error status is an answer too.
 */
export interface ReplyView {
    status: number;
    body: string;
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

export type CoreEvent = { kind: "session"; state: SessionView } | { kind: "orgs"; state: OrgsState } | { kind: "myWork"; state: MyWorkState } | { kind: "tree"; state: TreeState } | { kind: "openList"; state: OpenListState } | { kind: "task"; state: TaskState } | { kind: "activity"; state: ActivityView | null } | { kind: "connection"; state: ConnectionState } | { kind: "server"; state: ServerEvent } | { kind: "library"; state: LibraryChange };

export type DeployStatus = "queued" | "running" | "succeeded" | "failed" | "rolled_back" | "unknown";

export type NodeKind = "space" | "folder" | "list";

export type ScopeKind = "space" | "folder" | "list";

export type TaskAsk = { ask: "loadTree"; orgId: string } | { ask: "createSpace"; name: string } | { ask: "openGeneralRoom" } | { ask: "createNode"; parent: NodeKind; parentId: string; kind: NodeKind; name: string } | { ask: "renameNode"; kind: NodeKind; id: string; name: string } | { ask: "setSpaceColor"; id: string; color: string } | { ask: "setSpaceKey"; id: string; key: string } | { ask: "deleteNode"; kind: NodeKind; id: string } | { ask: "stepNode"; kind: NodeKind; id: string; up: boolean } | { ask: "dropNode"; kind: NodeKind; id: string; targetKind: NodeKind; targetId: string; at: DropWhere } | { ask: "sortChildren"; kind: NodeKind; id: string } | { ask: "duplicateFolder"; id: string } | { ask: "moveToSpace"; kind: NodeKind; id: string; spaceId: string } | { ask: "channel"; kind: NodeKind; id: string } | { ask: "bindChannel"; kind: NodeKind; id: string; name: string; projectId: string } | { ask: "openChannel"; spaceId: string } | { ask: "updateChannel"; kind: NodeKind; id: string; rules: ChannelRules } | { ask: "rotateChannelKey"; kind: NodeKind; id: string } | { ask: "projects"; orgId: string } | { ask: "createProject"; orgId: string; name: string } | { ask: "updateProject"; id: string; patch: ProjectPatch } | { ask: "rotateProjectKey"; id: string } | { ask: "deleteProject"; id: string } | { ask: "selectList"; listId?: string | null } | { ask: "refreshBoard" } | { ask: "moveTask"; plan: MovePlan } | { ask: "dropOnStatus"; taskId: string; status: string } | { ask: "columns"; listId: string } | { ask: "setDueDay"; taskId: string; day?: string | null } | { ask: "openTask"; taskId: string } | { ask: "closeTask" } | { ask: "refreshTask" } | { ask: "createTask"; listId: string; task: NewTask } | { ask: "updateTask"; taskId: string; patch: TaskPatch } | { ask: "deleteTask"; taskId: string } | { ask: "addComment"; taskId: string; body: string; visibility?: string | null; decision?: NewDecision | null } | { ask: "editComment"; commentId: string; body: string } | { ask: "deleteComment"; commentId: string } | { ask: "deleteAttachment"; attachmentId: string } | { ask: "linkPullRequest"; url: string } | { ask: "createTag"; orgId: string; name: string; color: string } | { ask: "setTagColor"; id: string; color: string } | { ask: "people"; orgId: string } | { ask: "transitions" } | { ask: "openActivity"; orgId: string; filter: ActivityFilter } | { ask: "moreActivity" } | { ask: "collections" } | { ask: "collection"; id: string } | { ask: "createCollection"; name: string; orgId?: string | null } | { ask: "renameCollection"; id: string; name: string; description: string } | { ask: "deleteCollection"; id: string } | { ask: "saveCollection"; id: string; nodes: unknown[]; now: boolean } | { ask: "collectionShares"; id: string } | { ask: "shareCollection"; id: string; username: string; permission: string } | { ask: "unshareCollection"; id: string; userId: string } | { ask: "heard"; event: string; data: string } | { ask: "caughtUp" };


/**
 * The core of this tab. One per page.
 */
export class CacCore {
    libraryAsk(ask: LibraryAsk): Promise<LibraryAnswer>;
    library(): LibraryChange[];
    free(): void;
    [Symbol.dispose](): void;
    activity(): ActivityView | null;
    /**
     * What it answers depends on what is asked; most answer `null`.
     */
    askTasks(ask: TaskAsk): Promise<unknown>;
    connection(): ConnectionState;
    /**
     * Only if what is there does not answer the question already.
     */
    ensureMyWork(orgId?: string | null): Promise<void>;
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
    readonly caccore_askTasks: (a: number, b: any) => any;
    readonly caccore_connection: (a: number) => any;
    readonly caccore_ensureMyWork: (a: number, b: number, c: number) => any;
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

/**
 * A failure with its `code`, which is what a screen can tell apart.
 */
export interface LibraryError {
    code: string;
    status: number;
    message: string;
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
 * Everything that can be asked for.
 *
 * `turn` goes with what changes what is being looked at. The screen shows
 * that at once and numbers it; the state says which number it already counts
 * with, so that one told from before does not take the screen back.
 */
export type LibraryAsk = { ask: "loadNotes" } | { ask: "openNote"; id: string; turn: number } | { ask: "closeNote"; turn: number } | { ask: "createNote"; parentId: string | null; title: string } | { ask: "renameNote"; id: string; title: string } | { ask: "toggleNoteFavorite"; id: string } | { ask: "saveNote"; id: string; body: string; from: string | null; turn: number } | { ask: "drainNotes" } | { ask: "dismissNoteConflict" } | { ask: "deleteNote"; id: string } | { ask: "loadNoteTrash" } | { ask: "restoreNote"; id: string } | { ask: "purgeNote"; id: string } | { ask: "emptyNoteTrash" } | { ask: "dropNote"; id: string; target: string; at: LibraryDrop } | { ask: "stepNote"; id: string; up: boolean } | { ask: "findNotes"; query: string } | { ask: "adoptNotes"; record: unknown } | { ask: "loadDocMarks"; orgId: string } | { ask: "openDoc"; owner: LibraryOwner; turn: number } | { ask: "closeDoc"; turn: number } | { ask: "patchDoc"; owner: LibraryOwner; fields: unknown } | { ask: "saveDocTab"; owner: LibraryOwner; tab: string; body: string; baseHash: string | null } | { ask: "appendToDocTab"; owner: LibraryOwner; tab: string; text: string } | { ask: "addDecision"; owner: LibraryOwner; decision: unknown } | { ask: "linkDecision"; decisionId: string; taskIds: string[]; sectionIds: string[] } | { ask: "unlinkDecision"; decisionId: string; linkId: string } | { ask: "docTabVersions"; owner: LibraryOwner; tab: string } | { ask: "restoreDocTab"; owner: LibraryOwner; versionId: string } | { ask: "findDocSections"; orgId: string; query: string } | { ask: "findDocs"; orgId: string | null; query: string } | { ask: "findDocPages"; orgId: string; query: string } | { ask: "loadPages"; owner: LibraryOwner } | { ask: "peekPages"; owner: LibraryOwner } | { ask: "enterPages"; owner: LibraryOwner; turn: number } | { ask: "leavePages"; turn: number } | { ask: "openPage"; owner: LibraryOwner; pageId: string; turn: number } | { ask: "closePage"; turn: number } | { ask: "createPage"; owner: LibraryOwner; parentId: string | null; title: string } | { ask: "savePage"; owner: LibraryOwner; pageId: string; title: string | null; body: string | null; baseHash: string | null } | { ask: "movePage"; owner: LibraryOwner; pageId: string; to: LibraryMove } | { ask: "dropPage"; owner: LibraryOwner; pageId: string; target: string; at: LibraryDrop } | { ask: "trashPage"; owner: LibraryOwner; pageId: string } | { ask: "loadPageTrash"; owner: LibraryOwner } | { ask: "restorePage"; owner: LibraryOwner; pageId: string } | { ask: "pageVersions"; owner: LibraryOwner; pageId: string } | { ask: "restorePageVersion"; owner: LibraryOwner; pageId: string; versionId: string } | { ask: "loadRepoDocs"; spaceId: string; force: boolean } | { ask: "openRepoDoc"; id: string; turn: number } | { ask: "closeRepoDoc"; turn: number } | { ask: "findRepoDoc"; orgId: string | null; url: string } | { ask: "forgetRepoLinks" } | { ask: "repoDocsChanged"; spaceId: string; repoId: number };

/**
 * One piece of the library, whole.
 */
export type LibraryChange = { part: "notes"; state: LibraryNotes } | { part: "document"; state: LibraryDocument } | { part: "marks"; state: LibraryMarks } | { part: "pages"; state: LibraryPages } | { part: "repo"; state: LibraryRepo };

/**
 * Text that has not reached the server.
 */
export interface PendingWrite {
    body: string;
    baseHash: string;
    queuedAt: number;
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

export type LibraryOwnerKind = "space" | "folder" | "list";
