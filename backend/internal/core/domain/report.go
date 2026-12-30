package domain

import (
	"encoding/json"
	"fmt"
	"strings"
	"time"
)

// ─── State machine ────────────────────────────────────────────────────────────

type ReportStatus string

const (
	ReportPending    ReportStatus = "pending"
	ReportInProgress ReportStatus = "in_progress"
	ReportResolved   ReportStatus = "resolved"
	ReportClosed     ReportStatus = "closed"
)

// reportTransitions is the single server-side source of truth (ported from
// portento's BUG_TICKET_VALID_TRANSITIONS). The app consumes it from an endpoint
// rather than duplicating it — avoids portento's client/server drift gotcha.
var reportTransitions = map[ReportStatus][]ReportStatus{
	ReportPending:    {ReportInProgress, ReportClosed},
	ReportInProgress: {ReportPending, ReportResolved, ReportClosed},
	ReportResolved:   {ReportInProgress, ReportClosed},
	ReportClosed:     {},
}

// The report vocabulary is being unified with portento's
// (open / in_progress / done / closed). The rename can't land in one step: the
// console is an installed desktop binary whose users update by hand, so a
// server that suddenly answered "open" would leave every older build with
// reports that match no kanban column — they'd silently vanish from the board.
//
// So the two names are accepted on input *before* the rename, and the old ones
// stay accepted *after* it. Only this map flips direction when the rename
// lands; every call site below keeps working untouched.
var statusAliases = map[ReportStatus]ReportStatus{
	"open": ReportPending,
	"done": ReportResolved,
}

// Canonical folds an accepted alias onto the stored vocabulary. An unknown
// value is returned unchanged so IsValid still rejects it.
func (s ReportStatus) Canonical() ReportStatus {
	if c, ok := statusAliases[s]; ok {
		return c
	}
	return s
}

func (s ReportStatus) IsValid() bool {
	_, ok := reportTransitions[s.Canonical()]
	return ok
}

// CanTransitionTo reports whether s → to is a legal transition. Both sides are
// folded first, so a client on either vocabulary gets the same answer.
func (s ReportStatus) CanTransitionTo(to ReportStatus) bool {
	for _, allowed := range reportTransitions[s.Canonical()] {
		if allowed == to.Canonical() {
			return true
		}
	}
	return false
}

// ReportTransitions returns a copy-safe view of the state machine for the
// shared endpoint the Tauri app consumes.
func ReportTransitions() map[ReportStatus][]ReportStatus { return reportTransitions }

// ─── Dos máquinas, y por qué ─────────────────────────────────────────────────

// ItemFlow dice qué reglas gobiernan una ficha.
//
// La tabla es una desde que reportes y tareas se unificaron, pero las reglas no
// pueden serlo. La máquina de arriba es estricta a propósito: protege lo que un
// **cliente** ve. Un ticket suyo no puede saltar de recién recibido a resuelto
// sin que nadie lo haya tocado, y cerrado es el final del camino porque reabrir
// algo que ya se le dijo que estaba cerrado es una promesa rota.
//
// Nada de eso aplica a una tarea que alguien levantó aquí dentro. Ahí un tablero
// es un tablero: se arrastra donde haga falta, y se reabre lo que se cerró por
// error. Aplicarle la máquina del cliente convirtió el check de las subtareas en
// un botón que no hacía nada — Open → Done no existe— sin decir por qué.
type ItemFlow string

const (
	// FlowClient: alguien de fuera lo ve. Manda la máquina estricta.
	FlowClient ItemFlow = "client"
	// FlowInternal: trabajo levantado en cac. Se mueve libremente.
	FlowInternal ItemFlow = "internal"
)

// internalTransitions: de cualquier sitio a cualquier sitio.
//
// Escrito entero y no calculado, para que se lea de un vistazo qué permite —la
// misma razón por la que el de arriba también se escribe entero— y para que
// añadir un estado obligue a decidir aquí en vez de heredar «todo vale» por
// descuido.
//
// **Cerrado no es terminal aquí**, y es la diferencia que más se nota: en el
// flujo de un cliente lo es, porque cerrar es algo que se le comunicó. Cerrar
// una tarea interna por error y no poder deshacerlo sería un fallo, no una
// garantía.
var internalTransitions = map[ReportStatus][]ReportStatus{
	ReportPending:    {ReportInProgress, ReportResolved, ReportClosed},
	ReportInProgress: {ReportPending, ReportResolved, ReportClosed},
	ReportResolved:   {ReportPending, ReportInProgress, ReportClosed},
	ReportClosed:     {ReportPending, ReportInProgress, ReportResolved},
}

// TransitionsFor: el mapa que gobierna este flujo.
func TransitionsFor(f ItemFlow) map[ReportStatus][]ReportStatus {
	if f == FlowInternal {
		return internalTransitions
	}
	return reportTransitions
}

// CanTransition sustituye a `CanTransitionTo` allí donde el flujo importa.
//
// El método de `ReportStatus` se queda: sólo conoce el estado, y por tanto sólo
// puede contestar por la máquina del cliente. Lo que faltaba era **preguntar por
// la ficha**, no por su estado.
func CanTransition(f ItemFlow, from, to ReportStatus) bool {
	if from.Canonical() == to.Canonical() {
		return true
	}
	for _, allowed := range TransitionsFor(f)[from.Canonical()] {
		if allowed == to.Canonical() {
			return true
		}
	}
	return false
}

// ─── Folio ────────────────────────────────────────────────────────────────────

// Folio is a report's public name: `acme-7`, the project's slug and its
// per-project number. It's what a reporter quotes back, what a tenant stores
// alongside its own record, and what ends up in an email — so the way it's spelt
// is a contract, not a formatting choice.
//
// Here rather than at each call site because it was built by hand in six of
// them; six copies of a name that has to match forever is five too many.
func Folio(projectSlug string, seq int) string {
	return fmt.Sprintf("%s-%d", projectSlug, seq)
}

// ─── Taxonomy ─────────────────────────────────────────────────────────────────

// A report carries three orthogonal labels beyond its status:
//
//   - Category — what kind of problem it is. A closed set, asked of the person
//     filing it, because they're the only one who knows.
//   - Priority — how urgently it should be handled. Also a closed set, but set
//     during triage rather than at capture: asked of a reporter, everything
//     comes back urgent.
//   - Area — which part of the product it belongs to. Free text on purpose:
//     "Sala de Operaciones" means something in one tenant and nothing in
//     another, so a global enum could never fit.
type ReportCategory string

const (
	CategoryBug         ReportCategory = "bug"
	CategoryUI          ReportCategory = "ui"
	CategoryPerformance ReportCategory = "performance"
	CategoryData        ReportCategory = "data"
	CategoryOther       ReportCategory = "other"
)

// ReportCategories is the source of truth, exposed over the API so clients
// don't keep their own copy and drift from it — the same reasoning as
// ReportTransitions.
func ReportCategories() []ReportCategory {
	return []ReportCategory{CategoryBug, CategoryUI, CategoryPerformance, CategoryData, CategoryOther}
}

// NormalizeCategory falls back to "other" rather than rejecting. Ingest is a
// public endpoint fed by third-party widgets; losing a real bug report over an
// unrecognised label would be a bad trade.
func NormalizeCategory(s string) ReportCategory {
	for _, c := range ReportCategories() {
		if string(c) == s {
			return c
		}
	}
	return CategoryOther
}

type ReportPriority string

const (
	ReportPriorityLow    ReportPriority = "low"
	ReportPriorityMedium ReportPriority = "medium"
	ReportPriorityHigh   ReportPriority = "high"
	ReportPriorityUrgent ReportPriority = "urgent"
)

// ReportPriorities is ordered low → urgent; clients render it in this order.
func ReportPriorities() []ReportPriority {
	return []ReportPriority{ReportPriorityLow, ReportPriorityMedium, ReportPriorityHigh, ReportPriorityUrgent}
}

func NormalizePriority(s string) ReportPriority {
	for _, p := range ReportPriorities() {
		if string(p) == s {
			return p
		}
	}
	return ReportPriorityMedium
}

// IsValid is for the admin API, which — unlike ingest — should refuse a value
// it doesn't understand instead of silently filing it as something else.
func (c ReportCategory) IsValid() bool { return NormalizeCategory(string(c)) == c }
func (p ReportPriority) IsValid() bool { return NormalizePriority(string(p)) == p }

// maxAreaLen matches the column width; longer input is cut rather than refused,
// for the same reason NormalizeCategory doesn't reject.
const maxAreaLen = 60

func NormalizeArea(s string) string {
	return cutRunes(s, maxAreaLen)
}

// cutRunes trims and cuts by characters, as varchar(n) counts them. Cutting by
// bytes could split an accented letter, and Postgres refuses the whole row.
func cutRunes(s string, n int) string {
	s = strings.TrimSpace(s)
	if r := []rune(s); len(r) > n {
		return strings.TrimSpace(string(r[:n]))
	}
	return s
}

const (
	maxTenantTags = 10
	maxTagLen     = 60 // task_tags.name
)

// NormalizeTenantTags drops blanks and repeats, whatever their case, and cuts
// the rest: like the other labels, they never cost a report.
func NormalizeTenantTags(in []string) []string {
	var out []string
	seen := map[string]bool{}
	for _, tag := range in {
		tag = cutRunes(tag, maxTagLen)
		if key := strings.ToLower(tag); tag != "" && !seen[key] && len(out) < maxTenantTags {
			seen[key] = true
			out = append(out, tag)
		}
	}
	return out
}

// ReportTaxonomy is what GET /reports/taxonomy answers: the closed sets a
// client may offer, straight from the constants above.
type ReportTaxonomy struct {
	Categories []ReportCategory `json:"categories"`
	Priorities []ReportPriority `json:"priorities"`
}

// ReportEventTarget is everything an emitted event needs, in one lookup: who
// to scope the live stream to, what to name the report, and where (if
// anywhere) to POST it.
type ReportEventTarget struct {
	OrgID     string
	ProjectID string
	Folio     string
	// Who filed it, in the host app's own terms. Carried on every event so a
	// receiver can route a notification without keeping its own
	// report → user index or calling back to ask.
	ReporterID   string
	ReporterName string
	// Title es cómo se llama la ficha, para que un aviso pueda nombrarla.
	//
	// Sin esto el cliente sólo tenía un identificador, y de ahí salían avisos
	// como «cambió el estado de un reporte» — cierto, inútil, y con tres
	// reportes abiertos ni siquiera dice cuál. Es el mismo arreglo que ya se
	// hizo con el chat, donde el servidor pasó a mandar el canal y el autor
	// porque la consola anunciaba «un mensaje en un canal».
	Title         string
	WebhookURL    string
	WebhookSecret string
}

type ReportCommentKind string

const (
	CommentKindUser   ReportCommentKind = "user"
	CommentKindSystem ReportCommentKind = "system"
)

// ─── Models ───────────────────────────────────────────────────────────────────

// ReportProject is one client website (portento, cliente-2, …) that ingests
// reports. The ingest key is write-only and shown to the admin exactly once.
type ReportProject struct {
	BaseModel
	OrgID            string `gorm:"type:varchar(36);index;not null"        json:"orgId"`
	Name             string `gorm:"type:varchar(120);not null"             json:"name"`
	Slug             string `gorm:"type:varchar(120);uniqueIndex;not null" json:"slug"`
	IngestKeyHash    []byte `gorm:"type:bytea;not null" json:"-"`
	RateLimitPerHour int    `gorm:"default:20"         json:"rateLimitPerHour"`
	// RateLimitPerReporterPerHour caps one person, where RateLimitPerHour caps
	// the whole project. Without it a single reporter can spend the project's
	// entire hourly budget and lock out everyone else — which is a worse outage
	// than the abuse the limit exists to stop, because the people it blocks are
	// the ones with something to report.
	//
	// There is no "off": it only applies to reports that carry a reporter id, so
	// a report that arrives without one is governed by the project ceiling alone
	// and needs no switch.
	RateLimitPerReporterPerHour int  `gorm:"default:10" json:"rateLimitPerReporterPerHour"`
	IsActive                    bool `gorm:"default:true"                           json:"isActive"`
	// DefaultAssigneeUserID: new reports are born assigned to this agent
	// (portento's DEFAULT_ASSIGNEE_ID behavior).
	DefaultAssigneeUserID *string `gorm:"type:varchar(36)" json:"defaultAssigneeUserId,omitempty"`
	// ListID is where this channel's items land on the board, once everything is
	// one kind of thing. Nullable: a project can exist before it has one, and the
	// contract test makes them that way.
	ListID *string `gorm:"type:varchar(36);index" json:"listId,omitempty"`
	// Outbound webhook, per project so each tenant only ever receives its own
	// events. The secret signs the body; it is write-only, like the ingest key.
	WebhookURL    string `gorm:"type:text"          json:"webhookUrl"`
	WebhookSecret string `gorm:"type:varchar(120)"  json:"-"`
	// TelemetryConfig: retención, reglas de salud y latido de la telemetría de
	// este proyecto. Vacía, todo como antes. Ver telemetry_health.go.
	TelemetryConfig TelemetryConfig `gorm:"type:jsonb;serializer:json" json:"telemetryConfig"`
}

// Report is a single bug report. seq is a short per-project folio (PROJ-123).
// Report is an Item that came in through a tenant's channel: it has a reporter,
// a public folio, and a webhook watching it.
//
// An alias, so there is one row and one set of rules. The contract test builds
// these structs directly and must keep compiling untouched — it is the proof
// that nothing outside noticed this move.
type Report = Item

// ReportComment is a public ItemComment: part of the conversation with whoever
// filed the report.
type ReportComment = ItemComment

// ReportImage is an uploaded screenshot. CommentID null = report gallery; set =
// inline in a comment. The `path` is the storage key returned by image-service.
// ReportImage is an ItemAttachment served through a signed, short-lived link —
// what a reporter with no account can open.
type ReportImage = ItemAttachment

// ─── Requests / Responses (report_projects admin) ─────────────────────────────

type CreateReportProjectRequest struct {
	OrgID                       string `json:"orgId"                 validate:"required"`
	Name                        string `json:"name"                  validate:"required,min=1,max=120"`
	Slug                        string `json:"slug"                  validate:"omitempty,min=1,max=120"`
	RateLimitPerHour            int    `json:"rateLimitPerHour"      validate:"omitempty,min=1,max=10000"`
	RateLimitPerReporterPerHour int    `json:"rateLimitPerReporterPerHour" validate:"omitempty,min=0,max=10000"`
	DefaultAssigneeUserID       string `json:"defaultAssigneeUserId" validate:"omitempty,uuid4"`
	WebhookURL                  string `json:"webhookUrl"            validate:"omitempty,url"`
	WebhookSecret               string `json:"webhookSecret"         validate:"omitempty,min=16,max=120"`
}

// UpdateReportProjectRequest es un PATCH de verdad: **lo que no mandas no se
// toca**.
//
// Todo puntero por eso. Antes eran valores, y omitir un campo lo reseteaba: un
// `PATCH` que sólo quisiera cambiar la bandeja **borraba el webhook y su
// secreto** y devolvía los límites a su defecto. Nada de eso avisaba.
//
// La regla, ahora explícita en los tres estados que puede tener un campo:
//
//   - **ausente** — se queda como está;
//   - **con valor** — se cambia;
//   - **vacío** (`""`, `[]`) — se borra, porque lo pediste.
//
// Borrar algo sin haberlo pedido es peor que obligar a pedirlo.
type UpdateReportProjectRequest struct {
	Name                        *string `json:"name"             validate:"omitempty,min=1,max=120"`
	RateLimitPerHour            *int    `json:"rateLimitPerHour" validate:"omitempty,min=1,max=10000"`
	RateLimitPerReporterPerHour *int    `json:"rateLimitPerReporterPerHour" validate:"omitempty,min=0,max=10000"`
	IsActive                    *bool   `json:"isActive"`
	// "" borra el responsable por defecto; un uuid lo pone.
	DefaultAssigneeUserID *string `json:"defaultAssigneeUserId" validate:"omitempty"`
	// ListID mueve la bandeja: en qué lista aparecen los reportes que llegan
	// por la key.
	//
	// Aquí el vacío **se rechaza** en vez de borrar, y es la única excepción a
	// la regla de arriba: un canal sin lista donde entregar pierde todo lo que
	// le manden, en silencio. Hasta ahora sólo la escribía una migración de
	// arranque, así que moverla requería SQL.
	ListID *string `json:"listId" validate:"omitempty,max=36"`
	// "" borra el webhook, y con él su secreto — pero sólo si lo mandas vacío
	// a propósito. El secreto se reemplaza únicamente cuando llega uno nuevo,
	// así que una edición corriente no lo pisa.
	WebhookURL    *string `json:"webhookUrl"    validate:"omitempty,url"`
	WebhookSecret *string `json:"webhookSecret" validate:"omitempty,min=16,max=120"`
	// TelemetryConfig reemplaza la configuración entera. Se valida en el
	// servicio (TelemetryConfig.Validate).
	TelemetryConfig *TelemetryConfig `json:"telemetryConfig"`
}

type ReportProjectResponse struct {
	ID                          string  `json:"id"`
	OrgID                       string  `json:"orgId"`
	Name                        string  `json:"name"`
	Slug                        string  `json:"slug"`
	RateLimitPerHour            int     `json:"rateLimitPerHour"`
	RateLimitPerReporterPerHour int     `json:"rateLimitPerReporterPerHour"`
	IsActive                    bool    `json:"isActive"`
	DefaultAssigneeUserID       *string `json:"defaultAssigneeUserId,omitempty"`
	// ListID is where this channel's incoming reports land.
	ListID     *string `json:"listId,omitempty"`
	WebhookURL string  `json:"webhookUrl"`
	// Whether a secret is set — never the value.
	WebhookConfigured bool            `json:"webhookConfigured"`
	TelemetryConfig   TelemetryConfig `json:"telemetryConfig"`
	CreatedAt         time.Time       `json:"createdAt"`
	// ReportsThisMonth es lo único que dice si una integración está viva. Un
	// canal configurado hace meses y otro que recibe a diario se ven idénticos
	// sin este número, y la diferencia entre ambos es justo lo que se quiere
	// saber al mirar esta pantalla.
	ReportsThisMonth int64 `json:"reportsThisMonth"`
}

// CreateReportProjectResult carries the plaintext ingest key returned exactly
// once at creation time (never persisted, only its HMAC is stored).
type CreateReportProjectResult struct {
	Project   ReportProjectResponse `json:"project"`
	IngestKey string                `json:"ingestKey"`
}

// ─── Ingest (public) ──────────────────────────────────────────────────────────

// IngestImage is one uploaded screenshot as received in the multipart body.
type IngestImage struct {
	FileName    string
	ContentType string
	Data        []byte
}

// IngestReportInput is the parsed public ingest payload.
type IngestReportInput struct {
	Title         string
	Description   string
	URL           string
	UserAgent     string
	Viewport      string
	ReporterName  string
	ReporterEmail string
	ReporterID    string   // host app's own user id (from reporter() callback)
	Origin        string   // "" / "user" | "system" (system reports dedup by title)
	Category      string   // normalized; unknown or empty becomes "other"
	Priority      string   // normalized; unknown or empty becomes "medium"
	Area          string   // free text, trimmed to 60 chars
	Tags          []string // normalized; see NormalizeTenantTags
	// Raw JSON strings from the widget (decision 4/7). Combined, server-redacted
	// and AES-GCM encrypted into reports.telemetry.
	TelemetryJSON string
	SnapshotJSON  string
	ContextJSON   string
	Images        []IngestImage
}

// IngestReportResult is the compact confirmation returned to the widget.
type IngestReportResult struct {
	ID     string `json:"id"`
	Seq    int    `json:"seq"`
	Folio  string `json:"folio"` // <project-slug>-<seq>
	Images int    `json:"images"`
	// Token is the per-report reporter token — the widget stores it so the
	// reporter can follow up (see status, read replies, respond). No email/login.
	Token string `json:"token"`
	// Deduped: a system report matched an open report with the same title; the
	// existing report is returned instead of creating a duplicate.
	Deduped bool `json:"deduped,omitempty"`
}

// UnreadRequest is the batch unread-count check the widget polls (one request
// for all the reporter's stored reports). since = unix seconds of last-seen.
type UnreadRequest struct {
	Items []UnreadItem `json:"items"`
}
type UnreadItem struct {
	ID    string `json:"id"`
	Token string `json:"token"`
	Since int64  `json:"since"`
}

// ─── Reporter-facing views (token-scoped, no internal fields) ─────────────────

type ReporterCommentView struct {
	Author string `json:"author"` // "you" | "team" | "system"
	// AuthorName is the person who answered, when we know it. Added alongside
	// Author rather than folded into it: the published widget types Author as
	// that closed union and switches on the literal, so a name there would be
	// rendered as "Team" and lost. Empty for "you" and "system", and never the
	// tenant's name — the reporter has no use for which app runs the board.
	AuthorName string                `json:"authorName,omitempty"`
	Body       string                `json:"body"`
	Images     []ReportImageResponse `json:"images,omitempty"`
	CreatedAt  time.Time             `json:"createdAt"`
}

// ReporterReportView is the reporter's own view of their report: status + the
// conversation. Deliberately omits telemetry, user agent, assignee and other
// reporters' data.
type ReporterReportView struct {
	ID          string                `json:"id"`
	Folio       string                `json:"folio"`
	Title       string                `json:"title"`
	Description string                `json:"description"`
	Status      ReportStatus          `json:"status"`
	CreatedAt   time.Time             `json:"createdAt"`
	UpdatedAt   time.Time             `json:"updatedAt"`
	Images      []ReportImageResponse `json:"images"`
	Comments    []ReporterCommentView `json:"comments"`
	// Token is set only when the one used to fetch this was near expiry: a
	// replacement, for the client to store in place of the old one. Empty the
	// rest of the time, so a client that ignores it simply keeps working until
	// its token actually runs out.
	Token string `json:"token,omitempty"`
}

// ─── Requests / Responses (reports admin) ─────────────────────────────────────

// ReportListQuery holds the GET /reports filters (all optional).
type ReportListQuery struct {
	// OrgID narrows to a single organization. It can only ever *narrow*: the
	// caller's membership is applied on top, so asking for an org you don't
	// belong to answers nothing. A superadmin belongs to none and sees all,
	// which is exactly the case this exists for — without it the dashboard
	// showed one tenant's reports while another tenant was selected.
	OrgID      string
	ProjectID  string
	Status     ReportStatus
	Category   ReportCategory
	Priority   ReportPriority
	AssigneeID string
	// ReporterID is the host app's own user id, as passed to ingest. It's what
	// lets a tenant build a "my reports" view without cac keeping a per-user
	// index: the caller already has the id from its own session.
	ReporterID string
	// Area and Tag match exactly what the tenant sent.
	Area   string
	Tag    string
	From   *time.Time
	To     *time.Time
	Limit  int
	Offset int
}

type ReportListItem struct {
	ID          string         `json:"id"`
	ProjectID   string         `json:"projectId"`
	ProjectSlug string         `json:"projectSlug"`
	ProjectName string         `json:"projectName"`
	Seq         int            `json:"seq"`
	Folio       string         `json:"folio" gorm:"-"`
	Title       string         `json:"title"`
	Status      ReportStatus   `json:"status"`
	Category    ReportCategory `json:"category"`
	Priority    ReportPriority `json:"priority"`
	Area        string         `json:"area"`
	// The labels this tenant sent, never the ones the team put on the card.
	TenantTags     []string   `json:"tags,omitempty" gorm:"serializer:json"`
	Origin         string     `json:"origin"`
	ReporterName   string     `json:"reporterName"`
	ReporterEmail  string     `json:"reporterEmail"`
	ReporterID     string     `json:"reporterId"`
	AssigneeUserID *string    `json:"assigneeUserId,omitempty"`
	AssigneeName   string     `json:"assigneeName,omitempty"`
	ImageCount     int        `json:"imageCount"` // gallery only (comment_id IS NULL)
	CommentCount   int        `json:"commentCount"`
	CreatedAt      time.Time  `json:"createdAt"`
	UpdatedAt      time.Time  `json:"updatedAt"`
	ResolvedAt     *time.Time `json:"resolvedAt,omitempty"`
}

type ReportListResult struct {
	Items  []ReportListItem `json:"items"`
	Total  int64            `json:"total"`
	Limit  int              `json:"limit"`
	Offset int              `json:"offset"`
}

// UpdateReportRequest: nil field = no change. AssigneeUserID "" = unassign.
type UpdateReportRequest struct {
	// Both vocabularies are listed on purpose — see statusAliases. The handler
	// folds the value before it reaches the service, so nothing downstream has
	// to know two names for the same state.
	Status         *ReportStatus `json:"status" validate:"omitempty,oneof=pending in_progress resolved closed open done"`
	AssigneeUserID *string       `json:"assigneeUserId"` // "" unassigns
	// Reason: como en MoveTaskRequest, el motivo de descartar una pieza.
	Reason string `json:"reason" validate:"max=2000"`
	// Triage fields. Unlike status they have no state machine — any value in
	// the set is reachable from any other.
	Category *ReportCategory `json:"category" validate:"omitempty,oneof=bug ui performance data other"`
	Priority *ReportPriority `json:"priority" validate:"omitempty,oneof=low medium high urgent"`
	Area     *string         `json:"area"`
}

// CommentAuthorKind tags who wrote a comment, so a client renders it instead of
// deducing it. Absent on system comments, which the comment's own Kind covers.
type CommentAuthorKind string

const (
	AuthorKindUser     CommentAuthorKind = "user"     // a cac account
	AuthorKindReporter CommentAuthorKind = "reporter" // whoever filed the report
	AuthorKindTenant   CommentAuthorKind = "tenant"   // a person at a tenant app
)

// CommentAuthor is the author of a comment, tagged.
//
// For a tenant, Name is asserted by that tenant and verified by nobody — the
// project key proves which app is speaking, not who at that app. So Name must
// never be rendered on its own: show it with ProjectName, or a tenant sending
// "admin" reads like the cac user of the same name.
type CommentAuthor struct {
	Kind CommentAuthorKind `json:"kind"`
	Name string            `json:"name,omitempty"`
	// Kind == user
	UserID string `json:"userId,omitempty"`
	// Kind == tenant
	ProjectID   string `json:"projectId,omitempty"`
	ProjectName string `json:"projectName,omitempty"`
	ExternalID  string `json:"externalId,omitempty"`
}

type ReportCommentResponse struct {
	ID     string            `json:"id"`
	Kind   ReportCommentKind `json:"kind"`
	Author *CommentAuthor    `json:"author,omitempty" gorm:"-"`
	// The flat fields below are what the installed app reads, and an installed
	// binary does not update itself. They stay until no deployment is on a build
	// that predates `author`.
	AuthorUserID *string               `json:"authorUserId,omitempty"`
	AuthorName   string                `json:"authorName,omitempty"`
	AuthorLabel  string                `json:"authorLabel,omitempty" gorm:"-"`
	Body         string                `json:"body"`
	Images       []ReportImageResponse `json:"images,omitempty" gorm:"-"`
	CreatedAt    time.Time             `json:"createdAt"`
	UpdatedAt    time.Time             `json:"updatedAt"`
	// DeletedAt marks a withdrawn comment. Only ever set in cac's own console:
	// the tenant and the reporter never receive these rows at all.
	DeletedAt *time.Time `json:"deletedAt,omitempty"`
	// Scan targets, folded into Author by the repository.
	//
	// Visibility is scan-only: the board reads it to say, line by line, who else
	// can see the reply. It stays out of the JSON because the only callers who
	// receive this shape over the wire are the tenant and the reporter, and they
	// are already sent nothing but public lines — telling them "this one is
	// public" would be noise at best.
	Visibility string `json:"-"`
	// Source: de qué fuera vino una línea de sistema («gh», «deploy»), el
	// prefijo de su `source_key`. Scan-only como Visibility: sólo lo lee el
	// tablero.
	Source string `json:"-"`
	// Via: por dónde entró (ItemComment.Via). Sólo para el tablero del equipo.
	Via string `json:"-"`
	// AgentRole, AgentModel, AgentSession: ItemComment.Agent, scan-only.
	AgentName    string `json:"-"`
	AgentRole    string `json:"-"`
	AgentModel   string `json:"-"`
	AgentSession string `json:"-"`
	// ActorName: en una línea de sistema, cómo se llama quien hizo lo que la
	// línea cuenta (hoy, un cambio de estado en una tarea interna). Scan-only,
	// como las de arriba y por la misma razón: sólo lo lee el tablero del
	// equipo. Esta forma es también la que reciben el tenant y el reporter, y a
	// ellos no se les dice qué compañero movió nada. Ver `tagAuthor`.
	ActorName          string `json:"-"`
	AuthorProjectID    string `json:"-"`
	AuthorProjectName  string `json:"-"`
	AuthorExternalID   string `json:"-"`
	AuthorExternalName string `json:"-"`
	ReporterName       string `json:"-"`
	ReporterID         string `json:"-"`
}

// TenantAuthor is who a tenant says is speaking, plus the project that proves
// which tenant it is. Grouped so the four values travel together and can't be
// passed in the wrong order.
type TenantAuthor struct {
	ProjectID   string
	ProjectSlug string
	ProjectName string
	// ExternalID / ExternalName come from the request and are asserted, not
	// verified. Empty means the tenant didn't say, and the reply is signed with
	// the project alone.
	ExternalID   string
	ExternalName string
}

type UpdateReportCommentRequest struct {
	Body string `json:"body" validate:"required,min=1"`
}

type ReportImageResponse struct {
	ID        string  `json:"id"`
	CommentID *string `json:"commentId,omitempty"`
	FileName  string  `json:"fileName"`
	// Vacío en las imágenes (siempre WebP). Con valor, es un documento (CSV,
	// Excel, PDF) que se ofrece como descarga, no como <img>.
	ContentType string    `json:"contentType,omitempty"`
	URL         string    `json:"url"` // short-lived HMAC-signed proxy URL
	CreatedAt   time.Time `json:"createdAt"`
}

type ReportDetailResponse struct {
	ID          string         `json:"id"`
	ProjectID   string         `json:"projectId"`
	ProjectSlug string         `json:"projectSlug"`
	Seq         int            `json:"seq"`
	Folio       string         `json:"folio"`
	Title       string         `json:"title"`
	Description string         `json:"description"`
	Status      ReportStatus   `json:"status"`
	Category    ReportCategory `json:"category"`
	Priority    ReportPriority `json:"priority"`
	Area        string         `json:"area"`
	// The labels this tenant sent, never the ones the team put on the card.
	TenantTags     []string `json:"tags,omitempty"`
	Origin         string   `json:"origin"`
	URL            string   `json:"url"`
	UserAgent      string   `json:"userAgent"`
	Viewport       string   `json:"viewport"`
	ReporterName   string   `json:"reporterName"`
	ReporterEmail  string   `json:"reporterEmail"`
	ReporterID     string   `json:"reporterId"`
	AssigneeUserID *string  `json:"assigneeUserId,omitempty"`
	// AssigneeName is here because the list already carries it and the detail
	// did not: a client showing a report had the id and no way to render a name
	// without fetching every user.
	AssigneeName string                  `json:"assigneeName,omitempty"`
	ResolvedAt   *time.Time              `json:"resolvedAt,omitempty"`
	CreatedAt    time.Time               `json:"createdAt"`
	UpdatedAt    time.Time               `json:"updatedAt"`
	Images       []ReportImageResponse   `json:"images"` // gallery (comment_id IS NULL)
	Comments     []ReportCommentResponse `json:"comments"`
	// Telemetry is the decrypted breadcrumbs blob ({telemetry,snapshot,context}),
	// null when none was captured or it has been purged. Only in the detail view.
	Telemetry json.RawMessage `json:"telemetry,omitempty"`
}

// OpenSubtasksBlock dice si una tarea no puede pasar a ese estado porque aún
// tiene subtareas abiertas.
//
// **«Hecho» y «cerrado», los dos, y en toda organización.** Hasta el
// 17-nov-2026 era una opción de la organización (`DoneNeedsSubtasksDone`) que
// sólo vigilaba «hecho» y dejaba cerrar siempre. Lo decidió jose ese día
// (command-and-control-387): un padre terminado o cerrado con trabajo abierto
// debajo es trabajo que deja de verse —sus subtareas no salen en la vista
// principal sin él—, así que primero se terminan o se cierran ellas. Quien
// quiere abandonar la tarea entera cierra sus subtareas y luego la cierra.
//
// «Abierta» es la que no está ni hecha ni cerrada: `open` es esa cuenta, y la
// hace `CountOpenSubtasks`.
//
// Reabrir nunca se impide, y quedarse en el mismo estado tampoco: reordenar
// una tarjeta dentro de «Hecho» no es terminar nada.
//
// Pura y aquí porque la comprueban las dos puertas que cambian un estado (el
// tablero y la pantalla de reportes) y la copia el core de las apps
// (`core/src/task/flow.rs`), que la consulta antes de pedir nada.
func OpenSubtasksBlock(from, to ReportStatus, open int64) bool {
	if open <= 0 || from.Canonical() == to.Canonical() {
		return false
	}
	return IsFinished(to.Canonical())
}

// OpenSubtasksReason: la frase, en inglés, con que el servidor dice ese
// rechazo. Lleva el motivo y la cuenta porque hay quien sólo imprime lo que
// contesta el servidor (un agente por el MCP, un tenant por su API): con «409»
// a secas no sabría qué hacer.
func OpenSubtasksReason(to ReportStatus, open int64) string {
	act := "mark this task done"
	if to.Canonical() == ReportClosed {
		act = "close this task"
	}
	if open == 1 {
		return "cannot " + act + ": 1 subtask is still open — finish or close it first"
	}
	return fmt.Sprintf("cannot %s: %d subtasks are still open — finish or close them first", act, open)
}
