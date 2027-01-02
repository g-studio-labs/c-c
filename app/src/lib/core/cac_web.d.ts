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
 * De qué es un vídeo: la cámara de alguien o la pantalla que comparte.
 */
export type VideoSource = "Camera" | "Screen";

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
 * La reunión a la que se mudó una llamada.
 */
export interface MovedCall {
    inviteId?: string;
    title?: string;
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
 * Las preguntas que se le hacen a «Mi trabajo».
 */
export type WorkLens = "assigned" | "created" | "watching" | "clients" | "all";

/**
 * Lo que alguien llevó al escenario pulsando su recuadro.
 */
export interface VoiceFocus {
    identity: string;
    source: VideoSource;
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
 * Lo que se puede compartir, en dos grupos: así se enseña en el selector.
 */
export interface ScreenSources {
    screens: ScreenSource[];
    windows: ScreenSource[];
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
export interface CallFailure {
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

export interface OrgsState {
    orgs: Organization[];
    currentOrgId: string | null;
    loading: boolean;
    error: string | null;
}

export type CallAsk = { ask: "joinChannel"; spaceId: string; orgId: string | null; spaceName: string | null } | { ask: "joinMeeting"; inviteId: string } | { ask: "joinAsGuest"; entry: GuestEntry } | { ask: "leave" } | { ask: "openStage" } | { ask: "closeStage" } | { ask: "toggleMic" } | { ask: "toggleDeaf" } | { ask: "toggleCamera" } | { ask: "toggleShare" } | { ask: "pickScreen"; source: ScreenSource } | { ask: "cancelPick" } | { ask: "setNoiseSuppression"; on: boolean } | { ask: "clearError" } | { ask: "clearMoved" } | { ask: "ring"; userId: string; name: string } | { ask: "cancelRing" } | { ask: "acceptRing"; ring: IncomingRing } | { ask: "declineRing"; ring: IncomingRing } | { ask: "watchOccupancy"; orgId: string } | { ask: "unwatchOccupancy" } | { ask: "admitGuest"; inviteId: string; guestId: string } | { ask: "rejectGuest"; inviteId: string; guestId: string } | { ask: "removeGuest"; identity: string } | { ask: "guestLink" } | { ask: "inviteFromCall"; title: string; ttlHours: number } | { ask: "openChat"; open: boolean } | { ask: "sendChat"; body: string } | { ask: "withdrawChat"; messageId: string } | { ask: "reactChat"; messageId: string; emoji: string; on: boolean } | { ask: "messages"; sessionId: string } | { ask: "startRecording" } | { ask: "stopRecording" } | { ask: "clearRecordingNote" } | { ask: "loadCanRecord"; spaceId: string } | { ask: "loadRecordings"; spaceId: string } | { ask: "deleteRecording"; spaceId: string; recordingId: string } | { ask: "loadInvites"; orgId: string; spaceId: string } | { ask: "createInvite"; orgId: string; spaceId: string; title: string; ttlHours: number } | { ask: "closeInvite"; inviteId: string } | { ask: "loadMeetings"; orgId: string } | { ask: "loadAgenda"; orgId: string; days: number } | { ask: "createMeeting"; orgId: string; draft: MeetingDraft } | { ask: "updateMeeting"; orgId: string; id: string; draft: MeetingDraft } | { ask: "pauseMeeting"; orgId: string; id: string; paused: boolean } | { ask: "deleteMeeting"; orgId: string; id: string } | { ask: "excludeFromMeeting"; orgId: string; id: string; userIds: string[] } | { ask: "dismissMeetingStart" } | { ask: "screenOpened" } | { ask: "heard"; event: string; data: string } | { ask: "caughtUp" };

export type CoreEvent = { kind: "session"; state: SessionView } | { kind: "orgs"; state: OrgsState } | { kind: "myWork"; state: MyWorkState } | { kind: "connection"; state: ConnectionState } | { kind: "voice"; state: VoiceState } | { kind: "callLists"; state: CallListsState } | { kind: "server"; state: ServerEvent };

export type ScopeKind = "space" | "folder" | "list";


/**
 * The core of this tab. One per page.
 */
export class CacCore {
    free(): void;
    [Symbol.dispose](): void;
    askCall(ask: CallAsk): Promise<any>;
    /**
     * What the engine heard in the room.
     */
    callEvent(event: VoiceEvent): void;
    callLists(): CallListsState;
    connection(): ConnectionState;
    /**
     * Only if what is there does not answer the question already.
     */
    ensureMyWork(orgId?: string | null): Promise<void>;
    forgetTask(taskId: string): void;
    /**
     * A core for someone from outside: nobody's session, and nothing of this
     * browser's read or written. Whoever has an account and opens an
     * invitation is, in that page, a guest.
     */
    static guest(base_url: string, on_event: (event: CoreEvent) => void): CacCore;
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
     * The engine of this page. The same one for the whole page.
     */
    setCallEngine(engine: CallEngine): void;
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
    readonly caccore_askCall: (a: number, b: any) => any;
    readonly caccore_callEvent: (a: number, b: any) => [number, number];
    readonly caccore_callLists: (a: number) => any;
    readonly caccore_connection: (a: number) => any;
    readonly caccore_ensureMyWork: (a: number, b: number, c: number) => any;
    readonly caccore_forgetTask: (a: number, b: number, c: number) => void;
    readonly caccore_guest: (a: number, b: number, c: any) => [number, number, number];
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
    readonly caccore_setCallEngine: (a: number, b: any) => void;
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
