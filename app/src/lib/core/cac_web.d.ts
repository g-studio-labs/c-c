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
 * Las preguntas que se le hacen a «Mi trabajo».
 */
export type WorkLens = "assigned" | "created" | "watching" | "clients" | "all";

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
 * What the server answered. An error status is an answer too.
 */
export interface ReplyView {
    status: number;
    body: string;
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

export interface OrgsState {
    orgs: Organization[];
    currentOrgId: string | null;
    loading: boolean;
    error: string | null;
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

export type CoreEvent = { kind: "session"; state: SessionView } | { kind: "orgs"; state: OrgsView } | { kind: "users"; state: UsersState } | { kind: "invitations"; state: InvitationsState } | { kind: "orgSkills"; state: OrgSkillsState } | { kind: "myWork"; state: MyWorkState } | { kind: "connection"; state: ConnectionState } | { kind: "server"; state: ServerEvent };

export type OrgAsk = { ask: "loadOrgs" } | { ask: "lookAtOrg"; orgId: string } | { ask: "rememberedOrg"; orgId: string } | { ask: "reloadMembership" } | { ask: "createOrg"; name: string } | { ask: "saveOrg"; orgId: string; patch: OrgPatch } | { ask: "deleteOrg"; orgId: string } | { ask: "members"; orgId: string } | { ask: "roster"; orgId: string } | { ask: "addOrInvite"; orgId: string; userId: string; role: string } | { ask: "setMemberRole"; orgId: string; userId: string; role: string } | { ask: "removeMember"; orgId: string; userId: string } | { ask: "sentInvitations"; orgId: string } | { ask: "invite"; orgId: string; userId: string; role: string } | { ask: "resendInvitation"; orgId: string; invitationId: string } | { ask: "revokeInvitation"; orgId: string; invitationId: string } | { ask: "createAccount"; orgId: string; name: string; email: string; role: string } | { ask: "resendAccountLink"; orgId: string; userId: string } | { ask: "loadInvitations" } | { ask: "acceptInvitation"; id: string } | { ask: "declineInvitation"; id: string } | { ask: "loadUsers" } | { ask: "createUser"; form: NewUserForm } | { ask: "editUser"; id: string; form: EditUserForm } | { ask: "deleteUser"; id: string } | { ask: "searchPeople"; query: string; orgId?: string | null } | { ask: "loadSkills"; orgId: string; entering?: boolean } | { ask: "loadSkill"; orgId: string; slug: string; version?: number | null } | { ask: "createSkill"; orgId: string; input: OrgSkillInput } | { ask: "updateSkill"; orgId: string; id: string; input: OrgSkillInput } | { ask: "enableSkill"; orgId: string; id: string; on: boolean } | { ask: "deleteSkill"; orgId: string; id: string } | { ask: "skillSlug"; name: string } | { ask: "searchDecisions"; orgId: string; query: string } | { ask: "gitHub"; orgId: string } | { ask: "gitHubLink"; orgId: string } | { ask: "updateRepo"; orgId: string; repo: GitHubRepo; change: RepoChange } | { ask: "adoptInstallation"; orgId: string; installationId: number } | { ask: "syncRepoDocs"; orgId: string; repoId: string } | { ask: "spaceCards"; spaces: unknown[]; projects: unknown[] } | { ask: "updateProfile"; name: string; email: string } | { ask: "changePassword"; current: string; next: string } | { ask: "setLanguage"; tag: string } | { ask: "forgotPassword"; login: string; locale: string } | { ask: "devices"; locale: string } | { ask: "closeDevice"; id: string } | { ask: "closeOtherDevices" } | { ask: "tokens" } | { ask: "createToken"; name: string; scopes: string[] } | { ask: "setTokenScopes"; id: string; scopes: string[] } | { ask: "revokeToken"; id: string } | { ask: "passkeys" } | { ask: "passkeyProofOptions" } | { ask: "passkeyAddOptions"; proof: unknown } | { ask: "addPasskey"; answer: unknown; name: string } | { ask: "renamePasskey"; id: string; name: string } | { ask: "removePasskey"; id: string; proof: unknown } | { ask: "pushKey" } | { ask: "savePush"; subscription: unknown } | { ask: "dropPush"; endpoint: string } | { ask: "search"; query: string; locale: string; groups?: boolean } | { ask: "nodeIncidents"; node: string } | { ask: "serverIncidents"; serverId: string } | { ask: "incident"; id: string };

export type ScopeKind = "space" | "folder" | "list";


/**
 * The core of this tab. One per page.
 */
export class CacCore {
    free(): void;
    [Symbol.dispose](): void;
    /**
     * What it answers depends on what is asked; most answer `null`.
     */
    askOrg(ask: OrgAsk): Promise<unknown>;
    connection(): ConnectionState;
    /**
     * Only if what is there does not answer the question already.
     */
    ensureMyWork(orgId?: string | null): Promise<void>;
    forgetTask(taskId: string): void;
    invitations(): InvitationsState;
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
    orgSkills(): OrgSkillsState;
    orgs(): OrgsView;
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
    users(): UsersState;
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
    readonly caccore_askOrg: (a: number, b: any) => any;
    readonly caccore_connection: (a: number) => any;
    readonly caccore_ensureMyWork: (a: number, b: number, c: number) => any;
    readonly caccore_forgetTask: (a: number, b: number, c: number) => void;
    readonly caccore_invitations: (a: number) => any;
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
    readonly caccore_orgSkills: (a: number) => any;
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
    readonly caccore_users: (a: number) => any;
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
