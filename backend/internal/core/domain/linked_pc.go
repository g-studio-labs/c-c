package domain

import (
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"
)

// «Mi PC» (command-and-control-738): hablar desde el teléfono con las sesiones
// de Claude de tu computadora. Una PC vinculada es una conversación que sólo ve
// su dueño, con un acceso propio que no abre nada más de cac.

const (
	// LinkedPCTokenPrefix no es el de un token personal a propósito: la
	// autenticación normal no lo reconoce, así que el acceso de la PC no lee
	// nada de cac fuera de sus propias rutas.
	LinkedPCTokenPrefix = "cac_pc_"
	// PCSessionLive: una sesión que no pregunta en este tiempo se da por cerrada.
	PCSessionLive = 45 * time.Second
	// PCTakeDeadline: lo que tiene la elegida para tomar un mensaje antes de
	// que pase a otra, si hay otra.
	PCTakeDeadline = 90 * time.Second
	// PCLinkTTL: lo que vive el código del QR.
	PCLinkTTL = 2 * time.Minute
	// PCLinkExchangeGrace: margen para canjear lo confirmado justo al vencer.
	PCLinkExchangeGrace = time.Minute
	PCMessageMax        = 8000
	PCSessionsMax       = 32
)

// Los estados de un mensaje de la persona. Se derivan, no se guardan.
const (
	PCStatePending  = "pending"  // no hay sesión escuchando
	PCStateChoose   = "choose"   // hay varias y ninguna regla decide
	PCStateOffered  = "offered"  // entregado a una, sin acuse
	PCStateTaken    = "taken"    // la sesión lo tomó
	PCStateAnswered = "answered" // ya hay respuesta
	PCStateOrphaned = "orphaned" // lo tomó una sesión que se cerró sin contestar
)

// LinkedPC: una máquina de una persona.
type LinkedPC struct {
	BaseModel
	UserID    string `gorm:"type:varchar(36);not null;index"`
	Name      string `gorm:"type:varchar(60);not null"`
	OS        string `gorm:"type:varchar(16)"`
	TokenHash []byte `gorm:"type:bytea;not null;uniqueIndex"`
	RevokedAt *time.Time
	// ConnectedBy is the session family that gave this computer its access:
	// closing that session disconnects it.
	ConnectedBy string `gorm:"type:varchar(36);not null;default:''"`
	// LastSessionID: la que venía en la conversación.
	LastSessionID string `gorm:"type:varchar(80)"`
}

// PCMessage: un mensaje de la conversación. FromPC dice quién habla, y lo pone
// la credencial con la que entró, nunca el cuerpo de la petición.
type PCMessage struct {
	ID     string `gorm:"type:varchar(36);primaryKey"`
	PCID   string `gorm:"column:pc_id;type:varchar(36);not null;index:idx_pc_messages_pc,priority:1"`
	UserID string `gorm:"type:varchar(36);not null;index"`
	FromPC bool   `gorm:"column:from_pc;not null;default:false"`
	Body   string `gorm:"type:text;not null"`
	// SessionID: a quién se entregó (mensaje de la persona) o quién lo
	// escribió (de la PC).
	SessionID   string `gorm:"type:varchar(80)"`
	SessionName string `gorm:"type:varchar(60)"`
	// TargetSessionID: la que la persona eligió en la lista.
	TargetSessionID string `gorm:"type:varchar(80)"`
	OfferedAt       *time.Time
	TakenAt         *time.Time
	AnsweredAt      *time.Time
	// Tried: las sesiones que lo dejaron pasar, separadas por saltos de línea.
	Tried     string `gorm:"type:text"`
	ReplyToID string `gorm:"type:varchar(36)"`
	// A question asked from a request's card (command-and-control-779): the
	// request, its organization and what the person typed, without the header
	// the session receives.
	RequestID    string    `gorm:"type:varchar(36);index"`
	RequestOrgID string    `gorm:"type:varchar(36)"`
	Question     string    `gorm:"type:text"`
	CreatedAt    time.Time `gorm:"not null;index:idx_pc_messages_pc,priority:2"`
}

// PCSession: una sesión que declaró estar escuchando.
type PCSession struct {
	PCID      string `gorm:"column:pc_id;type:varchar(36);primaryKey"`
	SessionID string `gorm:"type:varchar(80);primaryKey"`
	Name      string `gorm:"type:varchar(60);not null"`
	// Topic sólo sirve para repartir: no da permisos.
	Topic      string    `gorm:"type:varchar(400)"`
	Primary    bool      `gorm:"column:is_primary;not null;default:false"`
	KeyHash    []byte    `gorm:"type:bytea;not null"`
	LastSeenAt time.Time `gorm:"not null"`
	CreatedAt  time.Time `gorm:"not null"`
}

// PCLink: un QR. Sólo se guarda el hash del código.
type PCLink struct {
	ID        string    `gorm:"type:varchar(36);primaryKey"`
	PCID      string    `gorm:"column:pc_id;type:varchar(36);not null;index"`
	UserID    string    `gorm:"type:varchar(36);not null;index"`
	CodeHash  []byte    `gorm:"type:bytea;not null;uniqueIndex"`
	ExpiresAt time.Time `gorm:"not null"`
	// Lo que dejó el teléfono que lo reclamó.
	ClaimedAt   *time.Time
	Challenge   string `gorm:"type:varchar(64)"`
	DeviceName  string `gorm:"type:varchar(64)"`
	DeviceOS    string `gorm:"type:varchar(16)"`
	Check       string `gorm:"column:check_code;type:varchar(8)"`
	ConfirmedAt *time.Time
	RejectedAt  *time.Time
	ExchangedAt *time.Time
	// RefreshID: la familia de la sesión que salió de este código.
	RefreshID string `gorm:"type:varchar(36)"`
	RevokedAt *time.Time
	CreatedAt time.Time `gorm:"not null"`
}

// ─── Reparto ─────────────────────────────────────────────────────────────────

// PCCandidate: una sesión viva a la que se le puede dar un mensaje.
type PCCandidate struct {
	ID, Name, Topic string
	Primary         bool
}

// PCRoute: lo que se sabe del mensaje para repartirlo.
type PCRoute struct {
	Body string
	// Target: la elegida en la lista.
	Target string
	// Last: la que venía en la conversación.
	Last string
	// Claimed: las sesiones con reclamo vivo de una tarea que el mensaje nombra.
	Claimed []string
	Tried   []string
}

var (
	pcMention = regexp.MustCompile(`(?:^|\s)@([a-z0-9][a-z0-9._-]*)`)
	pcWord    = regexp.MustCompile(`[\p{L}\p{N}][\p{L}\p{N}_-]*`)
	pcRef     = regexp.MustCompile(`\b([a-z][a-z0-9-]*)-([0-9]{1,6})\b`)
)

// PCTaskRefs: las tareas que nombra un mensaje.
func PCTaskRefs(body string) []TaskRef {
	var out []TaskRef
	for _, m := range pcRef.FindAllStringSubmatch(strings.ToLower(body), MaxTaskRefs) {
		if n, err := strconv.Atoi(m[2]); err == nil && n > 0 {
			out = append(out, TaskRef{Slug: m[1], Seq: n})
		}
	}
	return out
}

// PickPCSession elige **una** sesión, o ninguna si hay duda. En orden: la
// elegida en la lista o nombrada con @; la que venía en la conversación; la que
// tiene reclamada la tarea mencionada; la única cuyo tema coincide; la única
// viva; la principal.
func PickPCSession(route PCRoute, live []PCCandidate) string {
	var open []PCCandidate
	for _, c := range live {
		if !slices.Contains(route.Tried, c.ID) {
			open = append(open, c)
		}
	}
	has := func(id string) bool {
		return id != "" && slices.ContainsFunc(open, func(c PCCandidate) bool { return c.ID == id })
	}
	only := func(match func(PCCandidate) bool) string {
		found := ""
		for _, c := range open {
			if match(c) {
				if found != "" {
					return ""
				}
				found = c.ID
			}
		}
		return found
	}

	if has(route.Target) {
		return route.Target
	}
	body := strings.ToLower(route.Body)
	for _, m := range pcMention.FindAllStringSubmatch(body, -1) {
		name := strings.TrimRight(m[1], ".")
		if id := only(func(c PCCandidate) bool { return strings.ToLower(c.Name) == name }); id != "" {
			return id
		}
	}
	if has(route.Last) {
		return route.Last
	}
	if id := only(func(c PCCandidate) bool { return slices.Contains(route.Claimed, c.ID) }); id != "" {
		return id
	}
	words := map[string]bool{}
	for _, w := range pcWord.FindAllString(body, -1) {
		words[w] = true
	}
	if id := only(func(c PCCandidate) bool {
		return slices.ContainsFunc(pcWord.FindAllString(strings.ToLower(c.Topic), -1), func(w string) bool {
			// Las palabras cortas («de», «app») coinciden con cualquier cosa.
			return utf8.RuneCountInString(w) >= 4 && words[w]
		})
	}); id != "" {
		return id
	}
	if len(open) == 1 {
		return open[0].ID
	}
	return only(func(c PCCandidate) bool { return c.Primary })
}

// ─── DTOs ────────────────────────────────────────────────────────────────────

type ConnectPCRequest struct {
	Name string `json:"name" validate:"required,max=200"`
	OS   string `json:"os"   validate:"required,oneof=linux macos windows"`
}

type ConnectPCResponse struct {
	PC PCView `json:"pc"`
	// Token se devuelve una sola vez: la app lo guarda en el llavero.
	Token string `json:"token"`
}

type PCSessionView struct {
	SessionID string `json:"sessionId"`
	Name      string `json:"name"`
	Topic     string `json:"topic"`
	Primary   bool   `json:"primary"`
}

type PCView struct {
	ID        string          `json:"id"`
	Name      string          `json:"name"`
	OS        string          `json:"os"`
	Listening bool            `json:"listening"`
	Sessions  []PCSessionView `json:"sessions"`
	// Waiting: mensajes de la persona que ninguna sesión ha tomado.
	Waiting   int       `json:"waiting"`
	CreatedAt time.Time `json:"createdAt"`
}

type PCMessageView struct {
	ID          string    `json:"id"`
	FromPC      bool      `json:"fromPc"`
	Body        string    `json:"body"`
	SessionID   string    `json:"sessionId,omitempty"`
	SessionName string    `json:"sessionName,omitempty"`
	ReplyToID   string    `json:"replyToId,omitempty"`
	State       string    `json:"state,omitempty"`
	CreatedAt   time.Time `json:"createdAt"`
}

type PostPCMessageRequest struct {
	Body      string `json:"body"      validate:"required,max=8000"`
	SessionID string `json:"sessionId" validate:"max=80"`
}

type AssignPCMessageRequest struct {
	SessionID string `json:"sessionId" validate:"required,max=80"`
}

type RegisterPCSessionRequest struct {
	SessionID string `json:"sessionId" validate:"required,max=80"`
	Name      string `json:"name"      validate:"required,max=200"`
	Topic     string `json:"topic"     validate:"max=2000"`
	Primary   bool   `json:"primary"`
}

type RegisterPCSessionResponse struct {
	// Key: sin ella no se recibe ni se contesta a nombre de la sesión.
	Key  string `json:"key"`
	Name string `json:"name"`
}

type PCReplyRequest struct {
	Body    string `json:"body"    validate:"required,max=8000"`
	ReplyTo string `json:"replyTo" validate:"max=36"`
}

type PCMeResponse struct {
	PCID  string `json:"pcId"`
	Name  string `json:"name"`
	Owner string `json:"owner"`
}

type PCInbox struct {
	Owner    string          `json:"owner"`
	Messages []PCMessageView `json:"messages"`
}

type PCLinkCreated struct {
	LinkID    string    `json:"linkId"`
	Code      string    `json:"code"`
	QR        string    `json:"qr"`
	ExpiresAt time.Time `json:"expiresAt"`
}

const (
	PCLinkWaiting   = "waiting"
	PCLinkClaimed   = "claimed"
	PCLinkConfirmed = "confirmed"
	PCLinkRejected  = "rejected"
	PCLinkDone      = "done"
	PCLinkExpired   = "expired"
)

type PCLinkStatus struct {
	LinkID     string `json:"linkId"`
	Status     string `json:"status"`
	DeviceName string `json:"deviceName,omitempty"`
	DeviceOS   string `json:"deviceOs,omitempty"`
	Check      string `json:"check,omitempty"`
}

type ClaimPCLinkRequest struct {
	Code          string `json:"code"          validate:"required,max=200"`
	CodeChallenge string `json:"codeChallenge" validate:"required,len=43"`
	DeviceName    string `json:"deviceName"    validate:"max=512"`
	DeviceOS      string `json:"deviceOs"      validate:"required,oneof=android ios"`
}

// ClaimPCLinkResponse: a qué cuenta y a qué PC se va a entrar, para que la
// persona lo vea antes de seguir.
type ClaimPCLinkResponse struct {
	PCID      string    `json:"pcId"`
	PCName    string    `json:"pcName"`
	Account   string    `json:"account"`
	Check     string    `json:"check"`
	ExpiresAt time.Time `json:"expiresAt"`
}

type PCPhoneView struct {
	ID         string    `json:"id"`
	DeviceName string    `json:"deviceName"`
	DeviceOS   string    `json:"deviceOs"`
	LinkedAt   time.Time `json:"linkedAt"`
}
