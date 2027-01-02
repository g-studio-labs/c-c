package domain

import (
	"slices"
	"time"

	"gorm.io/gorm"
)

// ─── Direct messages ──────────────────────────────────────────────────────────
//
// Two people, one organization, nobody else — not the rest of the org, not a
// superadmin's console, not a webhook.
//
// **Their own tables, deliberately.** A space's channel and a direct message
// have the same shape — author, body, unread, edit, withdraw — and merging them
// under one "conversation" table is the ordinary way to build this. It was not
// taken, for the same reason chat_messages has no visibility column: with one
// table, "who may read this" becomes a predicate every single read has to
// remember, and forgetting it once shows a private conversation to a whole
// organization. With two, a query written against the space channel cannot
// return a direct message however wrong it is, because it is not looking at
// them.
//
// The events these raise carry Event.UserID, which narrows delivery to one
// person — including cutting out the superadmin, who otherwise receives every
// organization's stream.

// DMConversation is the thread between two people inside one organization.
//
// UserLoID / UserHiID are the pair sorted by id, smallest first, with a unique
// index across the three columns. That ordering is what makes the conversation
// *the* conversation rather than one of two: without it, Ana opening a thread
// with Bea and Bea opening one with Ana create separate rows, and each writes
// into a thread the other never sees — with no error anywhere, because both
// look perfectly fine on their own screen.
//
// One conversation per organization, not per pair. Two people who work together
// in two organizations get two threads, because the context is part of what is
// being said and mixing them would carry one client's work into another's.
type DMConversation struct {
	BaseModel
	OrgID string `gorm:"type:varchar(36);not null;uniqueIndex:idx_dm_pair,priority:1" json:"orgId"`
	// NULL in a group, never '': a query by pair then cannot match one, in this
	// server or in the one before it. The check on Kind holds both shapes.
	// Pointers and not `default:null`: a stored default makes the server before
	// put NOT NULL back when it boots, and with a group stored it cannot.
	UserLoID *string `gorm:"type:varchar(36);uniqueIndex:idx_dm_pair,priority:2" json:"-"`
	UserHiID *string `gorm:"type:varchar(36);uniqueIndex:idx_dm_pair,priority:3" json:"-"`
	// Kind is empty for a pair and DMKindGroup for a private group.
	Kind string `gorm:"type:varchar(12);not null;default:'';check:chk_dm_pair_or_group,(kind = 'group' AND user_lo_id IS NULL AND user_hi_id IS NULL) OR (kind <> 'group' AND user_lo_id IS NOT NULL AND user_hi_id IS NOT NULL)" json:"kind,omitempty"`
	Name string `gorm:"type:varchar(120);not null;default:''" json:"name,omitempty"`
	// Members of a group who still belong to the organization, oldest first.
	// FindConversation fills it; empty in a pair.
	Members []DMMember `gorm:"-" json:"-"`
}

// SortPair puts two user ids in the canonical order this table stores them in.
// Every write and every lookup goes through it; that is the whole mechanism.
func SortPair(a, b string) (lo, hi string) {
	if a <= b {
		return a, b
	}
	return b, a
}

// Since answers whether this conversation is one of somebody's and from when.
//
// The authorization check for every read and write. Deliberately a method on
// the row rather than a WHERE clause repeated in each query: there is one
// answer to "is this yours", and it lives in one place. Zero time means the
// whole conversation, which is always the case in a pair.
func (c *DMConversation) Since(userID string) (time.Time, bool) {
	if userID == "" {
		return time.Time{}, false
	}
	if c.Kind == DMKindGroup {
		for _, m := range c.Members {
			if m.UserID == userID {
				return m.JoinedAt, true
			}
		}
		return time.Time{}, false
	}
	return time.Time{}, slices.Contains(c.pair(), userID)
}

// NewDMPair is the direct of two people, in whichever order they come.
func NewDMPair(orgID, a, b string) *DMConversation {
	lo, hi := SortPair(a, b)
	return &DMConversation{OrgID: orgID, UserLoID: &lo, UserHiID: &hi}
}

// pair: the two people of a direct, nobody in a group.
func (c *DMConversation) pair() []string {
	if c.UserLoID == nil || c.UserHiID == nil {
		return nil
	}
	return []string{*c.UserLoID, *c.UserHiID}
}

func (c *DMConversation) Includes(userID string) bool {
	_, ok := c.Since(userID)
	return ok
}

// Sees: whether that person may read what was written at that moment.
func (c *DMConversation) Sees(userID string, at time.Time) bool {
	since, ok := c.Since(userID)
	return ok && !at.Before(since)
}

// Others is everybody in the conversation but one; all of them with "".
func (c *DMConversation) Others(userID string) []string {
	out := []string{}
	for _, id := range c.pair() {
		if id != userID {
			out = append(out, id)
		}
	}
	for _, m := range c.Members {
		if m.UserID != userID {
			out = append(out, m.UserID)
		}
	}
	return out
}

// Readers are the people who may read what was written at that moment, minus
// `except`: who an event or a notice about it goes to.
func (c *DMConversation) Readers(at time.Time, except string) []string {
	return slices.DeleteFunc(c.Others(except), func(id string) bool { return !c.Sees(id, at) })
}

// DMMessage is one line of a private conversation.
//
// No visibility column here either, and for a stronger reason than in chat:
// there is no audience this could be widened to. The only readers are the two
// people in the conversation.
type DMMessage struct {
	BaseModel
	ConversationID string `gorm:"type:varchar(36);not null;index:idx_dm_time,priority:1" json:"conversationId"`
	// OrgID is denormalised, like everywhere else, so the unread query can scope
	// without joining back to the conversation for every row.
	OrgID        string `gorm:"type:varchar(36);index;not null" json:"orgId"`
	AuthorUserID string `gorm:"type:varchar(36);index;not null" json:"authorUserId"`
	Body         string `gorm:"type:text;not null"              json:"body"`
	// Via: por dónde entró (ver via.go). `mcp` lo escribió un agente con el
	// token de AuthorUserID; la app lo enseña «vía agente» (22-oct-2026).
	Via string `gorm:"type:varchar(10);not null;default:''" json:"via,omitempty"`
	// CreatedVia: por dónde se escribió al crearse; no cambia al corregir.
	// Ver ChatMessage.CreatedVia.
	CreatedVia string `gorm:"type:varchar(10);not null;default:''" json:"-"`
	// AgentName and AgentTokenID: the token identity a line written via `mcp`
	// came from. AgentStampFor sets them, never the request body.
	AgentName    string        `gorm:"type:varchar(60)" json:"-"`
	AgentTokenID string        `gorm:"type:varchar(36)" json:"-"`
	Agent        *MessageAgent `gorm:"-" json:"agent,omitempty"`
	// ReplyToID: el mensaje de la misma conversación al que éste contesta. Ver
	// domain/reply.go.
	ReplyToID *string `gorm:"type:varchar(36)" json:"replyToId,omitempty"`
	// Kind is empty for a line a person wrote and DMLineSystem for one cac
	// left in a group; then Body is empty and Event says what happened.
	Kind  string        `gorm:"type:varchar(12);not null;default:''" json:"kind,omitempty"`
	Event *DMGroupEvent `gorm:"type:jsonb;serializer:json" json:"event,omitempty"`
	// Withdrawing hides; it does not destroy — as in the channels. The read
	// filters it explicitly rather than trusting the scope, because that exact
	// omission has shipped here before.
	DeletedAt gorm.DeletedAt `gorm:"index;index:idx_dm_time,priority:3" json:"-"`
	CreatedAt time.Time      `gorm:"index:idx_dm_time,priority:2"      json:"createdAt"`
}

// DMPage is which lines of a conversation are asked for.
type DMPage struct {
	// Since is what DMConversation.Since answered for the reader.
	Since, Before time.Time
	Limit         int
	// Tombstones: a withdrawn line comes back in its place, without its text.
	Tombstones bool
	// NoSystemLines leaves out what cac wrote, before counting the limit.
	NoSystemLines bool
}

// DMRead is how far somebody has read in a conversation.
type DMRead struct {
	ConversationID string    `gorm:"type:varchar(36);primaryKey" json:"conversationId"`
	UserID         string    `gorm:"type:varchar(36);primaryKey" json:"userId"`
	LastReadAt     time.Time `json:"lastReadAt"`
}

// ─── Requests / responses ─────────────────────────────────────────────────────

// OpenDMRequest names the person and the organization the thread belongs to.
//
// The organization is explicit rather than derived from the pair: two people
// can share more than one, and choosing for them would put the conversation in
// a context they did not pick.
type OpenDMRequest struct {
	OrgID  string `json:"orgId"  validate:"required"`
	UserID string `json:"userId" validate:"required"`
}

type DMMessageRequest struct {
	Body string `json:"body" validate:"required,min=1,max=8000"`
	// Como en un canal: sólo al escribir.
	ReplyToID string `json:"replyToId,omitempty" validate:"omitempty,max=36"`
}

// DMMessageResponse carries the author's name so a thread renders without a
// lookup per line.
type DMMessageResponse struct {
	ID             string `json:"id"`
	ConversationID string `json:"conversationId"`
	AuthorUserID   string `json:"authorUserId"`
	AuthorName     string `json:"authorName"`
	Via            string `json:"via,omitempty"`
	// Agent: the token identity that wrote it, when it has one.
	Agent     *MessageAgent `json:"agent,omitempty" gorm:"-"`
	AgentName string        `json:"-"`
	Body      string        `json:"body"`
	CreatedAt time.Time     `json:"createdAt"`
	UpdatedAt time.Time     `json:"updatedAt"`
	// WithdrawnAt y WithdrawnByAgent: la lápida, como en el canal. Sólo viaja
	// con `withTombstones`.
	WithdrawnAt      *time.Time `json:"withdrawnAt,omitempty"`
	WithdrawnByAgent bool       `json:"withdrawnByAgent,omitempty"`
	// Kind and Event: see DMMessage. Absent in every line a person wrote.
	Kind  string        `json:"kind,omitempty"`
	Event *DMGroupEvent `json:"event,omitempty" gorm:"serializer:json"`
	// Reactions, contadas para quien pregunta (ver domain/reaction.go). No es
	// columna: lo rellena el servicio después de leer la página.
	Reactions []ReactionSummary `json:"reactions" gorm:"-"`
	ReplyTo   *MessageQuote     `json:"replyTo,omitempty" gorm:"-"`
	QuoteRow  `gorm:"embedded"`
}

// Quotes arma la cita con lo que trajo el join.
func (m *DMMessageResponse) Quotes() {
	m.ReplyTo = m.quote()
	m.Agent = MessageAgentOf(m.AgentName)
}

// DMSummary is one row of the conversation list: who it's with, and whether
// they have said anything you haven't read.
type DMSummary struct {
	ConversationID string `json:"conversationId"`
	OrgID          string `json:"orgId"`
	UserID         string `json:"userId"`
	Username       string `json:"username"`
	// Name es cómo se le llama: su nombre y, si no lo ha puesto, su usuario.
	// Para enseñar; `Username` sigue siendo para buscar e identificar.
	Name          string     `json:"name,omitempty"`
	Unread        int64      `json:"unread"`
	LastMessageAt *time.Time `json:"lastMessageAt,omitempty"`
	// Del otro, no tuyo: la lista de conversaciones existe para decidir a quién
	// escribir, y saber si está por aquí es la mitad de esa decisión.
	LastSeenAt *time.Time `json:"lastSeenAt,omitempty"`
	// El último mensaje, recortado, y de quién es: la línea de debajo del
	// nombre en la lista, como en WhatsApp (jose, 15-oct-2026).
	LastBody     string `json:"lastBody,omitempty"`
	LastAuthorID string `json:"lastAuthorId,omitempty"`
	// OtherReadAt: hasta dónde leyó **el otro**. Con esto la app pinta las
	// palomitas de leído en lo tuyo: leído es lo escrito antes de esta hora.
	OtherReadAt *time.Time `json:"otherReadAt,omitempty"`
	// Only in a group, where UserID and Username are empty and Name is the
	// group's. LastBody is the last line a person wrote; LastMessageAt also
	// counts cac's own lines, so a new group is not sorted last.
	Kind           string `json:"kind,omitempty"`
	MemberCount    int    `json:"memberCount,omitempty"`
	LastAuthorName string `json:"lastAuthorName,omitempty"`
}

// DMReadEvent: alguien leyó una conversación hasta `at`. Va sólo al otro.
type DMReadEvent struct {
	ConversationID string    `json:"conversationId"`
	UserID         string    `json:"userId"`
	At             time.Time `json:"at"`
}

// PresenceChangedData is the payload of `presence:changed`: somebody showed up
// and this is the moment their last-seen mark moved to.
type PresenceChangedData struct {
	UserID     string    `json:"userId"`
	LastSeenAt time.Time `json:"lastSeenAt"`
}

// DMAttachment: un fichero de una conversación directa (una captura pegada,
// un PDF). Lo ven **sólo las dos personas de la conversación**, no la org
// entera como un adjunto de canal: un directo es privado.
type DMAttachment struct {
	BaseModel
	ConversationID string `gorm:"type:varchar(36);index;not null" json:"conversationId"`
	// URL es la de nuestro proxy, relativa, como en canales y tareas.
	URL         string `gorm:"type:text"         json:"url"`
	Path        string `gorm:"type:text"         json:"-"`
	FileName    string `gorm:"type:varchar(255)" json:"fileName"`
	ContentType string `gorm:"type:varchar(120)" json:"contentType,omitempty"`
	Bytes       int64  `json:"bytes,omitempty"`
	UploadedBy  string `gorm:"type:varchar(36)" json:"uploadedBy,omitempty"`
}

// DMAttachmentRef: relativa a propósito, como ChatAttachmentRef.
func DMAttachmentRef(conversationID, attachmentID string) string {
	return "/api/v1/dm/" + conversationID + "/attachments/" + attachmentID + "/raw"
}

// BeforeCreate: ver ChatMessage.BeforeCreate.
func (m *DMMessage) BeforeCreate(tx *gorm.DB) error {
	m.CreatedVia = NormalizeVia(m.Via)
	return m.BaseModel.BeforeCreate(tx)
}
