package domain

import (
	"errors"
	"sort"
	"strings"
	"time"
	"unicode"

	"golang.org/x/text/unicode/norm"
)

// Lo que se contesta a los puntos de una página compartida
// (command-and-control-577, plan v2 D2–D7). El marcador y su parser viven en
// doc_points.go; aquí, lo que se guarda de cada punto y de cada mensaje, y
// las vistas que salen fuera.

// Estado de un punto, como lo marca un miembro o su agente.
const (
	PointOpen      = "open"
	PointApplied   = "applied"
	PointDiscarded = "discarded"

	// El estado que se enseña: `open` se parte en pendiente y respondido.
	PointStatePending   = "pending"
	PointStateAnswered  = "answered"
	PointStateApplied   = "applied"
	PointStateDiscarded = "discarded"

	VerdictApprove = "approve"
	VerdictReject  = "reject"

	// Clase de un mensaje del hilo: lo que alguien escribió, o la línea que
	// deja un cambio de estado (D7: también avanza el cursor).
	PointMsgMessage = "message"
	PointMsgStatus  = "status"

	// DocResponseKind: la clase del aviso de una respuesta de fuera, y el
	// `data.kind` de su evento en el diario.
	DocResponseKind = "doc_response"

	// Avisos de la sincronización que no son del parser.
	PointWarnReusedWithAnswers = "reused-with-answers"
)

// DocPagePoint: el registro de puntos de una página (D2). Una fila por id de
// marcador, y **nunca se borra**: un punto que desaparece del cuerpo queda
// retirado con su último texto, y si el id vuelve se des-retira.
type DocPagePoint struct {
	PageID  string   `gorm:"type:varchar(36);primaryKey" json:"pageId"`
	PointID string   `gorm:"type:varchar(20);primaryKey" json:"pointId"`
	DocID   string   `gorm:"type:varchar(36);index;not null" json:"docId"`
	Kind    string   `gorm:"type:varchar(10);not null" json:"kind"`
	Options []string `gorm:"type:jsonb;serializer:json" json:"options"`
	Text    string   `gorm:"type:varchar(1000);not null;default:''" json:"text"`
	Hash    string   `gorm:"type:varchar(64);not null;default:''" json:"hash"`
	// Target: el destino oculto (D3). **Sólo miembros**: el cuerpo es público,
	// y por eso esto no vive en él.
	Target *string `gorm:"type:varchar(500)" json:"target,omitempty"`

	Status      string     `gorm:"type:varchar(10);not null;default:'open'" json:"status"`
	StatusNote  string     `gorm:"type:varchar(500);not null;default:''" json:"statusNote"`
	AppliedSHA  string     `gorm:"type:varchar(64);not null;default:''" json:"appliedSha"`
	StatusBy    string     `gorm:"type:varchar(36);not null;default:''" json:"statusBy"`
	StatusAt    *time.Time `json:"statusAt"`
	RetiredAt   *time.Time `json:"retiredAt"`
	FirstSeenAt time.Time  `gorm:"not null" json:"firstSeenAt"`
	UpdatedAt   time.Time  `json:"updatedAt"`
}

func (DocPagePoint) TableName() string { return "doc_page_points" }

// DocPointMessage: un mensaje del hilo de un punto (D4). Sólo se añade.
//
// El `seq` es **por documento**, no por página como decía el plan: el sondeo
// de un enlace mira todas las páginas de su árbol con un solo cursor, y todas
// son del mismo documento. Se toma con la fila del documento bloqueada (ver
// repository.AddPointMessage), así que no tiene huecos ni se confirma al revés.
type DocPointMessage struct {
	ID      string `gorm:"type:varchar(36);primaryKey" json:"id"`
	OrgID   string `gorm:"type:varchar(36);not null;index" json:"orgId"`
	DocID   string `gorm:"type:varchar(36);not null;uniqueIndex:idx_docpointmsg_seq,priority:1" json:"docId"`
	PageID  string `gorm:"type:varchar(36);not null;index" json:"pageId"`
	PointID string `gorm:"type:varchar(20);not null;default:''" json:"pointId"`
	Seq     int64  `gorm:"not null;uniqueIndex:idx_docpointmsg_seq,priority:2" json:"seq"`
	Kind    string `gorm:"type:varchar(10);not null;default:'message'" json:"kind"`

	// De fuera: el enlace y quien responde. De dentro: el miembro (o su agente).
	ShareID      *string `gorm:"type:varchar(36);index" json:"shareId,omitempty"`
	ResponderID  *string `gorm:"type:varchar(36);index" json:"responderId,omitempty"`
	AuthorUserID *string `gorm:"type:varchar(36)" json:"authorUserId,omitempty"`
	ViaAgent     bool    `gorm:"not null;default:false" json:"viaAgent"`

	Verdict     *string `gorm:"type:varchar(10)" json:"verdict,omitempty"`
	Choice      *string `gorm:"type:varchar(20)" json:"choice,omitempty"`
	AmendedText *string `gorm:"type:varchar(2000)" json:"amendedText,omitempty"`
	Body        *string `gorm:"type:varchar(4000)" json:"body,omitempty"`
	// Status: en una línea de estado, a qué estado pasó el punto.
	Status *string `gorm:"type:varchar(10)" json:"status,omitempty"`

	AttachmentPath        *string `gorm:"type:varchar(500)" json:"-"`
	AttachmentName        *string `gorm:"type:varchar(255)" json:"attachmentName,omitempty"`
	AttachmentContentType *string `gorm:"type:varchar(100)" json:"attachmentContentType,omitempty"`
	AttachmentBytes       int64   `gorm:"not null;default:0" json:"attachmentBytes"`
	// Files: los ficheros de un mensaje desde que caben varios (P13). Las
	// columnas `Attachment*` de arriba son las de un mensaje de antes, que se
	// sigue leyendo igual: AttachedFiles junta las dos.
	Files []DocPointMessageFile `gorm:"foreignKey:MessageID" json:"-"`

	NameAtTime string `gorm:"type:varchar(60);not null;default:''" json:"nameAtTime"`
	// BaseHash: el bodyHash de la página que vio quien escribió. BaseStale: si
	// ya no era el vigente al llegar (D8: se acepta igual y se pega al punto).
	BaseHash  string `gorm:"type:varchar(64);not null;default:''" json:"baseHash"`
	BaseStale bool   `gorm:"not null;default:false" json:"baseStale"`
	// PointHash: el del punto al escribir, **del registro**, nunca del cliente.
	PointHash string    `gorm:"type:varchar(64);not null;default:''" json:"pointHash"`
	CreatedAt time.Time `json:"createdAt"`
}

func (DocPointMessage) TableName() string { return "doc_point_messages" }

// DocPointMessageFile: un fichero de un mensaje. `Path` es la llave del
// almacén, aleatoria y nunca el nombre que llegó; `ContentType`, el que dijeron
// los bytes. `ShareID` e `IPHash` cuentan las subidas por hora en la base, que
// es lo que vale con dos réplicas (el limitador en memoria no lo ve).
type DocPointMessageFile struct {
	ID          string    `gorm:"type:varchar(36);primaryKey"`
	MessageID   string    `gorm:"type:varchar(36);not null;index"`
	DocID       string    `gorm:"type:varchar(36);not null;index"`
	ShareID     *string   `gorm:"type:varchar(36);index:idx_docpointfile_share_time,priority:1"`
	IPHash      string    `gorm:"type:varchar(64);not null;default:''"`
	Position    int       `gorm:"not null;default:0"`
	Path        string    `gorm:"type:varchar(500);not null"`
	FileName    string    `gorm:"type:varchar(255);not null;default:''"`
	ContentType string    `gorm:"type:varchar(100);not null;default:''"`
	Bytes       int64     `gorm:"not null;default:0"`
	CreatedAt   time.Time `gorm:"not null;index:idx_docpointfile_share_time,priority:2"`
}

func (DocPointMessageFile) TableName() string { return "doc_point_message_files" }

// AttachedFiles: los ficheros de un mensaje en su orden. El de la columna
// vieja (un mensaje de antes de que cupieran varios) va primero.
func (m DocPointMessage) AttachedFiles() []DocPointMessageFile {
	out := make([]DocPointMessageFile, 0, len(m.Files)+1)
	if m.AttachmentPath != nil {
		out = append(out, DocPointMessageFile{
			MessageID: m.ID, DocID: m.DocID, ShareID: m.ShareID, Path: *m.AttachmentPath,
			FileName: derefStr(m.AttachmentName), ContentType: derefStr(m.AttachmentContentType),
			Bytes: m.AttachmentBytes, CreatedAt: m.CreatedAt,
		})
	}
	files := append([]DocPointMessageFile(nil), m.Files...)
	sort.SliceStable(files, func(i, j int) bool { return files[i].Position < files[j].Position })
	return append(out, files...)
}

func derefStr(p *string) string {
	if p == nil {
		return ""
	}
	return *p
}

// PointAttachments: lo que se enseña de los ficheros de un mensaje. `url`
// sólo para un miembro (la ruta con la que su token lo baja), vacío fuera.
func PointAttachments(m DocPointMessage, url func(n int) string) []PointAttachment {
	files := m.AttachedFiles()
	out := make([]PointAttachment, 0, len(files))
	for i, f := range files {
		a := PointAttachment{FileName: f.FileName, ContentType: f.ContentType, Bytes: f.Bytes}
		if url != nil {
			a.URL = url(i)
		}
		out = append(out, a)
	}
	return out
}

// Outside: si lo escribió alguien de fuera, por un enlace.
func (m DocPointMessage) Outside() bool { return m.ResponderID != nil }

// DocShareResponder: quien responde por un enlace (D6). Lo identifica una
// llave que guarda su navegador; aquí sólo su hash.
type DocShareResponder struct {
	ID         string    `gorm:"type:varchar(36);primaryKey"`
	ShareID    string    `gorm:"type:varchar(36);not null;uniqueIndex:idx_docresponder_key,priority:1"`
	KeyHash    string    `gorm:"type:varchar(64);not null;uniqueIndex:idx_docresponder_key,priority:2"`
	Name       string    `gorm:"type:varchar(60);not null;default:''"`
	CreatedAt  time.Time `gorm:"not null"`
	LastSeenAt time.Time `gorm:"not null"`
}

func (DocShareResponder) TableName() string { return "doc_share_responders" }

// ─── Vistas ──────────────────────────────────────────────────────────────────

// PublicPoint: un punto como lo ve alguien de fuera. **Sin destino, sin sha y
// sin ningún id interno.** Una prueba recorre el JSON.
type PublicPoint struct {
	ID         string         `json:"id"`
	Kind       string         `json:"kind"`
	Options    []string       `json:"options"`
	Text       string         `json:"text"`
	Status     string         `json:"status"`
	StatusNote string         `json:"statusNote,omitempty"`
	StatusAt   *time.Time     `json:"statusAt,omitempty"`
	Retired    bool           `json:"retired"`
	Consensus  PointConsensus `json:"consensus"`
}

// PublicPointMessage: un mensaje como lo ve alguien de fuera. El nombre, si es
// del equipo y si es suyo; nunca de qué enlace, qué responder ni qué usuario.
type PublicPointMessage struct {
	ID          string  `json:"id"`
	Seq         int64   `json:"seq"`
	PageID      string  `json:"pageId"`
	Point       string  `json:"point"`
	Kind        string  `json:"kind"`
	Name        string  `json:"name"`
	Team        bool    `json:"team"`
	Verified    bool    `json:"verified"`
	ViaAgent    bool    `json:"viaAgent"`
	Mine        bool    `json:"mine"`
	Verdict     *string `json:"verdict,omitempty"`
	Choice      *string `json:"choice,omitempty"`
	AmendedText *string `json:"amendedText,omitempty"`
	Body        *string `json:"body,omitempty"`
	Status      *string `json:"status,omitempty"`
	// Attachment: el primero, para quien lee de antes de P13. Attachments:
	// todos, en orden; el índice es el `{n}` de su ruta.
	Attachment  *PointAttachment  `json:"attachment,omitempty"`
	Attachments []PointAttachment `json:"attachments,omitempty"`
	Stale       bool              `json:"stale"`
	CreatedAt   time.Time         `json:"createdAt"`
}

// PointAttachment: lo que se enseña del adjunto de un mensaje.
type PointAttachment struct {
	FileName    string `json:"fileName"`
	ContentType string `json:"contentType"`
	Bytes       int64  `json:"bytes"`
	URL         string `json:"url,omitempty"`
}

// PointConsensus: lo que dicen las respuestas, calculado y nunca guardado (D5).
// Nadie lo convierte en «aprobado» solo: es lo que se lee para decidir.
type PointConsensus struct {
	// State: none, approved, rejected, disagreement (aprobar y elegir),
	// agreement (elegir), answered (dato).
	State   string           `json:"state"`
	Votes   []ConsensusVote  `json:"votes"`
	Counts  map[string]int   `json:"counts,omitempty"`
	Amended []ConsensusAmend `json:"amended,omitempty"`
}

type ConsensusVote struct {
	Name    string `json:"name"`
	Verdict string `json:"verdict,omitempty"`
	Choice  string `json:"choice,omitempty"`
}

type ConsensusAmend struct {
	Name string `json:"name"`
	Text string `json:"text"`
}

const (
	ConsensusNone         = "none"
	ConsensusApproved     = "approved"
	ConsensusRejected     = "rejected"
	ConsensusDisagreement = "disagreement"
	ConsensusAgreement    = "agreement"
	ConsensusAnswered     = "answered"
)

// Consensus: sobre **el último voto de cada quien** de los mensajes de fuera
// de un punto, en orden de `seq`. Un mensaje de un miembro no vota.
//
//   - aprobar: aprobado con algún sí y ningún no; rechazado al revés; en
//     desacuerdo con de los dos.
//   - elegir: el recuento por opción (y «ninguna» como `reject`); acuerdo si
//     todos eligieron lo mismo.
//   - dato: respondido si hay algún texto o adjunto de fuera.
func Consensus(kind string, msgs []DocPointMessage) PointConsensus {
	out := PointConsensus{State: ConsensusNone, Votes: []ConsensusVote{}}
	type vote struct {
		name, verdict, choice, amended string
	}
	last := map[string]vote{}
	order := []string{}
	answered := false
	for _, m := range msgs {
		if !m.Outside() || m.Kind == PointMsgStatus {
			continue
		}
		if (m.Body != nil && *m.Body != "") || len(m.AttachedFiles()) > 0 {
			answered = true
		}
		if m.Verdict == nil && m.Choice == nil {
			continue
		}
		who := *m.ResponderID
		if _, seen := last[who]; !seen {
			order = append(order, who)
		}
		v := vote{name: m.NameAtTime}
		if m.Verdict != nil {
			v.verdict = *m.Verdict
		}
		if m.Choice != nil {
			v.choice = *m.Choice
		}
		if m.AmendedText != nil {
			v.amended = *m.AmendedText
		}
		last[who] = v
	}
	if kind == PointKindData {
		if answered {
			out.State = ConsensusAnswered
		}
		return out
	}
	yes, no := 0, 0
	choices := map[string]int{}
	for _, who := range order {
		v := last[who]
		out.Votes = append(out.Votes, ConsensusVote{Name: v.name, Verdict: v.verdict, Choice: v.choice})
		if v.amended != "" {
			out.Amended = append(out.Amended, ConsensusAmend{Name: v.name, Text: v.amended})
		}
		switch {
		case v.choice != "":
			choices[v.choice]++
			yes++
		case v.verdict == VerdictApprove:
			yes++
		case v.verdict == VerdictReject:
			no++
		}
	}
	if kind == PointKindChoose {
		if no > 0 {
			choices[VerdictReject] = no
		}
		if len(choices) > 0 {
			out.Counts = choices
		}
		switch {
		case yes+no == 0:
		case len(choices) == 1 && no > 0:
			out.State = ConsensusRejected
		case len(choices) == 1:
			out.State = ConsensusAgreement
		default:
			out.State = ConsensusDisagreement
		}
		return out
	}
	switch {
	case yes > 0 && no > 0:
		out.State = ConsensusDisagreement
	case yes > 0:
		out.State = ConsensusApproved
	case no > 0:
		out.State = ConsensusRejected
	}
	return out
}

// PointState: el estado que se enseña. `open` es pendiente hasta que llega
// algo de fuera, y respondido después.
func PointState(status string, outsideMessages int) string {
	switch status {
	case PointApplied:
		return PointStateApplied
	case PointDiscarded:
		return PointStateDiscarded
	}
	if outsideMessages > 0 {
		return PointStateAnswered
	}
	return PointStatePending
}

// ─── Lo que se pide al contestar ─────────────────────────────────────────────

// PointAnswer: lo que alguien de fuera manda. Por JSON (≤16 KB, campos
// desconocidos fuera) o por multipart con `file`.
type PointAnswer struct {
	PageID      string  `json:"pageId"`
	Point       string  `json:"point"`
	BaseHash    string  `json:"baseHash"`
	Name        string  `json:"name"`
	Verdict     *string `json:"verdict,omitempty"`
	Choice      *string `json:"choice,omitempty"`
	AmendedText *string `json:"amendedText,omitempty"`
	Body        *string `json:"body,omitempty"`
	// ClientIP: de dónde llegó, para el tope de subidas por hora. Nunca viaja
	// en JSON ni se guarda en claro.
	ClientIP string `json:"-"`
}

// PointError: un «no» con su motivo legible. Code es la clave estable que lee
// el cliente; Reason, la frase para quien mira.
type PointError struct {
	Code   string
	Reason string
}

func (e *PointError) Error() string { return e.Code + ": " + e.Reason }

const (
	PointErrUnknown         = "point-unknown"
	PointErrFieldNotAllowed = "field-not-allowed"
	PointErrEmpty           = "answer-empty"
	PointErrTooLong         = "too-long"
	PointErrName            = "name-required"
	PointErrBadStatus       = "bad-status"
)

func pointErr(code, reason string) error { return &PointError{Code: code, Reason: reason} }

// AsPointError: el PointError de un error, si lo es.
func AsPointError(err error) (*PointError, bool) {
	var pe *PointError
	if errors.As(err, &pe) {
		return pe, true
	}
	return nil, false
}

// CleanText: el texto de fuera como dato. NFC, sin caracteres de control salvo
// salto de línea y tabulador, y sin espacios a los lados. No se escapa nada:
// quien lo pinta lo pinta como texto, nunca como HTML ni markdown.
func CleanText(s string) string {
	s = norm.NFC.String(strings.ToValidUTF8(s, ""))
	s = strings.Map(func(r rune) rune {
		if r == '\n' || r == '\t' {
			return r
		}
		if unicode.IsControl(r) || r == ' ' || r == ' ' {
			return -1
		}
		return r
	}, s)
	return strings.TrimSpace(s)
}

// CleanName: un nombre en una sola línea y sin caracteres de formato (Cf): un
// U+202E da la vuelta a lo que sigue y un U+200B no se ve, y con ellos un
// nombre de fuera se hace pasar por otro de la lista. En el cuerpo se dejan,
// porque el U+200D une los emoji compuestos.
func CleanName(s string) string {
	s = strings.Map(func(r rune) rune {
		if unicode.Is(unicode.Cf, r) {
			return -1
		}
		return r
	}, CleanText(s))
	return strings.Join(strings.Fields(s), " ")
}

func runes(s string) int { return len([]rune(s)) }

// NormalizeAnswer limpia los textos de una respuesta y comprueba lo que admite
// el tipo del punto (D4). `point` es nil para el comentario general de la
// página. `withFile` dice si trae adjunto. Devuelve la respuesta limpia.
//
//   - aprobar: veredicto; «con este texto» sólo con un sí.
//   - elegir: una de las opciones, o `reject` («ninguna»); «con este texto»
//     también vale con una opción.
//   - dato: texto y/o adjunto.
//   - todos los puntos: un comentario solo, y ficheros (P13: «súbanla aquí»
//     tiene que ser cierto en cualquier punto). El comentario general no.
func NormalizeAnswer(a PointAnswer, point *DocPagePoint, withFile bool) (PointAnswer, error) {
	a.Name = CleanName(a.Name)
	if a.Name == "" {
		return a, pointErr(PointErrName, "say who you are: the name is required")
	}
	if runes(a.Name) > MaxResponderName {
		return a, pointErr(PointErrTooLong, "the name is longer than 60 characters")
	}
	clean := func(p *string, max int, what string) (*string, error) {
		if p == nil {
			return nil, nil
		}
		v := CleanText(*p)
		if v == "" {
			return nil, nil
		}
		if runes(v) > max {
			return nil, pointErr(PointErrTooLong, what+" is too long")
		}
		return &v, nil
	}
	var err error
	if a.Body, err = clean(a.Body, MaxPointMsgBody, "the comment"); err != nil {
		return a, err
	}
	if a.AmendedText, err = clean(a.AmendedText, MaxAmendedText, "the amended text"); err != nil {
		return a, err
	}
	if a.Verdict != nil && *a.Verdict == "" {
		a.Verdict = nil
	}
	if a.Choice != nil && *a.Choice == "" {
		a.Choice = nil
	}
	if a.Verdict == nil && a.Choice == nil && a.AmendedText == nil && a.Body == nil && !withFile {
		return a, pointErr(PointErrEmpty, "the answer is empty")
	}
	if a.Verdict != nil && *a.Verdict != VerdictApprove && *a.Verdict != VerdictReject {
		return a, pointErr(PointErrFieldNotAllowed, "the verdict is approve or reject")
	}
	kind := ""
	if point != nil {
		kind = point.Kind
	}
	notAllowed := func(reason string) (PointAnswer, error) {
		return a, pointErr(PointErrFieldNotAllowed, reason)
	}
	switch kind {
	case "":
		if a.Verdict != nil || a.Choice != nil || a.AmendedText != nil || withFile {
			return notAllowed("the general comment of a page only takes a comment")
		}
	case PointKindApprove:
		if a.Choice != nil {
			return notAllowed("this point is approved or rejected, not chosen")
		}
		if a.AmendedText != nil && (a.Verdict == nil || *a.Verdict != VerdictApprove) {
			return notAllowed("an amended text goes with a yes")
		}
	case PointKindChoose:
		if a.Verdict != nil && *a.Verdict == VerdictApprove {
			return notAllowed("this point is answered by choosing an option")
		}
		if a.Choice != nil {
			if a.Verdict != nil {
				return notAllowed("an option or none, not both")
			}
			found := false
			for _, o := range point.Options {
				if o == *a.Choice {
					found = true
				}
			}
			if !found {
				return notAllowed("that option is not one of " + strings.Join(point.Options, ", "))
			}
		}
		if a.AmendedText != nil && a.Choice == nil {
			return notAllowed("an amended text goes with an option")
		}
	case PointKindData:
		if a.Verdict != nil || a.Choice != nil || a.AmendedText != nil {
			return notAllowed("this point takes a text or a file")
		}
	}
	return a, nil
}

// MemberReply: lo que un miembro (o su agente) escribe en un punto. El equipo
// propone, no vota: sólo texto y, si acaso, un adjunto.
type MemberReply struct {
	Body string `json:"body"`
}

// SetPointRequest: cambiar el estado o el destino de un punto (P4).
type SetPointRequest struct {
	Status *string `json:"status"`
	Note   *string `json:"note"`
	SHA    *string `json:"sha"`
	Target *string `json:"target"`
}

// ValidPointStatus: los tres que se guardan.
func ValidPointStatus(s string) bool {
	return s == PointOpen || s == PointApplied || s == PointDiscarded
}

// ─── Lo que ven los miembros y su agente (P4) ────────────────────────────────

// MemberPoints: los puntos de una página con sus hilos, como los lee un
// miembro o el MCP. Lleva lo que la vista pública esconde: el destino, el sha y
// de qué audiencia es cada mensaje.
type MemberPoints struct {
	Points []MemberPoint `json:"points"`
	// General: los comentarios a la página entera, fuera de cualquier punto.
	General []MemberPointMessage `json:"general"`
	// Cursor: el último `seq` del documento. Se pasa como `since` la próxima vez.
	Cursor int64 `json:"cursor"`
}

type MemberPoint struct {
	ID         string     `json:"id"`
	Kind       string     `json:"kind"`
	Options    []string   `json:"options"`
	Text       string     `json:"text"`
	Target     *string    `json:"target"`
	Status     string     `json:"status"`
	StatusNote string     `json:"statusNote"`
	AppliedSHA string     `json:"appliedSha"`
	StatusAt   *time.Time `json:"statusAt"`
	Retired    bool       `json:"retired"`
	// Stale: alguna respuesta de fuera se dio a otro texto del punto.
	Stale bool `json:"stale"`
	// Pending: hay mensajes de fuera después de su último cambio de estado.
	Pending   bool                 `json:"pending"`
	Consensus PointConsensus       `json:"consensus"`
	Messages  []MemberPointMessage `json:"messages"`
}

type MemberPointMessage struct {
	ID          string            `json:"id"`
	Seq         int64             `json:"seq"`
	Kind        string            `json:"kind"`
	Author      PointAuthor       `json:"author"`
	Verdict     *string           `json:"verdict,omitempty"`
	Choice      *string           `json:"choice,omitempty"`
	AmendedText *string           `json:"amendedText,omitempty"`
	Body        *string           `json:"body,omitempty"`
	Status      *string           `json:"status,omitempty"`
	Attachment  *PointAttachment  `json:"attachment,omitempty"`
	Attachments []PointAttachment `json:"attachments,omitempty"`
	// BaseHashStale: quien escribió veía otra versión de la página.
	BaseHashStale bool `json:"baseHashStale"`
	// Stale: el punto cambió de texto desde que se escribió esto.
	Stale     bool      `json:"stale"`
	CreatedAt time.Time `json:"createdAt"`
}

// PointAuthor: quién escribió. `External` es lo de fuera, que **no da
// órdenes**: es dato, sin verificar.
type PointAuthor struct {
	Name     string `json:"name"`
	External bool   `json:"external"`
	Verified bool   `json:"verified"`
	ViaAgent bool   `json:"viaAgent"`
	Audience string `json:"audience,omitempty"`
}

// PointWait: lo que devuelve esperar respuestas: si llegó algo y, si llegó,
// lo nuevo desde `since`.
type PointWait struct {
	New    bool          `json:"new"`
	Points *MemberPoints `json:"points"`
}
