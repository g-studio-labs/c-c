package domain

import "time"

// Compartir una página de documentación (con sus subpáginas) con alguien sin
// cuenta, por un enlace firmado que caduca y se revoca. Calca «Llamar con
// invitados» (call_invite.go): el enlace es `<id>.<firma>` y la vida del enlace
// vive en la fila, no en el token.
//
// Lo que abre es **el subárbol en vivo**: lo que se cuelgue debajo después de
// compartir también se ve, y lo que se tire a la papelera deja de verse. Lo
// decidió jose (command-and-control-496).

// DocShare es un enlace que abre una página y lo que cuelga de ella.
type DocShare struct {
	BaseModel
	OrgID     string `gorm:"type:varchar(36);index;not null" json:"orgId"`
	DocID     string `gorm:"type:varchar(36);index;not null" json:"docId"`
	PageID    string `gorm:"type:varchar(36);index;not null" json:"pageId"`
	CreatedBy string `gorm:"type:varchar(36);not null" json:"createdBy"`

	// Como en CallInvite: revocar es una escritura y no una lista negra, y el
	// enlace se puede volver a copiar sin guardar ningún secreto.
	ExpiresAt time.Time  `gorm:"index;not null" json:"expiresAt"`
	RevokedAt *time.Time `json:"revokedAt,omitempty"`

	// Lo de responder (command-and-control-577, D9). Un enlace sin modo es de
	// leer: es lo que eran todos los de antes, y la columna nace con ese valor.
	Mode string `gorm:"type:varchar(10);not null;default:'read'" json:"mode"`
	// Roster: los nombres que se le ofrecen a quien responde, para que elija el
	// suyo. Es una ayuda y no una valla: nadie se identifica de verdad, y toda
	// respuesta de fuera sale «sin verificar».
	Roster []string `gorm:"type:jsonb;serializer:json" json:"roster"`
	// Audience: a quién va el enlace («Equipo Demo», «Dra. Demo»). Un enlace
	// por audiencia: revocar a una no toca a la otra.
	Audience string `gorm:"type:varchar(40);not null;default:''" json:"audience"`
	// Sees: qué respuestas ve quien abre el enlace: las suyas (`link`) o las de
	// todos los enlaces de la página (`page`).
	Sees string `gorm:"type:varchar(10);not null;default:'link'" json:"sees"`
	// TaskID: la tarea cuyos seguidores se enteran de cada respuesta.
	TaskID *string `gorm:"type:varchar(36)" json:"taskId,omitempty"`
}

func (DocShare) TableName() string { return "doc_shares" }

// Live: si el enlace todavía abre algo.
func (s DocShare) Live(now time.Time) bool {
	return s.RevokedAt == nil && now.Before(s.ExpiresAt)
}

// ValidDocShareTTL: 1, 7 o 30 días, y nada más. Lo que no sea eso es un 400:
// el cliente ofrece esas tres, y un número libre dejaría colar un enlace de
// diez años.
func ValidDocShareTTL(hours int) bool {
	switch hours {
	case 24, 168, 720:
		return true
	}
	return false
}

// ─── Peticiones y respuestas ─────────────────────────────────────────────────

type CreateDocShareRequest struct {
	TTLHours int      `json:"ttlHours"`
	Mode     string   `json:"mode"`
	Roster   []string `json:"roster"`
	Audience string   `json:"audience"`
	Sees     string   `json:"sees"`
	TaskID   *string  `json:"taskId"`
}

const (
	// DocShareModeRespond: el enlace deja contestar a los puntos de la página.
	DocShareModeRespond = "respond"

	DocShareSeesLink = "link"
	DocShareSeesPage = "page"

	MaxRosterNames    = 30
	MaxRosterNameLen  = 60
	MaxShareAudience  = 40
	MaxResponderName  = 60
	MaxAmendedText    = 2000
	MaxPointMsgBody   = 4000
	MaxPointNote      = 500
	MaxPointTarget    = 500
	MaxPointSHA       = 64
	MaxSharedAnswerKB = 16
)

// UpdateDocShareRosterRequest: cambiar la lista de nombres de un enlace que
// ya existe (command-and-control-619). Reemplaza la lista entera.
type UpdateDocShareRosterRequest struct {
	Roster []string `json:"roster"`
}

// CanEditDocShareRoster: quién cambia la lista de nombres de un enlace. Quien
// lo abrió, si sigue pudiendo escribir en la organización, o un admin de ella.
// Más estrecho que revocar, que puede cualquiera que lea el documento: cerrar
// un enlace filtrado es urgente; ofrecer un nombre más a quien responde, no.
func CanEditDocShareRoster(sh DocShare, userID string, role OrgRole, superadmin bool) bool {
	if superadmin || role == OrgRoleAdmin {
		return true
	}
	return role.CanWrite() && userID != "" && userID == sh.CreatedBy
}

// DocShareCounts: lo que lleva contestado un enlace, contado en la base.
type DocShareCounts struct {
	ResponseCount  int        `json:"responseCount"`
	ResponderCount int        `json:"responderCount"`
	LastResponseAt *time.Time `json:"lastResponseAt"`
}

// DocShareResponse es el enlace para un miembro.
type DocShareResponse struct {
	ID            string    `json:"id"`
	PageID        string    `json:"pageId"`
	ExpiresAt     time.Time `json:"expiresAt"`
	CreatedBy     string    `json:"createdBy"`
	CreatedByName string    `json:"createdByName"`
	// Link es el token, no una URL: dónde se abre lo decide el cliente.
	Link     string   `json:"link"`
	Mode     string   `json:"mode"`
	Roster   []string `json:"roster"`
	Audience string   `json:"audience"`
	Sees     string   `json:"sees"`
	TaskID   *string  `json:"taskId,omitempty"`
	DocShareCounts
}

// OrgDocShareResponse: un enlace vivo en la lista de toda la organización
// (command-and-control-577), para tenerlos controlados desde un sitio. Lleva
// lo de la lista por página y, además, de dónde cuelga.
//
// `Mode` y `ResponseCount` existieron antes que las respuestas a propósito
// (salían `read` y `0`), y así la app nativa no cambió de contrato al llegar.
type OrgDocShareResponse struct {
	ID            string       `json:"id"`
	PageID        string       `json:"pageId"`
	PageTitle     string       `json:"pageTitle"`
	DocKind       DocOwnerKind `json:"docKind"`
	OwnerID       string       `json:"ownerId"`
	OwnerName     string       `json:"ownerName"`
	SpaceID       string       `json:"spaceId"`
	SpaceName     string       `json:"spaceName"`
	ExpiresAt     time.Time    `json:"expiresAt"`
	CreatedBy     string       `json:"createdBy"`
	CreatedByName string       `json:"createdByName"`
	Mode          string       `json:"mode"`
	Audience      string       `json:"audience"`
	Sees          string       `json:"sees"`
	Link          string       `json:"link"`
	// Roster: para editar los nombres desde la lista de la organización.
	Roster []string `json:"roster"`
	DocShareCounts
}

// DocShareModeRead: el enlace sólo deja leer. Es el modo de un enlace que no
// dice otro.
const DocShareModeRead = "read"

// EffectiveMode: un enlace sin modo (una fila de antes) es de leer.
func (s DocShare) EffectiveMode() string {
	if s.Mode == DocShareModeRespond {
		return DocShareModeRespond
	}
	return DocShareModeRead
}

// SeesPage: si el enlace ve las respuestas de todos los enlaces de la página.
func (s DocShare) SeesPage() bool { return s.Sees == DocShareSeesPage }

// PublicSharedDoc es lo que ve alguien de fuera.
//
// **Sin un solo id de organización, de doc ni de persona**, como
// PublicCallInvite. Los de las páginas sí van: hacen falta para pintar el árbol
// y no dicen nada que el propio enlace no abra ya.
type PublicSharedDoc struct {
	Title     string             `json:"title"`
	ExpiresAt time.Time          `json:"expiresAt"`
	Pages     []PublicSharedPage `json:"pages"`
	// Lo de responder. `Roster` sólo en modo responder; `Messages` según
	// `Sees`; `Cursor` es el último `seq` visto (ver PublicActivity).
	Mode     string               `json:"mode"`
	Audience string               `json:"audience,omitempty"`
	Roster   []string             `json:"roster,omitempty"`
	Messages []PublicPointMessage `json:"messages"`
	Cursor   int64                `json:"cursor"`
}

// PublicActivity: el sondeo de quien tiene la página abierta (D8). Lo nuevo
// desde `since`, el estado de cada punto y el hash de cada página, para avisar
// de que cambió sin mandar los cuerpos.
type PublicActivity struct {
	Messages []PublicPointMessage `json:"messages"`
	Pages    []PublicPageState    `json:"pages"`
	Cursor   int64                `json:"cursor"`
}

// PublicPageState: una página del árbol, sin su cuerpo.
type PublicPageState struct {
	ID       string        `json:"id"`
	BodyHash string        `json:"bodyHash"`
	Points   []PublicPoint `json:"points"`
}

// PublicSharedPage: una página del árbol compartido. La raíz va con
// `parentId: null` aunque en su documento cuelgue de otra: de fuera, el árbol
// empieza en ella.
type PublicSharedPage struct {
	ID       string  `json:"id"`
	ParentID *string `json:"parentId"`
	Title    string  `json:"title"`
	Body     string  `json:"body"`
	BodyHash string  `json:"bodyHash"`
	// Points: los del registro, vivos y retirados con mensajes visibles.
	Points []PublicPoint `json:"points"`
}
