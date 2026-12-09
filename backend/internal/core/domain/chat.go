package domain

import (
	"time"

	"gorm.io/gorm"
)

// ─── The space's channel of conversation ──────────────────────────────────────
//
// The fourth way of writing in cac, and the one that decides where the other
// three stay clean.
//
//   - A comment on an item is the record: anchored to one card, and a client may
//     be reading it.
//   - A doc is durable knowledge about a node.
//   - This is ambient coordination — "did you see portento-97?", "cutting a
//     release" — which until now went to WhatsApp or nowhere.
//
// The rule that keeps them apart is tempo, and it belongs in the composer's own
// placeholder: **if it is about a card, say it on the card**. Chat cites cards
// for everything else.
//
// One channel per space, existing by virtue of the space existing — nothing to
// create, nothing to join. Per list would have given this tree three near-dead
// channels per space and no home for the conversation that crosses folders,
// which is most of it.

// ChatMessage is one line in a space's channel.
//
// **There is deliberately no visibility column here, and there never should be.**
//
// Chat is internal, always: not to a tenant's API, not to a reporter, not down a
// webhook. Everywhere else in this codebase that distinction is a field, and a
// field can be defaulted wrong — this week a permissive default published a note
// meant for the team, and it took a constructor plus a source-scanning test to
// fence it. Here the fence is the schema: a table that cannot express "public"
// cannot leak by getting a flag wrong. The only way to publish one of these is
// to write a whole new code path, which is the kind of mistake somebody notices.
//
// The events it raises go through the hub only (the publish() pattern tasks
// use), never through emitItemEvent — that one dispatches webhooks.
type ChatMessage struct {
	BaseModel
	// SpaceID is the channel. Indexed with created_at because every read is
	// "the last N of this space".
	SpaceID string `gorm:"type:varchar(36);not null;index:idx_chat_space_time,priority:1" json:"spaceId"`
	// OrgID is denormalised, as everywhere else: the scoping check reads it and
	// walking up the tree for each message would be a join per line.
	OrgID string `gorm:"type:varchar(36);index;not null" json:"orgId"`
	// AuthorUserID is always a cac account. There are no reporters here and no
	// tenants — that whole discriminated-author model belongs to items, and
	// borrowing it would suggest an outsider could ever write in this table.
	AuthorUserID string `gorm:"type:varchar(36);index;not null" json:"authorUserId"`
	Body         string `gorm:"type:text;not null"             json:"body"`
	// Kind says whether a person wrote this line or cac put it there.
	//
	// It discriminates the **message**, not the author, and that distinction is
	// the whole reason it is allowed to exist next to the comment above. An
	// `author_kind: user|reporter|tenant` would suggest an outsider can write
	// in this table, which is exactly what that comment forbids; this says
	// nothing about who may write, only about who did. `ItemComment.Kind` is
	// the same shape for the same reason.
	//
	// AuthorUserID stays a real person even here — whoever's action produced
	// the line. Not because of the `not null`: because an app that predates
	// this column ignores it and renders the line as an ordinary message
	// signed by that person, which reads correctly as long as the prose does.
	// That is what makes this deployable before the app that understands it.
	Kind ChatKind `gorm:"type:varchar(12);not null;default:'user'" json:"kind"`
	// Via: por dónde entró (ver via.go). `mcp` lo escribió un agente con el
	// token de AuthorUserID; la app lo enseña «vía agente» (22-oct-2026).
	Via string `gorm:"type:varchar(10);not null;default:''" json:"via,omitempty"`
	// CreatedVia: por dónde se escribió **al crearse**, y no cambia nunca.
	// `Via` sigue a la última corrección; esto decide si un token puede
	// retirar el mensaje. Sin él, corregir con el agente lo que la persona
	// tecleó lo dejaba «vía agente» y retirable (command-and-control-547).
	CreatedVia string `gorm:"type:varchar(10);not null;default:''" json:"-"`
	// AgentName and AgentTokenID: the token identity a line written via `mcp`
	// came from. AgentStampFor sets them, never the request body.
	AgentName    string        `gorm:"type:varchar(60)" json:"-"`
	AgentTokenID string        `gorm:"type:varchar(36)" json:"-"`
	Agent        *MessageAgent `gorm:"-" json:"agent,omitempty"`
	// ReplyToID: el mensaje del mismo canal al que éste contesta. Ver
	// domain/reply.go.
	ReplyToID *string `gorm:"type:varchar(36)" json:"replyToId,omitempty"`
	// Withdrawing hides; it does not destroy. The same choice the item threads
	// made — and the read below has to filter it explicitly, because a message
	// that stayed on screen after being deleted is a bug this codebase has
	// already shipped once.
	DeletedAt gorm.DeletedAt `gorm:"index;index:idx_chat_space_time,priority:3" json:"-"`
	CreatedAt time.Time      `gorm:"index:idx_chat_space_time,priority:2"      json:"createdAt"`
}

// SpaceAgent: a token's agent identity seated on a space's channel. The token
// stays its owner's; only the owner seats or unseats it, and revoking the token
// removes these rows.
type SpaceAgent struct {
	SpaceID   string    `gorm:"type:varchar(36);primaryKey" json:"spaceId"`
	TokenID   string    `gorm:"type:varchar(36);primaryKey;index" json:"tokenId"`
	CreatedAt time.Time `json:"createdAt"`
}

func (SpaceAgent) TableName() string { return "space_agents" }

// ChatAgentsRequest replaces the identities seated on a channel.
type ChatAgentsRequest struct {
	AgentIDs []string `json:"agentIds" validate:"max=50"`
}

// ChatKind: who is speaking.
//
// Only the service writes `system`, through PostSystem, and no request carries
// this field. A line that claims to be from cac has to be impossible to forge
// from outside, or it means nothing.
type ChatKind string

const (
	ChatKindUser   ChatKind = "user"
	ChatKindSystem ChatKind = "system"
)

// ChatRead is how far someone has read in a channel.
//
// A timestamp rather than a message id: ids carry no order, and "everything
// after this moment" is exactly the question the badge asks.
type ChatRead struct {
	SpaceID    string    `gorm:"type:varchar(36);primaryKey" json:"spaceId"`
	UserID     string    `gorm:"type:varchar(36);primaryKey" json:"userId"`
	LastReadAt time.Time `json:"lastReadAt"`
}

// ChatAttachment is a file pasted into a channel.
//
// It hangs off the **space**, not off a message, because the upload happens
// while the message is still being typed — the same reason a task attachment
// tolerates not being cited by any saved text yet. Nothing here is reachable
// without belonging to the space's organization; the raw route checks that the
// way task and doc attachments already do.
type ChatAttachment struct {
	BaseModel
	SpaceID string `gorm:"type:varchar(36);index;not null" json:"spaceId"`
	// URL is our own proxy, relative — so the same markdown resolves against
	// whichever backend the app is pointed at.
	URL         string `gorm:"type:text"         json:"url"`
	Path        string `gorm:"type:text"         json:"-"`
	FileName    string `gorm:"type:varchar(255)" json:"fileName"`
	ContentType string `gorm:"type:varchar(120)" json:"contentType,omitempty"`
	Bytes       int64  `json:"bytes,omitempty"`
	UploadedBy  string `gorm:"type:varchar(36)" json:"uploadedBy,omitempty"`
}

// ChatAttachmentRef mirrors AttachmentRef and DocAttachmentRef: relative on
// purpose.
func ChatAttachmentRef(spaceID, attachmentID string) string {
	return "/api/v1/task-spaces/" + spaceID + "/chat/attachments/" + attachmentID + "/raw"
}

// ─── Requests / responses ─────────────────────────────────────────────────────

type ChatMessageRequest struct {
	Body string `json:"body" validate:"required,min=1,max=8000"`
	// ReplyToID sólo cuenta al escribir; al editar se ignora: una respuesta no
	// cambia de a quién contesta.
	ReplyToID string `json:"replyToId,omitempty" validate:"omitempty,max=36"`
}

// ChatMessageResponse carries the author's name so a channel renders without a
// lookup per line.
type ChatMessageResponse struct {
	ID           string   `json:"id"`
	SpaceID      string   `json:"spaceId"`
	AuthorUserID string   `json:"authorUserId"`
	AuthorName   string   `json:"authorName"`
	Kind         ChatKind `json:"kind"`
	Via          string   `json:"via,omitempty"`
	// Agent: the token identity that wrote it, when it has one.
	Agent     *MessageAgent `json:"agent,omitempty" gorm:"-"`
	AgentName string        `json:"-"`
	Body      string        `json:"body"`
	CreatedAt time.Time     `json:"createdAt"`
	UpdatedAt time.Time     `json:"updatedAt"`
	// WithdrawnAt: la lápida de un mensaje retirado (sin cuerpo ni reacciones).
	// Sólo viaja si el cliente la pidió con `withTombstones`.
	WithdrawnAt *time.Time `json:"withdrawnAt,omitempty"`
	// WithdrawnByAgent: lo escribió un agente, y la lápida lo firma así.
	WithdrawnByAgent bool `json:"withdrawnByAgent,omitempty"`
	// Reactions, contadas para quien pregunta (ver domain/reaction.go). No es
	// columna: lo rellena el servicio después de leer la página.
	Reactions []ReactionSummary `json:"reactions" gorm:"-"`
	// ReplyTo, la cita. La arma Quotes() con las columnas de QuoteRow.
	ReplyTo  *MessageQuote `json:"replyTo,omitempty" gorm:"-"`
	QuoteRow `gorm:"embedded"`
}

// Quotes arma la cita de cada mensaje con lo que trajo el join.
func (m *ChatMessageResponse) Quotes() {
	m.ReplyTo = m.quote()
	m.Agent = MessageAgentOf(m.AgentName)
}

// ─── What the channel's tabs list ─────────────────────────────────────────────
//
// Both of these are **derived from message bodies**, not stored. See
// domain/refs.go for why there is no join table, and repository/chat.go for how
// a page of them is read.

// ChatMediaItem is one file a live message in this channel shows.
type ChatMediaItem struct {
	ID          string `json:"id"`
	URL         string `json:"url"`
	FileName    string `json:"fileName"`
	ContentType string `json:"contentType,omitempty"`
	Bytes       int64  `json:"bytes,omitempty"`
	// MessageID and PostedAt say which line this came off. Without them the tab
	// is a wall of thumbnails with no way back to what was being said about
	// them, which is usually the thing somebody is actually looking for.
	MessageID  string    `json:"messageId"`
	PostedAt   time.Time `json:"postedAt"`
	AuthorName string    `json:"authorName,omitempty"`
}

// ChatLinkItem is one URL a live message in this channel points at.
type ChatLinkItem struct {
	URL string `json:"url"`
	// Label is the words the link was given — `[the runbook](https://…)`. A
	// list of forty bare URLs is a list nobody reads.
	Label      string    `json:"label,omitempty"`
	MessageID  string    `json:"messageId"`
	PostedAt   time.Time `json:"postedAt"`
	AuthorName string    `json:"authorName,omitempty"`
}

// ChatMediaPage / ChatLinkPage: a page, and where to continue from.
//
// The cursor is explicit rather than "the last item's timestamp" because a page
// here is a page **of channel**, not of items: it is a window of messages that
// happened to cite something, so it can come back short — or, at the very edge,
// empty — while there is still channel behind it. With only the items to go on,
// the tab would stop scrolling at the first such window and quietly hide the
// rest of the history.
type ChatMediaPage struct {
	Items  []ChatMediaItem `json:"items"`
	Before *time.Time      `json:"before,omitempty"`
}

type ChatLinkPage struct {
	Items  []ChatLinkItem `json:"items"`
	Before *time.Time     `json:"before,omitempty"`
}

// ChatLatest: la última línea de un canal, para pintarla debajo de su nombre
// en la lista, como en WhatsApp (jose, 15-oct-2026). Recortada: es un
// adelanto, no el mensaje.
type ChatLatest struct {
	SpaceID      string `json:"spaceId"`
	AuthorUserID string `json:"authorUserId"`
	AuthorName   string `json:"authorName"`
	// AgentName: the identity that wrote the line, so the list can sign it
	// with the agent and not as the owner.
	AgentName string    `json:"agentName,omitempty"`
	Kind      ChatKind  `json:"kind"`
	Body      string    `json:"body"`
	CreatedAt time.Time `json:"createdAt"`
}

// ChatUnread is one space's unread count for the badge in the navigator.
type ChatUnread struct {
	SpaceID string `json:"spaceId"`
	Count   int64  `json:"count"`
}

// SpaceMute es quien **no** quiere enterarse de lo que se hable en un canal.
//
// Guarda la excepción, no la regla: por defecto todo miembro de la organización
// sigue todos sus canales, y aquí sólo caen los que se salieron de uno.
//
// Al revés —una tabla de «quién sigue»— poner a todo el mundo a seguir habría
// obligado a insertar una fila por miembro y por espacio, y a mantenerlas al
// alta de un miembro, al alta de un espacio y a la baja: tres sitios que se
// desincronizan y una verdad que hay que recalcular. Así no hay nada que
// rellenar ni que sincronizar, y salirse sigue siendo un acto explícito con su
// propia fila.
//
// `SpaceFollower` queda en la base sin que nadie la lea; retirarla es limpieza
// aparte.
type SpaceMute struct {
	SpaceID string `gorm:"type:varchar(36);primaryKey" json:"spaceId"`
	UserID  string `gorm:"type:varchar(36);primaryKey;index" json:"userId"`
}

// SpaceFollower: la tabla vieja, cuando seguir era opt-in. No la lee nadie.
type SpaceFollower struct {
	SpaceID string `gorm:"type:varchar(36);primaryKey" json:"spaceId"`
	UserID  string `gorm:"type:varchar(36);primaryKey;index" json:"userId"`
}

// VoiceTokenResponse es todo lo que la app necesita para entrar a una sala.
//
// La URL viaja con el token y no está fijada en el cliente: el SFU puede
// cambiar de sitio —otro host, otro puerto— sin que haya que publicar una
// versión de la app para seguirlo.
type VoiceTokenResponse struct {
	URL   string `json:"url"`
	Token string `json:"token"`
	// Room viaja informativa, para que un log del cliente diga en qué sala
	// estaba. No se acepta de vuelta: la sala la decide el servidor.
	Room string `json:"room"`
	// De qué org y qué canal es la sala. La llamada sigue al cambiar de org, y
	// la app tiene que poder decir «en #diseño de Portento» y volver a ella
	// cuando en pantalla hay otra org, cuyo árbol ya no sabe cómo se llama.
	OrgID     string `json:"orgId"`
	SpaceName string `json:"spaceName"`
	// MovedTo: la llamada de este canal acaba de mudarse a una reunión (ver
	// CallMoveWindow). La app entra allí en vez de aquí; una app anterior no lo
	// lee y entra al canal, que es como era.
	MovedTo *MovedCall `json:"movedTo,omitempty"`
	// SessionID: la llamada guardada de la sala, para su chat.
	SessionID string `json:"sessionId,omitempty"`
}

// ─── El timbre de la voz ──────────────────────────────────────────────────────

// VoiceCaller es quien llama, con lo justo para pintar la tarjeta.
type VoiceCaller struct {
	ID   string `json:"id"`
	Name string `json:"name"`
}

// VoiceRing es una llamada a una persona concreta para que entre a una sala.
//
// **No se guarda en ninguna parte.** Es un evento y no un registro: lo único
// que hace es hacer sonar un teléfono, y un teléfono que suena no es estado que
// haya que reconciliar. Guardarlo obligaría a limpiarlo —al colgar, al expirar,
// al reiniciar el proceso— y cada una de esas limpiezas es una manera nueva de
// dejar un timbre sonando para siempre.
//
// El tope de tiempo viaja en `ExpiresAt` y lo respetan los dos lados por su
// cuenta: quien llama deja de esperar, y a quien llaman se le apaga la tarjeta.
// Así, si la app de quien llama se cierra de golpe, el timbre se calla igual.
type VoiceRing struct {
	RingID  string `json:"ringId"`
	SpaceID string `json:"spaceId"`
	// La org del canal. El stream de eventos trae los de todas tus orgs, así
	// que te puede llamar alguien de otra: aceptar tiene que llevarte a ella.
	OrgID     string      `json:"orgId"`
	SpaceName string      `json:"spaceName"`
	From      VoiceCaller `json:"from"`
	ExpiresAt time.Time   `json:"expiresAt"`
	// InviteID y Title: el timbre es a una reunión con invitados (W3), no a la
	// sala del canal. Aceptar lleva a esa reunión. `SpaceID` va igual si la
	// reunión cuelga de un canal, pero **no** es a donde se entra.
	InviteID *string `json:"inviteId,omitempty"`
	Title    string  `json:"title,omitempty"`
}

// VoiceRingCancel retira un timbre antes de que expire.
//
// Va por persona y no por `ringId` a propósito. Sin estado en el servidor, un
// id opaco no dice a quién había que avisar de la cancelación: habría que
// guardar la correspondencia, que es justo lo que `VoiceRing` evita. «Deja de
// llamar a esta persona» es además idempotente y no necesita que quien cuelga
// se acuerde de nada.
type VoiceRingCancel struct {
	SpaceID  string  `json:"spaceId"`
	From     string  `json:"from"`
	InviteID *string `json:"inviteId,omitempty"`
}

// VoiceRingDeclined: la persona dijo «no puedo ahora» a quien la llamaba. Va
// sólo a ella, a todas sus conexiones, y cada una quita la tarjeta de ese
// timbre: rechazar en un escritorio calla los demás y el teléfono. Quien
// llamaba recibe aparte un `voice.ring.cancel` con el id de quien rechazó, que
// es como se entera. `From` es quien llamaba (command-and-control-435).
type VoiceRingDeclined struct {
	SpaceID  string  `json:"spaceId"`
	From     string  `json:"from"`
	InviteID *string `json:"inviteId,omitempty"`
}

// VoiceRingAnswered: la persona entró a esta sala desde uno de sus
// dispositivos. Va sólo a ella, a todas sus conexiones, y cada una quita la
// tarjeta de un timbre a esa sala: aceptar en un escritorio calla los demás.
// Se manda al dar la entrada, no al pulsar «Contestar», porque la regla es
// estar en la sala, se entre como se entre (command-and-control-588). Sin
// timbre que callar no pasa nada: el servidor no sabe si sonaba alguno.
//
// Y va también a cada persona que la estaba llamando a esa sala: así se
// entera quien llama, sin esperar a ver entrar a nadie. `UserID` es quien
// entró, y es lo que mira quien llama.
type VoiceRingAnswered struct {
	SpaceID  string  `json:"spaceId"`
	InviteID *string `json:"inviteId,omitempty"`
	UserID   string  `json:"userId"`
}

// BeforeCreate fija CreatedVia con la marca con la que nace el mensaje, por
// cualquier camino que lo cree.
func (m *ChatMessage) BeforeCreate(tx *gorm.DB) error {
	m.CreatedVia = NormalizeVia(m.Via)
	return m.BaseModel.BeforeCreate(tx)
}
