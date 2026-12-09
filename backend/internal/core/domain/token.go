package domain

import (
	"errors"
	"regexp"
	"strings"
	"time"
)

// PersonalAccessToken is a long-lived, READ-ONLY credential for programmatic
// access (the cac MCP server, scripts, CI). Only its HMAC is stored. The auth
// middleware rejects any non-GET request made with one, so a leaked token can
// never mutate state.
type PersonalAccessToken struct {
	BaseModel
	UserID    string `gorm:"type:varchar(36);index;not null" json:"userId"`
	Name      string `gorm:"type:varchar(120);not null"      json:"name"`
	TokenHash []byte `gorm:"type:bytea;not null;index"       json:"-"`
	// Display hint (e.g. "cac_pat_…a1b2"); the full token is shown once at mint.
	Preview string `gorm:"type:varchar(40)" json:"preview"`
	// Scopes granted beyond reading. Empty — the default, and what every token
	// minted before this existed has — means read-only.
	//
	// 400 y no 200: con chat:manage, todos juntos pasaban de 200 y un token
	// con todo no se podía guardar (command-and-control-547).
	Scopes string `gorm:"type:varchar(400)" json:"scopes"`
	// AgentName and AgentHost: the agent identity set by whoever mints the
	// token. Empty means a personal token, whose agents sign as the owner's.
	AgentName  string     `gorm:"type:varchar(60)" json:"agentName,omitempty"`
	AgentHost  string     `gorm:"type:varchar(60)" json:"agentHost,omitempty"`
	LastUsedAt *time.Time `json:"lastUsedAt,omitempty"`
	ExpiresAt  *time.Time `json:"expiresAt,omitempty"`
}

// ─── DTOs ─────────────────────────────────────────────────────────────────────

type CreateTokenRequest struct {
	Name string `json:"name" validate:"required,min=1,max=120"`
	// Requested scopes; anything unknown is dropped rather than trusted.
	Scopes []string `json:"scopes"`
	// ExpiresInDays: 0 uses the default (90); -1 means "never expires".
	ExpiresInDays int `json:"expiresInDays" validate:"omitempty,min=-1,max=3650"`
	// Agent is the token's own identity, settable only at mint time.
	Agent *TokenAgent `json:"agent" validate:"omitempty"`
}

// TokenAgent is who speaks with an agent token.
type TokenAgent struct {
	Name string `json:"name" validate:"max=60"`
	Host string `json:"host" validate:"omitempty,max=60"`
}

// UpdateTokenRequest changes what an existing token may do, without minting a
// new one.
//
// Rotating the secret to change a permission was the alternative, and it costs
// more than it looks: the value is shown once, so every place holding it has to
// be found and updated. The predictable outcome is asking for more scopes than
// needed the first time, to avoid ever doing it again — which is the opposite
// of what a scoped token is for.
//
// The secret is untouched: this is authorization, not authentication.
type UpdateTokenRequest struct {
	// Name renames the token. Omitted (nil) leaves it alone.
	Name *string `json:"name" validate:"omitempty,min=1,max=120"`
	// Scopes replaces the set outright — the same all-or-nothing shape as
	// minting, so "what this token may do" is always the whole answer and never
	// a diff someone has to reconstruct. Omitted (nil) leaves them alone; an
	// empty array is meaningful and makes the token read-only.
	Scopes *[]string `json:"scopes"`
	// Agent sets or changes the token's agent identity. Omitted (nil) leaves it
	// alone; an empty name removes it.
	Agent *TokenAgent `json:"agent" validate:"omitempty"`
}

type TokenResponse struct {
	ID         string     `json:"id"`
	Name       string     `json:"name"`
	Preview    string     `json:"preview"`
	LastUsedAt *time.Time `json:"lastUsedAt,omitempty"`
	ExpiresAt  *time.Time `json:"expiresAt,omitempty"`
	CreatedAt  time.Time  `json:"createdAt"`
	// Empty means read-only, so the list can say what each token may do.
	Scopes []string    `json:"scopes"`
	Agent  *TokenAgent `json:"agent,omitempty"`
}

// ─── Agent names ──────────────────────────────────────────────────────────────

var (
	ErrAgentNameInvalid = errors.New("an agent name is lowercase letters, digits, dot, dash or underscore, starting with a letter or digit, at most 60")
	ErrAgentNameTaken   = errors.New("that agent name is a person's username, another token's agent, or reserved")
)

var agentNamePattern = regexp.MustCompile(`^[a-z0-9][a-z0-9._-]{0,59}$`)

// reservedAgentNames could pass for cac itself speaking.
var reservedAgentNames = map[string]bool{"cac": true, "system": true, "admin": true}

// NormalizeAgentName trims and lowercases a requested agent name and checks
// its shape. An empty result means "no agent identity".
func NormalizeAgentName(raw string) (string, error) {
	name := strings.ToLower(strings.TrimSpace(raw))
	if name == "" {
		return "", nil
	}
	if !agentNamePattern.MatchString(name) {
		return "", ErrAgentNameInvalid
	}
	if reservedAgentNames[name] {
		return "", ErrAgentNameTaken
	}
	return name, nil
}

// CreateTokenResult carries the plaintext token, returned exactly once.
type CreateTokenResult struct {
	Token TokenResponse `json:"token"`
	Value string        `json:"value"`
}

// ─── Scopes ───────────────────────────────────────────────────────────────────

// Scopes are split by what they can destroy, not by resource.
//
// ScopeTasksWrite only ever *adds*: a new task, a new comment. Nothing it can do
// overwrites something a person wrote, which makes it the safe default for
// automated callers.
//
// ScopeTasksManage changes tasks that already exist — including replacing a
// description someone spent time on. Separate on purpose: an agent that files
// findings shouldn't need the power to erase them.
//
// ScopeNotesWrite/ScopeNotesManage mirror that same split for notes: creating
// a page can't touch one that already exists, so a migration script only
// needs Write. Manage is what update_note needs, since it can overwrite a
// page's body outright.
// ScopeReportsWrite/ScopeReportsManage do the same for reports, and are what
// lets a tenant app drive its own triage with a single token instead of a
// username and password: reading is already allowed for any token, so a
// read-only one covers "my reports" and the board with no scope at all.
const (
	ScopeTasksWrite    = "tasks:write"
	ScopeTasksManage   = "tasks:manage"
	ScopeNotesWrite    = "notes:write"
	ScopeNotesManage   = "notes:manage"
	ScopeReportsWrite  = "reports:write"
	ScopeReportsManage = "reports:manage"
	// ScopeDocsWrite/ScopeDocsManage, con el mismo corte. Añadir al final de una
	// sección no puede borrar el párrafo de nadie, así que un agente que deja
	// escrito lo que acaba de tocar sólo necesita Write. Manage es reemplazar una
	// sección entera y decidir de quién es el documento.
	//
	// Marcar «revisado» **no** está en ninguno de los dos, y no es un descuido:
	// ver el handler. Ese campo dice que una persona confirmó que esto sigue
	// siendo verdad, y un token que pudiera firmarlo lo convertiría en «alguien
	// tocó esto», que ya lo dice la fecha de modificación.
	ScopeDocsWrite  = "docs:write"
	ScopeDocsManage = "docs:manage"
	// ScopeDocsShare: abrir y revocar un enlace que deja leer una página a
	// quien no tiene cuenta (command-and-control-496). Aparte y no dentro de
	// `docs:write` ni `docs:manage`: esos tocan lo que ya ve la organización, y
	// éste saca el texto **fuera** de ella. Que un token pueda hacerlo se
	// elige token a token, no viene con escribir docs.
	ScopeDocsShare = "docs:share"
	// No matching Manage: a token may create a collection and nothing else.
	// Editing, deleting and sharing one all reach work a person already owns,
	// and sharing reaches other people — that stays a human decision.
	ScopeCollectionsWrite = "collections:write"
	// ScopeDeploysManage: configurar cómo despliega un servicio —repo, rama,
	// build en el servidor, Dockerfile, sus secrets **por nombre**— y
	// registrar uno nuevo. Para que un agente deje listo un servicio sin que
	// alguien rellene a mano la página Despliegue (jose, 16-oct-2026: «me
	// tardé demasiado sólo en el de Boaty»).
	//
	// **No** alcanza el comando de migraciones: es un `sh -c` que corre en el
	// servidor, y que un token lo pudiera cambiar sería dar a un agente una
	// consola en la máquina. Eso lo cambia una persona en la app
	// (el handler contesta `migrate-needs-a-person` a un token, con `ViaToken`).
	// Tampoco desplegar ni volver
	// atrás, ni ningún valor de un secret: aquí sólo viajan nombres y
	// referencias de 1Password.
	ScopeDeploysManage = "deploys:manage"
	// ScopeServersManage: guardar la config de un servidor y las plantillas
	// de la org —qué playbooks lleva, sus variables y **dónde** está cada
	// secreto en 1Password— para que un agente deje configurado un servidor
	// (jose, 31-oct-2026). **No** alcanza aplicar nada: abrir una ejecución
	// de un playbook sigue siendo de una persona, y ningún valor de un secreto
	// viaja por aquí. Ni la conexión del servidor (host, usuario, puerto), que
	// cambia a qué máquina se le habla.
	ScopeServersManage = "servers:manage"
	// ScopeNotifyMe: que un agente avise a la persona dueña del token —«paré
	// porque hay una decisión»— por la campana, el teléfono y el aviso del
	// sistema (jose, 14-oct-2026). Sólo a esa persona: el destinatario no es
	// un parámetro, así que un token no sirve para mandarle avisos a nadie más.
	ScopeNotifyMe = "notify:me"
	// ScopePostsWrite: publicar feedback en el muro, comentar y reaccionar —
	// sólo añadir (20-oct-2026). **No** alcanza un comunicado, que llega a
	// todas las organizaciones y lo publica una persona (el servicio contesta
	// `post-forbidden` a un token, con `ViaToken`), ni editar, borrar o fijar.
	ScopePostsWrite = "posts:write"
	// ScopeChatWrite: escribir en un canal, abrir un directo y escribir en él
	// (22-oct-2026, jose: «para la comunicación agéntica y personal»). Sólo
	// añadir: ni editar ni retirar, que pisan lo que ya se dijo. Cada mensaje
	// queda marcado `via: mcp` y la app lo enseña «vía agente»: el token **es**
	// la persona, y quien lo lee tiene que saber que no lo tecleó ella.
	ScopeChatWrite = "chat:write"
	// ScopeChatManage: corregir y retirar mensajes propios de canal y de
	// directo (command-and-control-547). Aparte de chat:write por el mismo
	// corte que el resto: cambia lo que ya se dijo. El servicio sólo deja tocar
	// lo del dueño del token —ni el de un superadmin toca lo ajeno— y retirar,
	// sólo lo que escribió un agente (domain.MessageChanger). También sentar o
	// levantar identidades de agente en un canal: cambia qué sesiones despierta
	// lo que se escribe ahí.
	ScopeChatManage = "chat:manage"
	// ScopeEventsRead: escuchar el diario de eventos del dueño del token —el
	// stream y su backlog— desde una máquina (`cac-mcp listen`,
	// command-and-control-558). Es lectura: no abre ninguna ruta que escriba
	// (no está en la tabla de rutas de un token) y no hace de nadie una
	// persona presente. Aparte de leer porque un token de solo lectura de antes
	// no tiene por qué quedarse escuchando todo lo que le pasa a su dueño.
	ScopeEventsRead = "events:read"
)

// AllScopes: todos los que se pueden conceder. Una lista y no sólo el switch
// de antes porque la columna `scopes` tiene tamaño, y un token con todos
// tiene que caber (TestEveryScopeFitsInOneToken).
var AllScopes = []string{
	ScopeTasksWrite, ScopeTasksManage,
	ScopeNotesWrite, ScopeNotesManage,
	ScopeReportsWrite, ScopeReportsManage,
	ScopeDocsWrite, ScopeDocsManage, ScopeDocsShare,
	ScopeCollectionsWrite, ScopeDeploysManage, ScopeServersManage, ScopeNotifyMe, ScopePostsWrite,
	ScopeChatWrite, ScopeChatManage,
	ScopeEventsRead,
}

func ValidScope(s string) bool {
	for _, known := range AllScopes {
		if s == known {
			return true
		}
	}
	return false
}
