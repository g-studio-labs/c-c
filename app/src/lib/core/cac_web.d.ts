/* tslint:disable */
/* eslint-disable */
/**
 * The `ReadableStreamType` enum.
 *
 * *This API requires the following crate features to be activated: `ReadableStreamType`*
 */

export type ReadableStreamType = "bytes";
/**
 * A failure with its `code`, which is what a screen can tell apart.
 */
export interface LibraryError {
    code: string;
    status: number;
    message: string;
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
 * Everything that can be asked for.
 *
 * `turn` goes with what changes what is being looked at. The screen shows
 * that at once and numbers it; the state says which number it already counts
 * with, so that one told from before does not take the screen back.
 */
export type LibraryAsk = { ask: "loadNotes" } | { ask: "openNote"; id: string; turn: number } | { ask: "closeNote"; turn: number } | { ask: "createNote"; parentId: string | null; title: string } | { ask: "renameNote"; id: string; title: string } | { ask: "toggleNoteFavorite"; id: string } | { ask: "saveNote"; id: string; body: string; from: string | null; turn: number } | { ask: "drainNotes" } | { ask: "dismissNoteConflict" } | { ask: "deleteNote"; id: string } | { ask: "loadNoteTrash" } | { ask: "restoreNote"; id: string } | { ask: "purgeNote"; id: string } | { ask: "emptyNoteTrash" } | { ask: "dropNote"; id: string; target: string; at: LibraryDrop } | { ask: "stepNote"; id: string; up: boolean } | { ask: "findNotes"; query: string } | { ask: "adoptNotes"; record: unknown } | { ask: "loadDocMarks"; orgId: string } | { ask: "openDoc"; owner: LibraryOwner; turn: number } | { ask: "closeDoc"; turn: number } | { ask: "patchDoc"; owner: LibraryOwner; fields: unknown } | { ask: "saveDocTab"; owner: LibraryOwner; tab: string; body: string; baseHash: string | null } | { ask: "appendToDocTab"; owner: LibraryOwner; tab: string; text: string } | { ask: "addDecision"; owner: LibraryOwner; decision: unknown } | { ask: "linkDecision"; decisionId: string; taskIds: string[]; sectionIds: string[] } | { ask: "unlinkDecision"; decisionId: string; linkId: string } | { ask: "docTabVersions"; owner: LibraryOwner; tab: string } | { ask: "restoreDocTab"; owner: LibraryOwner; versionId: string } | { ask: "findDocSections"; orgId: string; query: string } | { ask: "findDocs"; orgId: string | null; query: string } | { ask: "findDocPages"; orgId: string; query: string } | { ask: "loadPages"; owner: LibraryOwner } | { ask: "peekPages"; owner: LibraryOwner } | { ask: "enterPages"; owner: LibraryOwner; turn: number } | { ask: "leavePages"; turn: number } | { ask: "openPage"; owner: LibraryOwner; pageId: string; turn: number } | { ask: "closePage"; turn: number } | { ask: "createPage"; owner: LibraryOwner; parentId: string | null; title: string } | { ask: "savePage"; owner: LibraryOwner; pageId: string; title: string | null; body: string | null; baseHash: string | null } | { ask: "movePage"; owner: LibraryOwner; pageId: string; to: LibraryMove } | { ask: "dropPage"; owner: LibraryOwner; pageId: string; target: string; at: LibraryDrop } | { ask: "trashPage"; owner: LibraryOwner; pageId: string } | { ask: "loadPageTrash"; owner: LibraryOwner } | { ask: "restorePage"; owner: LibraryOwner; pageId: string } | { ask: "pageVersions"; owner: LibraryOwner; pageId: string } | { ask: "restorePageVersion"; owner: LibraryOwner; pageId: string; versionId: string } | { ask: "loadRepoDocs"; spaceId: string; force: boolean } | { ask: "openRepoDoc"; id: string; turn: number } | { ask: "closeRepoDoc"; turn: number } | { ask: "findRepoDoc"; orgId: string | null; url: string } | { ask: "forgetRepoLinks" } | { ask: "repoDocsChanged"; spaceId: string; repoId: number };

/**
 * Las preguntas que se le hacen a «Mi trabajo».
 */
export type WorkLens = "assigned" | "created" | "watching" | "clients" | "all";

/**
 * One piece of the library, whole.
 */
export type LibraryChange = { part: "notes"; state: LibraryNotes } | { part: "document"; state: LibraryDocument } | { part: "marks"; state: LibraryMarks } | { part: "pages"; state: LibraryPages } | { part: "repo"; state: LibraryRepo };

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
 * Who is in. The access token goes along for uploads; the refresh token
 * never does.
 */
export interface SessionView {
    session: Session | null;
    accessToken: string | null;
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

export interface OrgsState {
    orgs: Organization[];
    currentOrgId: string | null;
    loading: boolean;
    error: string | null;
}

export type CoreEvent = { kind: "session"; state: SessionView } | { kind: "orgs"; state: OrgsState } | { kind: "myWork"; state: MyWorkState } | { kind: "library"; state: LibraryChange } | { kind: "connection"; state: ConnectionState } | { kind: "server"; state: ServerEvent };

export type LibraryOwnerKind = "space" | "folder" | "list";

export type ScopeKind = "space" | "folder" | "list";


/**
 * The core of this tab. One per page.
 */
export class CacCore {
    free(): void;
    [Symbol.dispose](): void;
    connection(): ConnectionState;
    /**
     * Only if what is there does not answer the question already.
     */
    ensureMyWork(orgId?: string | null): Promise<void>;
    forgetTask(taskId: string): void;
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
    readonly caccore_connection: (a: number) => any;
    readonly caccore_ensureMyWork: (a: number, b: number, c: number) => any;
    readonly caccore_forgetTask: (a: number, b: number, c: number) => void;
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
