package middleware

import (
	"context"
	"errors"
	"fmt"
	"log"
	"net/http"
	"net/url"
	"regexp"
	"runtime/debug"
	"slices"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

const bearerPrefix = "Bearer "

// Logger logs method, path, status and duration of each request.
func Logger(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		start := time.Now()
		ww := &responseWriter{ResponseWriter: w, statusCode: http.StatusOK}
		next.ServeHTTP(ww, r)
		log.Printf("[%s] %s %d %v", r.Method, redactURI(r.RequestURI), ww.statusCode, time.Since(start))
	})
}

// SecretPath: una ruta que lleva una credencial **en el path**, no en la
// query. Todo lo que cuelga de Prefix se tapa, salvo los tramos de Except, que
// son rutas hermanas sin secreto. Por prefijo y no por el patrón de chi: el log
// tiene que tapar también lo que no casa con ninguna ruta (otro método, un
// tramo de más), y ahí chi no da parámetros.
type SecretPath struct {
	Prefix string
	Except []string
}

// SecretPaths: las rutas con un secreto en el path. Basecamp no firma sus
// webhooks: el secreto de la dirección es la prueba, y quien lo lea en el log
// puede inventar comentarios y menciones en ese proyecto (QA
// command-and-control-555). Una ruta nueva con un secreto en el path entra
// aquí; `TestEverySecretInAPathIsRedacted` (adapters/http) recorre el router
// entero y no deja pasar un parámetro de ruta sin clasificar.
var SecretPaths = []SecretPath{
	{Prefix: "/webhooks/basecamp/", Except: []string{"setup"}},
}

// redactURI tapa el secreto de una ruta de SecretPaths y las credenciales de
// la query. Es lo único que el log de peticiones escribe de la URL.
func redactURI(uri string) string {
	path, query := uri, ""
	if i := strings.IndexByte(uri, '?'); i >= 0 {
		path, query = uri[:i], uri[i:]
	}
	return redactPath(path) + redactQuery(query)
}

func redactPath(path string) string {
	for _, sp := range SecretPaths {
		rest, ok := strings.CutPrefix(path, sp.Prefix)
		if !ok || rest == "" || slices.Contains(sp.Except, rest) {
			continue
		}
		return sp.Prefix + "REDACTED"
	}
	return path
}

// sensitiveParams are credentials that legitimately travel in a query string,
// because the browser API that fetches them cannot set a header: EventSource
// for the live stream, and <img>/<a> for attachment proxies.
//
// They must never reach the log. Redacting here covers every current caller and
// every future one — the alternative is remembering, at each new endpoint, that
// the shared logger will write whatever the URL contains.
//
// La lista se amplió el 6-oct-2026 (barrido de seguridad de la versión web):
// también viajan en la URL el pase de lanzamiento del proxy de integraciones
// (`__cac`), el `state` firmado de la instalación de GitHub y los `code`/`key`
// genéricos. Cualquier otro que se añada tiene que entrar aquí.
var sensitiveParams = []string{"token", "sig", "__cac", "access_token", "state", "code", "key", "pass"}

// redactQuery replaces the value of any sensitive parameter with "REDACTED",
// keeping the rest of the URL readable for debugging.
func redactQuery(uri string) string {
	i := strings.IndexByte(uri, '?')
	if i < 0 {
		return uri
	}
	path, raw := uri[:i], uri[i+1:]
	values, err := url.ParseQuery(raw)
	if err != nil {
		// Unparseable query: drop it wholesale rather than risk logging a token
		// hidden in something we failed to understand.
		return path + "?<unparseable>"
	}
	touched := false
	for _, k := range sensitiveParams {
		if values.Has(k) {
			values.Set(k, "REDACTED")
			touched = true
		}
	}
	if !touched {
		return uri
	}
	return path + "?" + values.Encode()
}

// CORS adds permissive CORS headers (suitable for local Tauri app). La ingesta
// pública está exenta y sigue estándolo, aunque la razón cambió: ya no hace un
// CORS por proyecto —la lista de orígenes se fue con el widget— pero sus
// preflights los contesta `ingest.Preflight`, que anuncia sus propias cabeceras
// (`X-Ingest-Key`) y responde 204. Dejarla caer aquí haría que este `OPTIONS`
// de 200 se comiera aquél.
func CORS(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if strings.HasPrefix(r.URL.Path, "/ingest/") {
			next.ServeHTTP(w, r)
			return
		}
		w.Header().Set("Access-Control-Allow-Origin", "*")
		w.Header().Set("Access-Control-Allow-Methods", "GET, POST, PUT, PATCH, DELETE, OPTIONS")
		w.Header().Set("Access-Control-Allow-Headers", "Content-Type, Authorization, X-Doc-Share")
		if r.Method == http.MethodOptions {
			w.WriteHeader(http.StatusOK)
			return
		}
		next.ServeHTTP(w, r)
	})
}

// Recovery catches panics and responds with 500.
func Recovery(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		defer func() {
			if err := recover(); err != nil {
				log.Printf("PANIC: %v\n%s", err, debug.Stack())
				w.Header().Set("Content-Type", "application/json")
				w.WriteHeader(http.StatusInternalServerError)
				fmt.Fprint(w, `{"success":false,"message":"internal server error"}`)
			}
		}()
		next.ServeHTTP(w, r)
	})
}

// AuthMiddleware validates the JWT access token and injects claims into context.
// PATAuthenticator resolves a plaintext personal access token into claims. It's
// injected at route-setup time (the middleware itself has no DB handle).
type PATAuthenticator func(token string) (*domain.ClaimsJWT, error)

var patAuth PATAuthenticator

// seenRecorder notes that an account is around. Optional: set at wiring time,
// and absent in the tests that build the middleware on its own — which is why
// this is a function and not a repository handle.
type SeenRecorder func(userID string, orgIDs []string)

var seenRecorder SeenRecorder

func UseSeenRecorder(fn SeenRecorder) { seenRecorder = fn }

// AgentCallRecorder apunta qué herramienta del MCP hizo una petición (ver
// domain.AgentCall). Opcional, como seenRecorder: se pone al cablear.
type AgentCallRecorder func(userID, tool, callID, target string, meta domain.AgentCallMeta)

var agentCallRecorder AgentCallRecorder

func UseAgentCallRecorder(fn AgentCallRecorder) { agentCallRecorder = fn }

// recordAgentCall: sólo lo que llega por el MCP declarando su herramienta. En
// segundo plano: contar no puede hacer esperar a la petición, y si falla no
// pasa nada.
func recordAgentCall(r *http.Request, userID string) {
	if agentCallRecorder == nil || domain.NormalizeVia(r.Header.Get(domain.HeaderVia)) != domain.ViaMCP {
		return
	}
	tool, call := r.Header.Get(domain.HeaderAgentTool), r.Header.Get(domain.HeaderAgentCall)
	if tool == "" || call == "" {
		return
	}
	target := r.Header.Get(domain.HeaderAgentTarget)
	meta := domain.AgentCallMeta{
		SkillVersion:   r.Header.Get(domain.HeaderAgentSkillVersion),
		HarnessVersion: r.Header.Get(domain.HeaderAgentHarnessVersion),
		HarnessAgent:   r.Header.Get(domain.HeaderAgentHarnessAgent),
	}
	go agentCallRecorder(userID, tool, call, target, meta)
}

// UsePATAuthenticator wires PAT support into AuthMiddleware.
func UsePATAuthenticator(fn PATAuthenticator) {
	patAuth = fn
	// Las rutas de adjuntos viven fuera de este middleware y lo resuelven solas.
	handler.UsePATAuthenticator(fn)
}

func AuthMiddleware(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		authHeader := r.Header.Get("Authorization")
		if authHeader == "" || !strings.HasPrefix(authHeader, bearerPrefix) {
			handler.SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "missing-token")
			return
		}

		tokenString := strings.TrimPrefix(authHeader, bearerPrefix)

		// Personal access tokens are read-only unless a scope says otherwise, and
		// a scope opens exactly one endpoint — not "writes". Everything else,
		// including minting or revoking tokens, stays refused.
		if strings.HasPrefix(tokenString, repository.PATPrefix) {
			if patAuth == nil {
				handler.SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "pat-unsupported")
				return
			}
			claims, err := patAuth(tokenString)
			if err != nil {
				handler.SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "invalid-token")
				return
			}
			// Aquí y no en quien arma los claims: esta rama es el único sitio que
			// sabe con certeza que la petición llegó con un token. Lo que se decide
			// con esto —firmar una revisión— no puede depender de que otra capa se
			// acuerde de ponerlo.
			claims.ViaToken = true
			if r.Method != http.MethodGet && r.Method != http.MethodHead {
				needed, ok := patScopeFor(r)
				if !ok {
					handler.SendErrorResponse(w, http.StatusForbidden,
						"This endpoint is not available to personal access tokens", "endpoint-not-scoped")
					return
				}
				if needed != scopeSelfReport && !claims.HasScope(needed) {
					// Naming the scope is the difference between a dead end and a
					// fix: "invalid token" and "token lacks a permission" are
					// otherwise indistinguishable to the caller.
					handler.SendErrorResponse(w, http.StatusForbidden,
						"Token is missing the "+needed+" scope", "missing-scope:"+needed)
					return
				}
			}
			recordAgentCall(r, claims.UserID)
			ctx := domain.WithVia(r.Context(), r.Header.Get(domain.HeaderVia))
			ctx = context.WithValue(ctx, repository.UserContextKey, claims)
			next.ServeHTTP(w, r.WithContext(ctx))
			return
		}

		claims, err := repository.ValidateAccessToken(tokenString)
		if err != nil {
			handler.SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", err.Error())
			return
		}

		if err := handler.SessionAlive(claims); err != nil {
			if errors.Is(err, handler.ErrSessionClosed) {
				handler.SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", err.Error())
				return
			}
			handler.SendErrorResponse(w, http.StatusInternalServerError, "Could not check the session", "session-check-failed")
			return
		}

		// Una sesión de la versión web no toca lo que es sólo del escritorio
		// (servidores, tokens personales). Ver domain.DesktopOnlyPath.
		if claims.Web && domain.DesktopOnlyPath(r.URL.Path) {
			handler.SendErrorResponse(w, http.StatusForbidden, "Desktop only", "desktop-only")
			return
		}

		// Recorded after the token checks and before the handler, so an
		// unauthenticated caller never writes anything. Not on the personal
		// access token path: a token is a machine, and "when was this person
		// last around" is a question about people.
		if seenRecorder != nil {
			seenRecorder(claims.UserID, claims.OrgIDs())
		}

		// Por dónde entró la escritura. Se lee aquí y no en cada handler porque
		// es una propiedad de la petición, no de lo que se pida en ella; y se
		// acepta tal cual llega porque no puede ser otra cosa: el servidor MCP
		// usa el token de su dueño, así que esto es lo que el cliente declara y
		// nada más. Ver domain/via.go.
		ctx := domain.WithVia(r.Context(), r.Header.Get(domain.HeaderVia))
		ctx = context.WithValue(ctx, repository.UserContextKey, claims)
		next.ServeHTTP(w, r.WithContext(ctx))
	})
}

// RefreshMiddleware validates the JWT refresh token and injects claims into context.
func RefreshMiddleware(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		authHeader := r.Header.Get("Authorization")
		if authHeader == "" || !strings.HasPrefix(authHeader, bearerPrefix) {
			handler.SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "missing-token")
			return
		}

		tokenString := strings.TrimPrefix(authHeader, bearerPrefix)
		claims, err := repository.ValidateRefreshToken(tokenString)
		if err != nil {
			handler.SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", err.Error())
			return
		}

		ctx := context.WithValue(r.Context(), repository.AccessRefreshKey, claims)
		next.ServeHTTP(w, r.WithContext(ctx))
	})
}

// GetUser extracts ClaimsJWT from context (helper for protected handlers).
func GetUser(r *http.Request) (*domain.ClaimsJWT, bool) {
	claims, ok := r.Context().Value(repository.UserContextKey).(*domain.ClaimsJWT)
	return claims, ok
}

type responseWriter struct {
	http.ResponseWriter
	statusCode int
}

func (rw *responseWriter) WriteHeader(code int) {
	rw.statusCode = code
	rw.ResponseWriter.WriteHeader(code)
}

// Flush passes through so SSE (text/event-stream) can stream through the
// logging wrapper.
func (rw *responseWriter) Flush() {
	if f, ok := rw.ResponseWriter.(http.Flusher); ok {
		f.Flush()
	}
}

// Unwrap exposes the underlying ResponseWriter so http.ResponseController
// (SetWriteDeadline etc.) can reach it — without this the SSE handler's attempt
// to clear the server WriteTimeout silently no-ops and the stream dies at 15s.
func (rw *responseWriter) Unwrap() http.ResponseWriter {
	return rw.ResponseWriter
}

// Every mutation a personal access token can reach, and the scope it needs.
// Patterns, not prefixes: each entry is one endpoint, so granting a scope can
// never widen into something nobody reviewed. Anything absent stays refused —
// including minting tokens, deleting, and everything outside tasks.
// scopeSelfReport: lo que cualquier token puede escribir porque sólo cuenta su
// propio uso —lo que un hook le enseñó a su agente (command-and-control-347)—.
// No lo lee nadie más que su dueño o un superadmin, no toca nada del equipo y
// no se puede conceder: no es uno de domain.Scopes.
const scopeSelfReport = "self:report"

var patWritable = []struct {
	method string
	path   *regexp.Regexp
	scope  string
}{
	// Append-only.
	// The scaffolding a task needs to exist in. Creating a space, folder or
	// list adds and destroys nothing — deleting one stays off this list — and
	// without it an agent could write tasks but not the list to hold them, so
	// setting up a new project meant stopping to build the tree by hand.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-spaces/?$`), domain.ScopeTasksWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/folders/?$`), domain.ScopeTasksWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/lists/?$`), domain.ScopeTasksWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-lists/[^/]+/tasks/?$`), domain.ScopeTasksWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/tasks/[^/]+/comments/?$`), domain.ScopeTasksWrite},
	// Creating a tag only adds a name to the org; membership is still checked
	// by authorizeOrg. Renaming one (PATCH /task-tags/{id}) changes every card
	// that carries it, so it stays off this list (command-and-control-699).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-tags/?$`), domain.ScopeTasksWrite},
	// Los pedidos a una persona (domain/request.go). Todo con `tasks:write`:
	// dejar, rehacer o retirar un pedido no toca lo que otro escribió en la
	// tarea, y contestar con un token sólo vale para la persona del token (el
	// servicio lo exige), que es quien lo dijo en la terminal.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/requests/?$`), domain.ScopeTasksWrite},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/requests/[^/]+$`), domain.ScopeTasksWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/requests/[^/]+/(answer|withdraw|published|open|misrouted)$`), domain.ScopeTasksWrite},
	// Lo que un agente hizo solo o hizo y avisa (command-and-control-605): sólo
	// agrega. Escribir el mapa de autoridad (/authority/rules) **no** está: lo
	// cambia una persona en persona, y el handler lo vuelve a mirar.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/actions/?$`), domain.ScopeTasksWrite},
	// Marcar visto el brief propio (command-and-control-601): sólo toca la
	// fila de quien lleva el token.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/me/brief/seen$`), domain.ScopeTasksWrite},
	// Las metas (command-and-control-606): crearla, partirla en piezas y
	// escribir en su registro sólo agregan. Cambiarla, moverla de estado y
	// reclamar la siguiente pieza cambian lo que hay, como reclamar una tarea.
	// Activarla y fijarle el presupuesto pasan por aquí con manage, pero el
	// servicio las niega a cualquier token (domain.GoalOwnerInPerson).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/goals/?$`), domain.ScopeTasksWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/goals/[^/]+/pieces/?$`), domain.ScopeTasksWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/goals/[^/]+/entries/?$`), domain.ScopeTasksWrite},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/goals/[^/]+$`), domain.ScopeTasksManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/goals/[^/]+/pieces/[^/]+/?$`), domain.ScopeTasksManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/goals/[^/]+/status/?$`), domain.ScopeTasksManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/goals/[^/]+/claim-next/?$`), domain.ScopeTasksManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/claim-next/?$`), domain.ScopeTasksManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/agents/shown$`), scopeSelfReport},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/notes/?$`), domain.ScopeNotesWrite},
	// Attaching a file to a page is adding, not overwriting — the same append
	// that creating the page is, so the same scope. Needed for a migration to
	// bring images across instead of leaving them served by the tool being
	// abandoned, which is the whole point of migrating.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/notes/[^/]+/attachments/?$`), domain.ScopeNotesWrite},
	// Lo mismo para una tarea: un agente deja la captura o el log que acaba de
	// sacar (MCP `add_task_attachment`). Añadir, no pisar: borrar un adjunto
	// sigue fuera. Un adjunto de tarea no lo ve el cliente (su API enseña las
	// imágenes del reporte, no éstos), y el handler ya exige poder escribir en
	// la tarea (7-oct-2026).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/tasks/[^/]+/attachments/?$`), domain.ScopeTasksWrite},
	// Enlazar a mano una PR a una tarea: añade un enlace y una línea al hilo,
	// no pisa nada. Lo que se lee de GitHub lo lee la App de la org.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/tasks/[^/]+/git/prs/?$`), domain.ScopeTasksWrite},
	// Typed links of a task to its documentation (command-and-control-764):
	// link, review and remove, the same three the MCP calls.
	{http.MethodPut, regexp.MustCompile(`^/api/v1/tasks/[^/]+/links/?$`), domain.ScopeTasksWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/tasks/[^/]+/links/[^/]+/review/?$`), domain.ScopeTasksWrite},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/tasks/[^/]+/links/[^/]+$`), domain.ScopeTasksWrite},
	// Enlazar una tarea con su to-do, mensaje o tarjeta de Basecamp (MCP
	// `link_basecamp`): añade un enlace, como el de una PR. Soltarlo quita lo
	// que alguien dejó, así que pide manage. El id es el del recording, un
	// número (command-and-control-557).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/tasks/[^/]+/basecamp/?$`), domain.ScopeTasksWrite},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/tasks/[^/]+/basecamp/[0-9]+$`), domain.ScopeTasksManage},
	// La carga de hilos de Basecamp desde una fecha (MCP `basecamp_backfill`,
	// command-and-control-581). Con manage porque aplicada pone al día el
	// «por contestar» que lee todo el equipo; el ensayo va por la misma ruta,
	// y el handler pide además ser admin de la org.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/organizations/[^/]+/basecamp/backfill/?$`), domain.ScopeTasksManage},
	// La marca «no se espera respuesta» de una persona de Basecamp (MCP
	// `basecamp_mark_person`, command-and-control-768). Manage: quita hilos de
	// lo que el equipo ve como pendiente. El handler pide admin de la org y deja
	// el emparejado con un usuario, que comparte esta ruta, para una persona.
	{http.MethodPut, regexp.MustCompile(`^/api/v1/organizations/[^/]+/basecamp/people/[0-9]+$`), domain.ScopeTasksManage},
	// Documentación: añadir al final de una sección y registrar una decisión.
	//
	// Las dos sólo añaden. `append` concatena en la base sin leer antes, así que
	// no puede pisar a quien tenga el documento abierto autoguardando; y el
	// registro de decisiones es append-only por diseño.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/tabs/[^/]+/append/?$`), domain.ScopeDocsWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/decisions/?$`), domain.ScopeDocsWrite},
	// Apuntar lo que mordió y añadirle lo que llegó después (un commit, la
	// prueba): las dos sólo añaden; título y cuerpo no se editan nunca
	// (domain.Incident).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/incidents/?$`), domain.ScopeDocsWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/incidents/[^/]+/additions/?$`), domain.ScopeDocsWrite},
	// Enlazar una decisión a una tarea o una sección también sólo añade (#91).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/decisions/[^/]+/links/?$`), domain.ScopeDocsWrite},
	// Pedir una revisión, con el permiso de añadir y no con el de pisar: no toca
	// el contenido ni afirma nada sobre él, sólo avisa de que hay algo que mirar.
	// Firmarla sigue fuera del alcance de cualquier token (#84, #92).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/review-request/?$`), domain.ScopeDocsWrite},
	// Crear una página y añadir al final de una: las dos sólo añaden. Es el
	// mismo argumento que crear una lista con tasks:write — sin poder crear
	// páginas, un agente no puede partir un documento de 130 000 caracteres en
	// las páginas que necesita.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/?$`), domain.ScopeDocsWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+/append/?$`), domain.ScopeDocsWrite},
	// Uploading a picture or a PDF to a doc only adds a file (writableDoc still
	// checks the doc). Left out when the MCP's add_doc_page_attachment shipped
	// (command-and-control-577), so every agent's upload answered
	// endpoint-not-scoped. Deleting one stays off this list.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/attachments/?$`), domain.ScopeDocsWrite},
	// Creating a collection, so an agent that just described an API can leave it
	// ready to run. Sharing one is not here on purpose: that reaches other
	// people, and it should take a person to decide.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/collections/?$`), domain.ScopeCollectionsWrite},
	// El muro (#189): publicar feedback, comentar, reaccionar y subir la imagen
	// que se cita. Todo añade. Un comunicado lo rechaza el servicio a un token
	// aunque llegue aquí; editar, borrar y fijar no están.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/posts/?$`), domain.ScopePostsWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/posts/attachments/?$`), domain.ScopePostsWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/posts/[^/]+/comments/?$`), domain.ScopePostsWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/posts/[^/]+/reactions/?$`), domain.ScopePostsWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/posts/[^/]+/comments/[^/]+/reactions/?$`), domain.ScopePostsWrite},
	// Avisarse a uno mismo: la ruta no admite otro destinatario (#153).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/notifications/self$`), domain.ScopeNotifyMe},
	// Escribir en un canal o en un directo, y abrir el directo. Todo añade:
	// editar, retirar y reaccionar no están. Ver ScopeChatWrite.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/chat/?$`), domain.ScopeChatWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/dm/open/?$`), domain.ScopeChatWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/dm/[^/]+/messages/?$`), domain.ScopeChatWrite},
	// Subir el fichero que el mensaje cita: sin esto send_message no adjunta.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/chat/attachments/?$`), domain.ScopeChatWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/dm/[^/]+/attachments/?$`), domain.ScopeChatWrite},
	// Corregir y retirar un mensaje propio de canal o de directo
	// (command-and-control-547). Manage: pisa lo que ya se dijo. El servicio
	// sigue exigiendo la autoría —también al token de un superadmin— y, para
	// retirar, que lo escribiera un agente (domain.MessageChanger). El id es un
	// UUID y no `[^/]+`: si no, `DELETE …/chat/follow` también entraría.
	// Sentar o levantar identidades de agente en un canal: reemplaza qué
	// sesiones despierta lo que se escriba ahí, así que cambia lo que hay
	// (manage) y no sólo añade. Sólo el dueño de cada identidad puede, y el
	// servicio lo exige también al token de un superadmin.
	{http.MethodPut, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/chat/agents/?$`), domain.ScopeChatManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/chat/[0-9a-fA-F-]{36}$`), domain.ScopeChatManage},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/chat/[0-9a-fA-F-]{36}$`), domain.ScopeChatManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/dm/[^/]+/messages/[0-9a-fA-F-]{36}$`), domain.ScopeChatManage},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/dm/[^/]+/messages/[0-9a-fA-F-]{36}$`), domain.ScopeChatManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/reports/[^/]+/comments/?$`), domain.ScopeReportsWrite},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/reports/[^/]+/images/?$`), domain.ScopeReportsWrite},
	// Changes what already exists.
	// Renaming a list or a space, and pointing one at a tenant's channel.
	//
	// The binding is the part worth pausing on: it decides whether work created
	// in that list shows up on a client's board. A token with tasks:manage can
	// now do that — bounded to channels of the same organization, which the
	// repository enforces, so it can't reach a tenant nobody here works with.
	//
	// It is here because the alternative was worse: the setting existed and
	// nothing could reach it. No console screen, no token — a feature that could
	// only be changed by editing the database.
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/task-lists/[^/]+$`), domain.ScopeTasksManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+$`), domain.ScopeTasksManage},
	// Las fuentes del espacio: qué tablero de fuera es el suyo, cuál es su
	// registro de reglas y hasta cuándo se leyó cada una. Manage: cambia lo que
	// los textos del espacio enlazan y qué relee la puesta al día.
	{http.MethodPut, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/sources/?$`), domain.ScopeTasksManage},
	// Fijar en un espacio y quitarlo (command-and-control-670): un puntero, no
	// borra ni cambia lo fijado.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/pins/?$`), domain.ScopeTasksWrite},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/pins/[0-9a-fA-F-]{36}$`), domain.ScopeTasksManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/sources/[^/]+/synced$`), domain.ScopeTasksManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/task-spaces/[^/]+/basecamp/catchup/?$`), domain.ScopeTasksManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/tasks/[^/]+$`), domain.ScopeTasksManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/tasks/[^/]+/move/?$`), domain.ScopeTasksManage},
	// Reclamar mueve la tarea y añade responsable: cambia, no añade. Faltó al
	// estrenar la ruta (#212) y `update_task claim` contestaba endpoint-not-scoped.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/tasks/[^/]+/claim/?$`), domain.ScopeTasksManage},
	// Soltarla es lo contrario, y cambia lo mismo (command-and-control-606).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/tasks/[^/]+/release/?$`), domain.ScopeTasksManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/notes/[^/]+$`), domain.ScopeNotesManage},
	// Reemplazar una sección entera, y poner dueño o línea fijada.
	//
	// El `PUT` pisa el cuerpo, que es exactamente lo que separa Manage de Write.
	// Va con detección de conflicto: sin el hash de lo que se leyó, el servidor
	// lo rechaza en vez de borrar lo que otro escribió mientras tanto.
	//
	// El `PATCH` alcanza dueño y línea fijada, **no** «revisado»: el handler
	// niega la firma a cualquier petición que llegue con un token
	// (`domain.DocReviewSigner`, con `ViaToken`, que pone la rama PAT de
	// AuthMiddleware). La restricción vive ahí y no en esta tabla porque depende
	// de un campo del cuerpo, y esta tabla sólo ve método y ruta.
	//
	// Hasta el 27-sep-2026 este comentario ya decía que ningún token podía
	// firmar, y no era verdad: el handler sólo pedía superadmin, y el token de un
	// superadmin lo es (#84).
	{http.MethodPut, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/tabs/[^/]+$`), domain.ScopeDocsManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+$`), domain.ScopeDocsManage},
	// Pedir cambios: el otro veredicto de una revisión. Está aquí para que el
	// token llegue al handler y oiga por qué no (`changes-needs-a-person`,
	// DocChangesRequester), igual que la firma por el PATCH; un
	// `endpoint-not-scoped` no le diría nada (command-and-control-616).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/changes-request/?$`), domain.ScopeDocsManage},
	// Pisar, mover, mandar a la papelera y restaurar una página: todo cambia lo
	// que ya hay, así que es Manage. La papelera entra porque se recupera desde
	// la app y un agente que creó una página equivocada tiene que poder
	// deshacerla; **no existe purga**, así que ningún token destruye contenido.
	{http.MethodPut, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+$`), domain.ScopeDocsManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+/move/?$`), domain.ScopeDocsManage},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+$`), domain.ScopeDocsManage},
	// Abrir o cerrar un incidente cambia lo que dice del mundo: Manage.
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/incidents/[^/]+$`), domain.ScopeDocsManage},
	// Quitar un enlace de una decisión cambia a qué dice aplicarse (#91).
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/docs/decisions/[^/]+/links/[^/]+$`), domain.ScopeDocsManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+/restore/?$`), domain.ScopeDocsManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+/versions/[^/]+/restore/?$`), domain.ScopeDocsManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/reports/[^/]+$`), domain.ScopeReportsManage},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/reports/[^/]+/images/[^/]+$`), domain.ScopeReportsManage},
	// Correcting or withdrawing a comment. Under manage rather than write
	// because both overwrite what was already said, and reachable at all
	// because the service still only lets the author touch their own: a token
	// is the person, so refusing here left them able to fix a typo in the app
	// and not through their own token.
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/reports/[^/]+/comments/[^/]+$`), domain.ScopeReportsManage},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/reports/[^/]+/comments/[^/]+$`), domain.ScopeReportsManage},
	// Task comments, for the same reason and with the same guard: the handler
	// still only lets the author touch their own (commentScope), so a token —
	// which *is* the person — could correct a typo through the app but not
	// through itself.
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/tasks/[^/]+/comments/[^/]+$`), domain.ScopeTasksManage},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/tasks/[^/]+/comments/[^/]+$`), domain.ScopeTasksManage},
	// Configurar un servicio desplegable: registrarlo, editar su despliegue y
	// sus secrets por nombre. Desplegar, volver atrás, borrar y la llave del
	// CI **no** están: un token configura, una persona aprieta el botón. El
	// comando de migraciones lo rechaza el handler (ver ScopeDeploysManage).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/servers/[^/]+/deployables/?$`), domain.ScopeDeploysManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/servers/[^/]+/deployables/[^/]+$`), domain.ScopeDeploysManage},
	{http.MethodPut, regexp.MustCompile(`^/api/v1/servers/[^/]+/deployables/[^/]+/secret-refs$`), domain.ScopeDeploysManage},
	// Configurar un servidor: guardar una versión de su config y crear o
	// guardar una plantilla. Todo añade una versión y no pisa ninguna.
	// Cambiar la conexión y borrar **no** están (ScopeServersManage).
	//
	// Y **registrar** una ejecución, que es lo que hace `cac provision` desde
	// una terminal: abrir la fila y cerrarla. Registrar no aplica nada —el
	// playbook corre en la máquina de quien lo lanza, con su agente SSH y su
	// 1Password, que piden aprobación— y sin esto lo que se aplicó desde una
	// terminal no quedaría en el historial. El MCP no tiene ninguna herramienta
	// que corra un playbook (`mcp::tests::the_server_config_tools_configure_but_never_apply`).
	// Y con un token, abrir la fila exige una petición autorizada: sin ella,
	// 403 `grant-required` (ProvisioningService.Start, decisión 4d28f4ab).
	{http.MethodPut, regexp.MustCompile(`^/api/v1/servers/[^/]+/config$`), domain.ScopeServersManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/servers/[^/]+/provisioning-runs/?$`), domain.ScopeServersManage},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/servers/[^/]+/provisioning-runs/[^/]+$`), domain.ScopeServersManage},
	// Pedir una ejecución y mandar su ensayo. **Decidir no está, ni estará**:
	// aprobar es de una persona en persona (ProvisioningService.Decide).
	{http.MethodPost, regexp.MustCompile(`^/api/v1/servers/[^/]+/provisioning-requests/?$`), domain.ScopeServersManage},
	{http.MethodPut, regexp.MustCompile(`^/api/v1/servers/[^/]+/provisioning-requests/[^/]+/check$`), domain.ScopeServersManage},
	// Descartar la suya si se quedó sin ensayo: no decide ni corre nada.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/servers/[^/]+/provisioning-requests/[^/]+/discard$`), domain.ScopeServersManage},
	// Volver a verificar una que falló la verificación: sólo repite una
	// lectura, y la cierra lo que esa lectura diga.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/servers/[^/]+/provisioning-requests/[^/]+/reverify$`), domain.ScopeServersManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/organizations/[^/]+/server-templates/?$`), domain.ScopeServersManage},
	{http.MethodPut, regexp.MustCompile(`^/api/v1/organizations/[^/]+/server-templates/[^/]+$`), domain.ScopeServersManage},
	// Playbook packages: publishing a version proposes content, it runs
	// nothing; running it keeps asking for a rehearsal and a person.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/organizations/[^/]+/provisioning-packages/?$`), domain.ScopeServersManage},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/organizations/[^/]+/provisioning-packages/[^/]+/versions$`), domain.ScopeServersManage},
	// Compartir una página fuera de la organización, y cerrar el enlace. Con su
	// propio permiso: ver ScopeDocsShare. Listar —los de una página o los de
	// toda la organización (`GET /organizations/{id}/doc-shares`,
	// command-and-control-577)— es un GET y no lo necesita: lo lee quien ya
	// puede leer los documentos.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+/shares/?$`), domain.ScopeDocsShare},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/doc-shares/[^/]+$`), domain.ScopeDocsShare},
	// Cambiar los nombres de un enlace (command-and-control-619): decide quién
	// de fuera puede firmar una respuesta, así que el mismo permiso que abrirlo.
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/doc-shares/[^/]+$`), domain.ScopeDocsShare},
	// Contestar dentro de un punto de una página compartida, y marcarlo
	// aplicado o descartado o ponerle su destino oculto
	// (command-and-control-577, P4). Las dos con el permiso de escribir
	// documentación: contestar sólo añade al hilo, y marcar deja su línea en
	// él, sin tocar el cuerpo de la página. Es lo que el agente hace al
	// terminar de aplicar. Leer los hilos y esperar respuestas son GET.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+/points/[^/]+/messages/?$`), domain.ScopeDocsWrite},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/docs/[^/]+/[^/]+/pages/[^/]+/points/[^/]+$`), domain.ScopeDocsWrite},
	// Organization skills: creating and updating append an immutable version row without erasing history.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/orgs/[^/]+/skills/?$`), domain.ScopeTasksWrite},
	{http.MethodPut, regexp.MustCompile(`^/api/v1/orgs/[^/]+/skills/[^/]+$`), domain.ScopeTasksWrite},
}

// patScopeFor reports the scope this request needs, and whether it's reachable
// by a token at all.
func patScopeFor(r *http.Request) (string, bool) {
	for _, e := range patWritable {
		if r.Method == e.method && e.path.MatchString(r.URL.Path) {
			return e.scope, true
		}
	}
	return "", false
}
