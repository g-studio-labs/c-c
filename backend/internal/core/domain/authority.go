package domain

import (
	_ "embed"
	"encoding/json"
	"errors"
	"sort"
	"strings"
	"time"
)

// El mapa de autoridad (command-and-control-605). Un agente declara **qué
// acción** va a hacer y **sobre qué superficie**; la clase la calcula el
// servidor con estas reglas, nunca el agente:
//
//	1 · actúa solo           — reversible e interno: no hay pedido.
//	2 · actúa y avisa        — con respaldo y vuelta atrás: no hay pedido, hay registro.
//	3 · pregunta al dueño    — al dueño interno, con relevo si no contesta.
//	4 · aprobación humana    — a quien diga la regla, con el contexto entero.
//
// Falla cerrado: una acción sin regla es clase 4 para quien firma el token.
// El agente puede subir la clase (`minClass`), nunca bajarla; y una regla
// `locked` no la baja ni otra regla más concreta. Ver la decisión de la 605.

type ActionClass int

const (
	ClassActAlone   ActionClass = 1
	ClassActAndTell ActionClass = 2
	ClassAskOwner   ActionClass = 3
	ClassHuman      ActionClass = 4
)

func (c ActionClass) Valid() bool { return c >= ClassActAlone && c <= ClassHuman }

// A quién le toca una regla de clase 3 o 4.
const (
	OwnerNone         = "none"
	OwnerTaskAssignee = "task_assignee"
	OwnerModuleOwner  = "module_owner"
	OwnerTokenOwner   = "token_owner"
	OwnerUsers        = "users"
	// OwnerForbidden: no hay a quién pedírselo porque no se hace (DWIT no le
	// escribe al cliente final).
	OwnerForbidden = "forbidden"
)

func ValidOwnerKind(k string) bool {
	switch k {
	case OwnerNone, OwnerTaskAssignee, OwnerModuleOwner, OwnerTokenOwner, OwnerUsers, OwnerForbidden:
		return true
	}
	return false
}

// Los modos de una organización. `off` por omisión: sin mapa, todo como antes.
const (
	PolicyOff     = "off"
	PolicyShadow  = "shadow"
	PolicyEnforce = "enforce"
)

func ValidPolicyMode(m string) bool {
	return m == PolicyOff || m == PolicyShadow || m == PolicyEnforce
}

// AuthorityRule: una fila del mapa. Sólo se agrega: cambiar una regla es
// escribir otra que la reemplaza (`SupersedesID`), como las decisiones. La
// vigente es la que nadie reemplaza.
type AuthorityRule struct {
	BaseModel
	OrgID   string `gorm:"type:varchar(36);not null;index:idx_authority_org_action,priority:1" json:"orgId"`
	Action  string `gorm:"type:varchar(80);not null;index:idx_authority_org_action,priority:2" json:"action"`
	Surface string `gorm:"type:varchar(120);not null" json:"surface"`
	Class   int16  `gorm:"not null" json:"class"`
	Locked  bool   `json:"locked"`
	// Promotable: la fase 5 puede proponer bajarla con datos. Nunca sola.
	Promotable bool   `json:"promotable"`
	OwnerKind  string `gorm:"type:varchar(20);not null" json:"ownerKind"`
	// OwnerUserIDs: el relevo, en orden (jsonb, una lista de ids).
	OwnerUserIDs         []byte `gorm:"type:jsonb" json:"-"`
	FallbackAfterMinutes int    `gorm:"not null;default:0" json:"fallbackAfterMinutes"`
	// Source: de dónde sale la regla (una R-, una decisión, una URL).
	Source       string `gorm:"type:text" json:"source"`
	Why          string `gorm:"type:text" json:"why,omitempty"`
	SupersedesID string `gorm:"type:varchar(36)" json:"supersedesId,omitempty"`
	CreatedByID  string `gorm:"type:varchar(36)" json:"createdById,omitempty"`
	SeedBatch    string `gorm:"type:varchar(40)" json:"seedBatch,omitempty"`
}

func (AuthorityRule) TableName() string { return "authority_rules" }

func (r AuthorityRule) Owners() []string {
	var ids []string
	if len(r.OwnerUserIDs) > 0 {
		_ = json.Unmarshal(r.OwnerUserIDs, &ids)
	}
	return ids
}

// CurrentRules: las que nadie reemplaza.
func CurrentRules(all []AuthorityRule) []AuthorityRule {
	replaced := map[string]bool{}
	for _, r := range all {
		if r.SupersedesID != "" {
			replaced[r.SupersedesID] = true
		}
	}
	out := make([]AuthorityRule, 0, len(all))
	for _, r := range all {
		if !replaced[r.ID] {
			out = append(out, r)
		}
	}
	return out
}

// ActionRecord: lo que un agente hizo solo (clase 1) o hizo y avisa (clase
// 2). Para la clase 2, respaldo, vuelta atrás y la lectura de después son
// obligatorios: es el protocolo de producción, con nombre.
type ActionRecord struct {
	BaseModel
	OrgID     string `gorm:"type:varchar(36);not null;index:idx_action_records_org,priority:1" json:"orgId"`
	TaskID    string `gorm:"type:varchar(36);index" json:"taskId,omitempty"`
	Action    string `gorm:"type:varchar(80);not null" json:"action"`
	Surface   string `gorm:"type:varchar(120);not null" json:"surface"`
	Class     int16  `gorm:"not null" json:"class"`
	Summary   string `gorm:"type:text;not null" json:"summary"`
	BackupRef string `gorm:"type:text" json:"backupRef,omitempty"`
	RevertRef string `gorm:"type:text" json:"revertRef,omitempty"`
	Verified  string `gorm:"type:text" json:"verified,omitempty"`
	Links     []byte `gorm:"type:jsonb" json:"-"`
	ByID      string `gorm:"type:varchar(36);not null" json:"byId"`
	Via       string `gorm:"type:varchar(10)" json:"via,omitempty"`
}

func (ActionRecord) TableName() string { return "action_records" }

// ─── Clasificar ──────────────────────────────────────────────────────────────

// Por qué salió la clase que salió. Lo lee quien recibe el pedido («te llega
// porque…») y quien mide la sombra.
const (
	ReasonRule             = "rule"
	ReasonNoRule           = "no-rule"
	ReasonLocked           = "locked"
	ReasonTaskFloor        = "task-floor"
	ReasonAskedHigher      = "asked-higher"
	ReasonActionMissing    = "action-missing"
	ReasonDecideInternally = "decide-internally"
	ReasonFallback         = "fallback"
)

var ErrActionForbidden = errors.New("action-forbidden")

type ForbiddenActionError struct {
	Action, Surface, Source string
}

func (e *ForbiddenActionError) Error() string {
	msg := e.Action + " on " + e.Surface + " is not done at all"
	if e.Source != "" {
		msg += " (" + e.Source + ")"
	}
	return msg
}
func (e *ForbiddenActionError) Unwrap() error { return ErrActionForbidden }

// Classification: lo que sale de Classify.
type Classification struct {
	Class ActionClass
	// Rule: la regla que manda; nil sin regla.
	Rule   *AuthorityRule
	Reason string
	// AskedLowerIgnored: el agente pidió menos de lo que dice el mapa. Se
	// ignora y queda auditado (`asked_class` en el pedido).
	AskedLowerIgnored bool
}

func normalizeKey(s string) string { return strings.ToLower(strings.TrimSpace(s)) }

// surfaceMatches: `*` vale para todo; `dwit:*` para lo que empieza por
// `dwit:`; lo demás, igual.
func surfaceMatches(pattern, surface string) bool {
	pattern, surface = normalizeKey(pattern), normalizeKey(surface)
	if pattern == "*" {
		return true
	}
	if strings.HasSuffix(pattern, "*") {
		return strings.HasPrefix(surface, strings.TrimSuffix(pattern, "*"))
	}
	return pattern == surface
}

// specificity: cuanto más fija la superficie, más manda. Una exacta gana a
// cualquier patrón.
func specificity(pattern string) int {
	pattern = normalizeKey(pattern)
	if !strings.HasSuffix(pattern, "*") {
		return 1 << 20
	}
	return len(strings.TrimSuffix(pattern, "*"))
}

// Classify es puro: las reglas vigentes de la organización, lo que declara el
// agente, el suelo de la tarea (el nivel de autonomía de la 501, 0 mientras
// no exista) y lo que pidió el agente. Gana la peor dimensión.
func Classify(rules []AuthorityRule, action, surface string, taskFloor, minClass ActionClass) (Classification, error) {
	action = normalizeKey(action)
	var best *AuthorityRule
	var lockedForbidden *AuthorityRule
	lockedFloor := ActionClass(0)
	for i := range rules {
		r := &rules[i]
		if normalizeKey(r.Action) != action || !surfaceMatches(r.Surface, surface) {
			continue
		}
		if r.Locked {
			if ActionClass(r.Class) > lockedFloor {
				lockedFloor = ActionClass(r.Class)
			}
			if r.OwnerKind == OwnerForbidden && (lockedForbidden == nil || specificity(r.Surface) > specificity(lockedForbidden.Surface)) {
				lockedForbidden = r
			}
		}
		if best == nil {
			best = r
			continue
		}
		s, bs := specificity(r.Surface), specificity(best.Surface)
		// At equal specificity, higher class wins; on equal class, forbidden wins (fail closed).
		if s > bs || (s == bs && (r.Class > best.Class || (r.Class == best.Class && r.OwnerKind == OwnerForbidden && best.OwnerKind != OwnerForbidden))) {
			best = r
		}
	}
	out := Classification{Class: ClassHuman, Reason: ReasonNoRule}
	if lockedForbidden != nil {
		return out, &ForbiddenActionError{Action: action, Surface: surface, Source: lockedForbidden.Source}
	}
	if best != nil {
		if best.OwnerKind == OwnerForbidden {
			return out, &ForbiddenActionError{Action: action, Surface: surface, Source: best.Source}
		}
		out = Classification{Class: ActionClass(best.Class), Rule: best, Reason: ReasonRule}
	}
	if lockedFloor > out.Class {
		out.Class, out.Reason = lockedFloor, ReasonLocked
	}
	if taskFloor > out.Class {
		out.Class, out.Reason = taskFloor, ReasonTaskFloor
	}
	if minClass.Valid() {
		if minClass > out.Class {
			out.Class, out.Reason = minClass, ReasonAskedHigher
		} else if minClass < out.Class {
			out.AskedLowerIgnored = true
		}
	}
	return out, nil
}

// OwnerChain: a quién va, en el orden del relevo. El primero es el dueño;
// los demás, a quién pasa si no contesta. `members` filtra: el relevo nunca
// sale de la organización. Vacío cuando la regla no tiene dueño (clases 1 y 2).
func OwnerChain(rule *AuthorityRule, tokenOwner string, taskAssignees []string, members func(string) bool) []string {
	if rule == nil {
		return []string{tokenOwner}
	}
	var chain []string
	seen := map[string]bool{}
	add := func(ids ...string) {
		for _, id := range ids {
			if id != "" && !seen[id] && members(id) {
				seen[id] = true
				chain = append(chain, id)
			}
		}
	}
	switch rule.OwnerKind {
	case OwnerNone, OwnerForbidden:
		return nil
	case OwnerTokenOwner:
		add(tokenOwner)
	case OwnerTaskAssignee:
		add(taskAssignees...)
		add(rule.Owners()...)
	case OwnerModuleOwner, OwnerUsers:
		add(rule.Owners()...)
	}
	// Sin nadie configurado (el mapa de dueños aún no está acordado), quien
	// firma el token: nunca se queda sin a quién preguntar.
	if len(chain) == 0 {
		add(tokenOwner)
		if len(chain) == 0 {
			chain = []string{tokenOwner}
		}
	}
	return chain
}

// RelayDue: el plazo del dueño actual venció. Justo en el minuto también.
func RelayDue(routedAt time.Time, fallbackMinutes int, now time.Time) bool {
	if fallbackMinutes <= 0 || routedAt.IsZero() {
		return false
	}
	return !now.Before(routedAt.Add(time.Duration(fallbackMinutes) * time.Minute))
}

// NextOwner: el siguiente del relevo tras `current`. Al final, nadie más.
func NextOwner(chain []string, current string) (string, bool) {
	for i, id := range chain {
		if id == current && i+1 < len(chain) {
			return chain[i+1], true
		}
	}
	return "", false
}

// IsOutward: lo que sale hacia TCG o un cliente. Una clase 4 así se contesta
// en persona, no desde una sesión.
func IsOutward(surface string) bool {
	s := normalizeKey(surface)
	return strings.HasPrefix(s, "tcg:") || strings.HasPrefix(s, "client:")
}

// ─── La semilla ──────────────────────────────────────────────────────────────

//go:embed testdata/authority_seed.json
var authoritySeedJSON []byte

type AuthoritySeedRule struct {
	Batch                string `json:"batch,omitempty"`
	Action               string `json:"action"`
	Surface              string `json:"surface"`
	Class                int16  `json:"class"`
	Locked               bool   `json:"locked"`
	Promotable           bool   `json:"promotable"`
	OwnerKind            string `json:"ownerKind"`
	FallbackAfterMinutes int    `json:"fallbackAfterMinutes"`
	Source               string `json:"source"`
}

type AuthoritySeed struct {
	Batch string              `json:"batch"`
	Rules []AuthoritySeedRule `json:"rules"`
}

// LoadAuthoritySeed: el catálogo v1, el mismo fichero que lee la línea base.
func LoadAuthoritySeed() (AuthoritySeed, error) {
	var s AuthoritySeed
	if err := json.Unmarshal(authoritySeedJSON, &s); err != nil {
		return s, err
	}
	for _, r := range s.Rules {
		if !ActionClass(r.Class).Valid() || !ValidOwnerKind(r.OwnerKind) || r.Action == "" || r.Surface == "" {
			return s, errors.New("authority seed: invalid rule " + r.Action + " " + r.Surface)
		}
	}
	return s, nil
}

// SeedRules returns the seed rows for an organization, honoring per-rule batch overrides.
func (s AuthoritySeed) SeedRules(orgID string) []AuthorityRule {
	out := make([]AuthorityRule, 0, len(s.Rules))
	for _, r := range s.Rules {
		batch := s.Batch
		if b := strings.TrimSpace(r.Batch); b != "" {
			batch = b
		}
		out = append(out, AuthorityRule{
			OrgID: orgID, Action: r.Action, Surface: r.Surface, Class: r.Class, Locked: r.Locked,
			Promotable: r.Promotable, OwnerKind: r.OwnerKind, FallbackAfterMinutes: r.FallbackAfterMinutes,
			Source: r.Source, SeedBatch: batch,
		})
	}
	return out
}

// ─── El contexto de un pedido ────────────────────────────────────────────────

// RequestContext: lo que una clase 4 trae para contestarse sin preguntar
// «¿qué dice?».
type RequestContext struct {
	Why     string `json:"why,omitempty"`
	Checked string `json:"checked,omitempty"`
	IfYes   string `json:"ifYes,omitempty"`
	IfNo    string `json:"ifNo,omitempty"`
	// ChangesWhatClientSeesOrPays: la regla de Diego. Una pregunta al cliente
	// sin esto no sale: se decide dentro.
	ChangesWhatClientSeesOrPays *bool    `json:"changesWhatClientSeesOrPays,omitempty"`
	WhyNotAgent                 string   `json:"whyNotAgent,omitempty"`
	Links                       []string `json:"links,omitempty"`
	// The card's first two lines (command-and-control-779): the question in one
	// line and what the agent recommends.
	Question       string `json:"question,omitempty"`
	Recommendation string `json:"recommendation,omitempty"`
}

func (c *RequestContext) Normalize() *RequestContext {
	if c == nil {
		return nil
	}
	t := strings.TrimSpace
	out := &RequestContext{Why: t(c.Why), Checked: t(c.Checked), IfYes: t(c.IfYes), IfNo: t(c.IfNo),
		ChangesWhatClientSeesOrPays: c.ChangesWhatClientSeesOrPays, WhyNotAgent: t(c.WhyNotAgent),
		Question: t(c.Question), Recommendation: t(c.Recommendation)}
	for _, l := range c.Links {
		if l = t(l); l != "" {
			out.Links = append(out.Links, l)
		}
	}
	return out
}

// CompleteForClassFour: por qué, y qué pasa con el sí y con el no.
func (c *RequestContext) CompleteForClassFour() bool {
	return c != nil && c.Why != "" && c.IfYes != "" && c.IfNo != ""
}

// ClientWouldNotice: la pregunta cambia lo que el cliente ve o paga, y dice por qué.
func (c *RequestContext) ClientWouldNotice() bool {
	return c != nil && c.ChangesWhatClientSeesOrPays != nil && *c.ChangesWhatClientSeesOrPays && c.Why != ""
}

// ActionQuestionClient: la acción a la que aplica la regla de Diego.
const ActionQuestionClient = "question.client"

// ─── API ─────────────────────────────────────────────────────────────────────

// RequestClassification: lo que trae la respuesta de crear o rehacer un
// pedido con `action`. En sombra, `wouldRoute` es a quién iría.
type RequestClassification struct {
	Mode       string             `json:"mode"`
	Class      int                `json:"class"`
	Reason     string             `json:"reason"`
	Owner      *RequestPerson     `json:"owner,omitempty"`
	Rule       *AuthorityRuleView `json:"rule,omitempty"`
	WouldRoute string             `json:"wouldRoute"`
}

// Lo que haría `enforce` con el pedido.
const (
	RouteRequestNotNeeded = "request-not-needed"
	RouteOwner            = "owner"
	RouteDecideInternally = "decide-internally"
	RouteForbidden        = "forbidden"
)

type AuthorityRuleView struct {
	ID                   string    `json:"id"`
	Action               string    `json:"action"`
	Surface              string    `json:"surface"`
	Class                int       `json:"class"`
	Locked               bool      `json:"locked"`
	Promotable           bool      `json:"promotable"`
	OwnerKind            string    `json:"ownerKind"`
	OwnerUserIDs         []string  `json:"ownerUserIds"`
	FallbackAfterMinutes int       `json:"fallbackAfterMinutes"`
	Source               string    `json:"source"`
	Why                  string    `json:"why,omitempty"`
	SupersedesID         string    `json:"supersedesId,omitempty"`
	SeedBatch            string    `json:"seedBatch,omitempty"`
	CreatedAt            time.Time `json:"createdAt"`
}

func (r AuthorityRule) View() AuthorityRuleView {
	owners := r.Owners()
	if owners == nil {
		owners = []string{}
	}
	return AuthorityRuleView{ID: r.ID, Action: r.Action, Surface: r.Surface, Class: int(r.Class), Locked: r.Locked,
		Promotable: r.Promotable, OwnerKind: r.OwnerKind, OwnerUserIDs: owners,
		FallbackAfterMinutes: r.FallbackAfterMinutes, Source: r.Source, Why: r.Why,
		SupersedesID: r.SupersedesID, SeedBatch: r.SeedBatch, CreatedAt: r.CreatedAt}
}

// AuthorityClassifyView: GET /authority/classify.
type AuthorityClassifyView struct {
	Mode   string             `json:"mode"`
	Class  int                `json:"class"`
	Reason string             `json:"reason"`
	Owner  *RequestPerson     `json:"owner,omitempty"`
	Relay  []RequestPerson    `json:"relay"`
	Rule   *AuthorityRuleView `json:"rule,omitempty"`
}

// WriteAuthorityRuleRequest: POST /authority/rules. Con `supersedes`,
// reemplaza esa regla; sin él, añade una.
type WriteAuthorityRuleRequest struct {
	OrgID                string   `json:"orgId" validate:"required"`
	Action               string   `json:"action" validate:"required,max=80"`
	Surface              string   `json:"surface" validate:"required,max=120"`
	Class                int      `json:"class" validate:"required"`
	Locked               bool     `json:"locked"`
	Promotable           bool     `json:"promotable"`
	OwnerKind            string   `json:"ownerKind" validate:"required"`
	OwnerUserIDs         []string `json:"ownerUserIds"`
	FallbackAfterMinutes int      `json:"fallbackAfterMinutes"`
	Source               string   `json:"source" validate:"max=2000"`
	Why                  string   `json:"why" validate:"required,max=4000"`
	Supersedes           string   `json:"supersedes"`
}

// RecordActionRequest: POST /actions.
type RecordActionRequest struct {
	TaskID   string   `json:"taskId" validate:"required"`
	Action   string   `json:"action" validate:"required,max=80"`
	Surface  string   `json:"surface" validate:"required,max=120"`
	Summary  string   `json:"summary" validate:"required,max=4000"`
	Backup   string   `json:"backup" validate:"max=4000"`
	Revert   string   `json:"revert" validate:"max=20000"`
	Verified string   `json:"verified" validate:"max=4000"`
	Links    []string `json:"links"`
}

type ActionRecordView struct {
	ID        string        `json:"id"`
	OrgID     string        `json:"orgId"`
	TaskID    string        `json:"taskId,omitempty"`
	Action    string        `json:"action"`
	Surface   string        `json:"surface"`
	Class     int           `json:"class"`
	Summary   string        `json:"summary"`
	Backup    string        `json:"backup,omitempty"`
	Revert    string        `json:"revert,omitempty"`
	Verified  string        `json:"verified,omitempty"`
	Links     []string      `json:"links"`
	By        RequestPerson `json:"by"`
	Via       string        `json:"via,omitempty"`
	CreatedAt time.Time     `json:"createdAt"`
}

// SortRulesForReading: por acción y superficie, para leer el mapa.
func SortRulesForReading(rules []AuthorityRule) {
	sort.SliceStable(rules, func(i, j int) bool {
		if rules[i].Action != rules[j].Action {
			return rules[i].Action < rules[j].Action
		}
		return rules[i].Surface < rules[j].Surface
	})
}

// ─── «No debió llegarme» ─────────────────────────────────────────────────────

// Las razones de la marca. Son las categorías de la línea base de la 605:
// la 603 y la 602 las cuentan, así que el conjunto es cerrado.
var MisroutedReasons = []string{"ours_to_decide", "already_answered", "out_of_scope", "lower_class", "wrong_person"}

func ValidMisroutedReason(reason string) bool {
	for _, r := range MisroutedReasons {
		if r == reason {
			return true
		}
	}
	return false
}

// MarkMisroutedRequest: POST /requests/{id}/misrouted.
type MarkMisroutedRequest struct {
	Reason string `json:"reason" validate:"required,max=40"`
	Note   string `json:"note" validate:"max=1000"`
}

// RequestMisrouted: lo guardado de la marca, y lo que enseña el pedido.
type RequestMisrouted struct {
	Reason string    `json:"reason"`
	Note   string    `json:"note,omitempty"`
	ByID   string    `json:"byId,omitempty"`
	At     time.Time `json:"at"`
}

// AuthorityModeView: GET /authority/mode. La app lo necesita para decir
// «sombra» en el chip mientras la clase todavía no manda.
type AuthorityModeView struct {
	Mode string `json:"mode"`
}
