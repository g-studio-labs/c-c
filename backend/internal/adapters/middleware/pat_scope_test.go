package middleware

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func req(method, path string) *http.Request {
	return httptest.NewRequest(method, path, nil)
}

// Each endpoint asks for the scope that matches what it can destroy: adding a
// task or a comment is append-only, changing one is not.
func TestEachEndpointAsksForTheRightScope(t *testing.T) {
	cases := []struct {
		method, path, want string
	}{
		{http.MethodPost, "/api/v1/task-lists/abc-123/tasks", domain.ScopeTasksWrite},
		// Contestar en un punto y marcarlo (command-and-control-577).
		{http.MethodPost, "/api/v1/docs/list/abc/pages/p1/points/1.1/messages", domain.ScopeDocsWrite},
		{http.MethodPost, "/api/v1/docs/list/abc/pages/p1/points/_/messages", domain.ScopeDocsWrite},
		{http.MethodPost, "/api/v1/docs/d1/attachments", domain.ScopeDocsWrite},
		{http.MethodPatch, "/api/v1/docs/list/abc/pages/p1/points/1.1", domain.ScopeDocsWrite},
		// The tree a task lives in. Adding to it is append-only; removing from
		// it is not on the allowlist at all.
		{http.MethodPost, "/api/v1/task-spaces/", domain.ScopeTasksWrite},
		{http.MethodPost, "/api/v1/task-spaces/abc/folders", domain.ScopeTasksWrite},
		{http.MethodPost, "/api/v1/task-spaces/abc/lists", domain.ScopeTasksWrite},
		{http.MethodPost, "/api/v1/tasks/abc/comments", domain.ScopeTasksWrite},
		// Creating a tag adds; renaming one is not reachable (command-and-control-699).
		{http.MethodPost, "/api/v1/task-tags", domain.ScopeTasksWrite},
		{http.MethodPatch, "/api/v1/tasks/abc", domain.ScopeTasksManage},
		// Renaming a list or a space, and pointing one at a tenant's channel.
		// Manage rather than write: the binding decides whether work created there
		// shows up on a client's board, which is changing something, not adding to
		// it. The same-organization check in the repository is what stops it
		// reaching a tenant nobody here works with.
		{http.MethodPatch, "/api/v1/task-lists/abc", domain.ScopeTasksManage},
		{http.MethodPatch, "/api/v1/task-spaces/abc", domain.ScopeTasksManage},
		// Las fuentes del espacio y su cursor (MCP set_space_sources).
		{http.MethodPut, "/api/v1/task-spaces/abc/sources", domain.ScopeTasksManage},
		{http.MethodPost, "/api/v1/task-spaces/abc/sources/xyz/synced", domain.ScopeTasksManage},
		{http.MethodPost, "/api/v1/task-spaces/abc/basecamp/catchup", domain.ScopeTasksManage},
		{http.MethodPost, "/api/v1/tasks/abc/move", domain.ScopeTasksManage},
		// Reclamar: se pide desde el MCP (update_task claim) con un token.
		{http.MethodPost, "/api/v1/tasks/abc/claim", domain.ScopeTasksManage},
		// Y soltarla (update_task release), con el mismo permiso.
		{http.MethodPost, "/api/v1/tasks/abc/release", domain.ScopeTasksManage},
		// Las metas (command-and-control-606): crear, partir y anotar agregan;
		// cambiarla, su estado y reclamar la siguiente pieza cambian.
		{http.MethodPost, "/api/v1/goals", domain.ScopeTasksWrite},
		{http.MethodPost, "/api/v1/goals/abc/pieces", domain.ScopeTasksWrite},
		{http.MethodPost, "/api/v1/goals/abc/entries", domain.ScopeTasksWrite},
		{http.MethodPatch, "/api/v1/goals/abc", domain.ScopeTasksManage},
		{http.MethodPost, "/api/v1/goals/abc/status", domain.ScopeTasksManage},
		{http.MethodPost, "/api/v1/goals/abc/claim-next", domain.ScopeTasksManage},
		{http.MethodPost, "/api/v1/task-spaces/abc/claim-next", domain.ScopeTasksManage},
		{http.MethodPost, "/api/v1/notes/", domain.ScopeNotesWrite},
		// Append-only, like creating the page it hangs off.
		{http.MethodPost, "/api/v1/notes/abc/attachments", domain.ScopeNotesWrite},
		// Y a una tarea, con el permiso de escribir tareas (MCP add_task_attachment).
		{http.MethodPost, "/api/v1/tasks/abc/attachments", domain.ScopeTasksWrite},
		// Enlazar a mano una PR a una tarea: añade, no pisa.
		{http.MethodPost, "/api/v1/tasks/abc/git/prs", domain.ScopeTasksWrite},
		{http.MethodPut, "/api/v1/tasks/abc/links", domain.ScopeTasksWrite},
		{http.MethodPost, "/api/v1/tasks/abc/links/l1/review", domain.ScopeTasksWrite},
		{http.MethodDelete, "/api/v1/tasks/abc/links/l1", domain.ScopeTasksWrite},
		// Enlazar con Basecamp añade; soltar quita lo que alguien dejó.
		{http.MethodPost, "/api/v1/tasks/abc/basecamp", domain.ScopeTasksWrite},
		{http.MethodDelete, "/api/v1/tasks/abc/basecamp/5001", domain.ScopeTasksManage},
		// La carga de hilos de Basecamp (command-and-control-581): pone al día
		// lo que lee todo el equipo, también su ensayo por la misma ruta.
		{http.MethodPost, "/api/v1/organizations/o1/basecamp/backfill", domain.ScopeTasksManage},
		{http.MethodPatch, "/api/v1/notes/abc", domain.ScopeNotesManage},
		{http.MethodPost, "/api/v1/reports/abc/comments", domain.ScopeReportsWrite},
		{http.MethodPost, "/api/v1/reports/abc/images", domain.ScopeReportsWrite},
		{http.MethodPatch, "/api/v1/reports/abc", domain.ScopeReportsManage},
		{http.MethodDelete, "/api/v1/reports/abc/images/xyz", domain.ScopeReportsManage},
		// Overwriting what was said, so manage and not write. The author check
		// in the service is what keeps this to the token holder's own words.
		{http.MethodPatch, "/api/v1/reports/abc/comments/xyz", domain.ScopeReportsManage},
		{http.MethodDelete, "/api/v1/reports/abc/comments/xyz", domain.ScopeReportsManage},
		{http.MethodPatch, "/api/v1/tasks/abc/comments/xyz", domain.ScopeTasksManage},
		{http.MethodDelete, "/api/v1/tasks/abc/comments/xyz", domain.ScopeTasksManage},
		{http.MethodPost, "/api/v1/collections/", domain.ScopeCollectionsWrite},
		// Documentación. Añadir al final y registrar una decisión sólo agregan:
		// `append` concatena en la base sin leer antes, así que no puede pisar a
		// quien esté escribiendo, y el registro es append-only por diseño.
		{http.MethodPost, "/api/v1/docs/list/abc/tabs/runbook/append", domain.ScopeDocsWrite},
		// Lo que mordió: apuntarlo y añadirle un commit sólo agregan; cambiar su
		// estado cambia lo que dice del mundo (domain.Incident).
		{http.MethodPost, "/api/v1/docs/list/abc/incidents", domain.ScopeDocsWrite},
		{http.MethodPost, "/api/v1/incidents/abc/additions", domain.ScopeDocsWrite},
		{http.MethodPatch, "/api/v1/incidents/abc", domain.ScopeDocsManage},
		{http.MethodPost, "/api/v1/docs/space/abc/decisions", domain.ScopeDocsWrite},
		// Enlazar una decisión añade; quitar un enlace cambia lo que dice (#91).
		{http.MethodPost, "/api/v1/docs/decisions/d1/links", domain.ScopeDocsWrite},
		{http.MethodDelete, "/api/v1/docs/decisions/d1/links/l1", domain.ScopeDocsManage},
		// Pedir una revisión sólo añade (#92): con `docs:write`, no `docs:manage`.
		{http.MethodPost, "/api/v1/docs/list/abc/review-request", domain.ScopeDocsWrite},
		// Páginas: crear y añadir sólo añaden; pisar, mover, papelera y
		// restaurar cambian lo que hay.
		{http.MethodPost, "/api/v1/docs/list/abc/pages", domain.ScopeDocsWrite},
		{http.MethodPost, "/api/v1/docs/list/abc/pages/p1/append", domain.ScopeDocsWrite},
		{http.MethodPut, "/api/v1/docs/list/abc/pages/p1", domain.ScopeDocsManage},
		{http.MethodPost, "/api/v1/docs/list/abc/pages/p1/move", domain.ScopeDocsManage},
		{http.MethodDelete, "/api/v1/docs/list/abc/pages/p1", domain.ScopeDocsManage},
		{http.MethodPost, "/api/v1/docs/list/abc/pages/p1/restore", domain.ScopeDocsManage},
		{http.MethodPost, "/api/v1/docs/list/abc/pages/p1/versions/v1/restore", domain.ScopeDocsManage},
		// Reemplazar una sección entera, y poner dueño o línea fijada.
		{http.MethodPut, "/api/v1/docs/list/abc/tabs/overview", domain.ScopeDocsManage},
		{http.MethodPatch, "/api/v1/docs/folder/abc", domain.ScopeDocsManage},
		// Configurar el despliegue de un servicio (16-oct-2026): registrar uno,
		// editarlo y poner sus secrets por nombre.
		{http.MethodPost, "/api/v1/servers/s1/deployables", domain.ScopeDeploysManage},
		{http.MethodPatch, "/api/v1/servers/s1/deployables/d1", domain.ScopeDeploysManage},
		{http.MethodPut, "/api/v1/servers/s1/deployables/d1/secret-refs", domain.ScopeDeploysManage},
		// Avisarse a uno mismo (#153). La ruta no lleva destinatario.
		{http.MethodPost, "/api/v1/notifications/self", domain.ScopeNotifyMe},
		// El muro (#189): publicar, subir la imagen que se cita, comentar y
		// reaccionar. Todo añade.
		{http.MethodPost, "/api/v1/posts", domain.ScopePostsWrite},
		{http.MethodPost, "/api/v1/posts/attachments", domain.ScopePostsWrite},
		{http.MethodPost, "/api/v1/posts/p1/comments", domain.ScopePostsWrite},
		{http.MethodPost, "/api/v1/posts/p1/reactions", domain.ScopePostsWrite},
		{http.MethodPost, "/api/v1/posts/p1/comments/c1/reactions", domain.ScopePostsWrite},
		// Canales y directos (22-oct-2026): escribir y abrir el directo.
		{http.MethodPost, "/api/v1/task-spaces/s1/chat", domain.ScopeChatWrite},
		{http.MethodPost, "/api/v1/dm/open", domain.ScopeChatWrite},
		{http.MethodPost, "/api/v1/dm/c1/messages", domain.ScopeChatWrite},
		{http.MethodPost, "/api/v1/task-spaces/s1/chat/attachments", domain.ScopeChatWrite},
		{http.MethodPost, "/api/v1/dm/c1/attachments", domain.ScopeChatWrite},
		// Corregir y retirar lo propio (command-and-control-547).
		{http.MethodPatch, "/api/v1/task-spaces/s1/chat/0b9c2f4e-6a1d-4c3b-9e8f-1a2b3c4d5e6f", domain.ScopeChatManage},
		{http.MethodDelete, "/api/v1/task-spaces/s1/chat/0b9c2f4e-6a1d-4c3b-9e8f-1a2b3c4d5e6f", domain.ScopeChatManage},
		{http.MethodPatch, "/api/v1/dm/c1/messages/0b9c2f4e-6a1d-4c3b-9e8f-1a2b3c4d5e6f", domain.ScopeChatManage},
		{http.MethodDelete, "/api/v1/dm/c1/messages/0b9c2f4e-6a1d-4c3b-9e8f-1a2b3c4d5e6f", domain.ScopeChatManage},
		// Sentar identidades de agente en un canal: manage, no write.
		{http.MethodPut, "/api/v1/task-spaces/s1/chat/agents", domain.ScopeChatManage},
		// La config de un servidor y las plantillas (31-oct-2026).
		{http.MethodPut, "/api/v1/servers/s1/config", domain.ScopeServersManage},
		{http.MethodPost, "/api/v1/organizations/o1/server-templates", domain.ScopeServersManage},
		{http.MethodPut, "/api/v1/organizations/o1/server-templates/t1", domain.ScopeServersManage},
		// Registrar lo que `cac provision` aplica desde una terminal.
		{http.MethodPost, "/api/v1/servers/s1/provisioning-runs", domain.ScopeServersManage},
		{http.MethodPatch, "/api/v1/servers/s1/provisioning-runs/r1", domain.ScopeServersManage},
		// Pedir una ejecución y mandar su ensayo (31-oct-2026, decisión 4d28f4ab).
		{http.MethodPost, "/api/v1/servers/s1/provisioning-requests", domain.ScopeServersManage},
		{http.MethodPut, "/api/v1/servers/s1/provisioning-requests/q1/check", domain.ScopeServersManage},
		{http.MethodPost, "/api/v1/servers/s1/provisioning-requests/q1/discard", domain.ScopeServersManage},
		{http.MethodPost, "/api/v1/servers/s1/provisioning-requests/q1/reverify", domain.ScopeServersManage},
	}
	for _, c := range cases {
		got, ok := patScopeFor(req(c.method, c.path))
		if !ok || got != c.want {
			t.Errorf("%s %s → (%q, %v), want %q", c.method, c.path, got, ok, c.want)
		}
	}
}

// Escribir en el chat no es editar ni retirar lo dicho, ni reaccionar ni
// mover la marca de leído de nadie (22-oct-2026).
func TestChatWriteOnlyAdds(t *testing.T) {
	for _, c := range []struct{ method, path string }{
		{http.MethodPatch, "/api/v1/task-spaces/s1/chat/0b9c2f4e-6a1d-4c3b-9e8f-1a2b3c4d5e6f"},
		{http.MethodDelete, "/api/v1/task-spaces/s1/chat/0b9c2f4e-6a1d-4c3b-9e8f-1a2b3c4d5e6f"},
		{http.MethodPost, "/api/v1/task-spaces/s1/chat/m1/reactions"},
		{http.MethodPatch, "/api/v1/dm/c1/messages/0b9c2f4e-6a1d-4c3b-9e8f-1a2b3c4d5e6f"},
		{http.MethodDelete, "/api/v1/dm/c1/messages/0b9c2f4e-6a1d-4c3b-9e8f-1a2b3c4d5e6f"},
		{http.MethodPost, "/api/v1/dm/c1/read"},
	} {
		if scope, ok := patScopeFor(req(c.method, c.path)); ok && scope == domain.ScopeChatWrite {
			t.Errorf("%s %s no puede abrirse con chat:write", c.method, c.path)
		}
	}
	if !domain.ValidScope(domain.ScopeChatWrite) {
		t.Fatal("chat:write tiene que poder pedirse al crear un token")
	}
}

// chat:manage corrige y retira mensajes, y nada más del canal: dejar de seguir
// uno, reaccionar o mover la marca de leído no son corregir lo dicho
// (command-and-control-547). `DELETE …/chat/follow` tiene la misma forma que
// retirar un mensaje cuyo id fuera «follow».
func TestChatManageOnlyTouchesMessages(t *testing.T) {
	for _, c := range []struct{ method, path string }{
		{http.MethodDelete, "/api/v1/task-spaces/s1/chat/follow"},
		{http.MethodPost, "/api/v1/task-spaces/s1/chat/follow"},
		{http.MethodPost, "/api/v1/task-spaces/s1/chat/read"},
		{http.MethodPost, "/api/v1/task-spaces/s1/chat/m1/reactions"},
		{http.MethodPost, "/api/v1/dm/c1/messages/m1/reactions"},
		{http.MethodPost, "/api/v1/dm/c1/read"},
	} {
		if scope, ok := patScopeFor(req(c.method, c.path)); ok && scope == domain.ScopeChatManage {
			t.Errorf("%s %s no puede abrirse con chat:manage", c.method, c.path)
		}
	}
}

// Seating an agent on a channel decides which sessions what is written there
// wakes: it takes chat:manage, which chat:write does not carry, and it is only
// the PUT on that exact path.
func TestSeatingAnAgentNeedsChatManage(t *testing.T) {
	for _, c := range []struct{ method, path string }{
		{http.MethodPost, "/api/v1/task-spaces/s1/chat/agents"},
		{http.MethodPatch, "/api/v1/task-spaces/s1/chat/agents"},
		{http.MethodDelete, "/api/v1/task-spaces/s1/chat/agents"},
		{http.MethodPut, "/api/v1/task-spaces/s1/chat/agents/x"},
	} {
		if scope, ok := patScopeFor(req(c.method, c.path)); ok && (scope == domain.ScopeChatWrite || scope == domain.ScopeChatManage) {
			t.Errorf("%s %s no puede abrirse con un scope de chat", c.method, c.path)
		}
	}
	if scope, ok := patScopeFor(req(http.MethodPut, "/api/v1/task-spaces/s1/chat/agents")); !ok || scope == domain.ScopeChatWrite {
		t.Errorf("PUT chat/agents: (%q, %v), want chat:manage and never chat:write", scope, ok)
	}
}

// A token that can add things must not be able to change or destroy them.
func TestAppendScopeCannotChangeExistingWork(t *testing.T) {
	for _, path := range []string{
		"/api/v1/tasks/abc", "/api/v1/tasks/abc/move", "/api/v1/tasks/abc/comments/xyz",
		// An append-only token must not be able to point a list at a client's
		// board: that publishes work, it doesn't add any.
		"/api/v1/task-lists/abc", "/api/v1/task-spaces/abc",
	} {
		scope, _ := patScopeFor(req(http.MethodPatch, path))
		if scope == domain.ScopeTasksWrite {
			t.Errorf("%s must not be reachable with the append-only scope", path)
		}
	}
	// Lo mismo en documentación: reemplazar una sección borra lo que hubiera, y
	// poner dueño cambia de quién es. Ninguna de las dos es añadir.
	for _, c := range []struct{ method, path string }{
		{http.MethodPut, "/api/v1/docs/list/abc/tabs/overview"},
		{http.MethodPatch, "/api/v1/docs/list/abc"},
		{http.MethodPatch, "/api/v1/incidents/abc"},
	} {
		scope, _ := patScopeFor(req(c.method, c.path))
		if scope == domain.ScopeDocsWrite {
			t.Errorf("%s %s must not be reachable with the append-only scope", c.method, c.path)
		}
	}
}

// Everything not on the allowlist stays out of reach for any token, scoped or
// not — deleting, minting tokens, creating users, touching the hierarchy.
//
// `POST /task-spaces/` moved out too: building the tree is adding, and an
// agent that can write tasks but not the list to put them in is half a tool.
//
// `PATCH /tasks/{id}/comments/{id}` used to be on this list and deliberately
// so. It moved out for the same reason the report one did: a token is the
// person, the handler still refuses anyone else's comment, and leaving it here
// meant someone could fix a typo in the app but not through their own token.
func TestUnlistedEndpointsAreUnreachable(t *testing.T) {
	unreachable := []*http.Request{
		req(http.MethodPost, "/api/v1/auth/tokens"),
		// The one that matters most: a token must not be able to widen its own
		// permissions. Re-permissioning takes a real session.
		req(http.MethodPatch, "/api/v1/auth/tokens/abc"),
		req(http.MethodDelete, "/api/v1/auth/tokens/abc"),
		req(http.MethodDelete, "/api/v1/tasks/abc"),
		// Adjuntar sí; quitar un adjunto, no.
		req(http.MethodDelete, "/api/v1/tasks/abc/attachments/a1"),
		req(http.MethodDelete, "/api/v1/docs/d1/attachments/a1"),
		req(http.MethodDelete, "/api/v1/task-lists/abc/tasks"),
		req(http.MethodPost, "/api/v1/task-lists/abc/tasks/extra"),
		req(http.MethodPost, "/api/v1/task-lists/abc/statuses"),
		req(http.MethodPost, "/api/v1/users/"),
		req(http.MethodPatch, "/api/v1/task-tags/abc"),
		// Creating a collection is allowed; everything that touches one that
		// already exists — or hands it to someone else — is not.
		req(http.MethodDelete, "/api/v1/collections/abc"),
		req(http.MethodPost, "/api/v1/collections/abc/shares"),
		req(http.MethodDelete, "/api/v1/collections/abc/shares/u1"),
		req(http.MethodPut, "/api/v1/docs/space/abc"),
		req(http.MethodDelete, "/api/v1/notes/abc"),
		req(http.MethodPut, "/api/v1/notes/tree"),
		// Removing someone's report outright is still nobody's to do with a
		// token — unlike a comment, which the author may withdraw.
		req(http.MethodDelete, "/api/v1/reports/abc"),
		req(http.MethodPost, "/api/v1/report-projects/"),
		// Emptying the trash and purging are irreversible; no scope reaches them.
		req(http.MethodDelete, "/api/v1/notes/trash"),
		req(http.MethodDelete, "/api/v1/notes/trash/abc"),
		req(http.MethodPost, "/api/v1/notes/trash/abc/restore"),
		// Del muro, con token sólo se añade: publicar un borrador (que es lo
		// que un borrador existe para dejarle a una persona), editar, fijar y
		// borrar, no.
		req(http.MethodPost, "/api/v1/posts/p1/publish"),
		req(http.MethodPatch, "/api/v1/posts/p1"),
		req(http.MethodPost, "/api/v1/posts/p1/pin"),
		req(http.MethodDelete, "/api/v1/posts/p1"),
		req(http.MethodDelete, "/api/v1/posts/p1/comments/c1"),
		// De Basecamp, un token carga hilos; conectar, desconectar, enlazar
		// proyectos o casar personas sigue siendo de una persona.
		req(http.MethodPost, "/api/v1/organizations/o1/basecamp/connect"),
		req(http.MethodDelete, "/api/v1/organizations/o1/basecamp/"),
		req(http.MethodPut, "/api/v1/organizations/o1/basecamp/projects/42"),
		req(http.MethodPut, "/api/v1/organizations/o1/basecamp/people/7/extra"),
		req(http.MethodPost, "/api/v1/organizations/o1/basecamp/backfill/extra"),
	}
	for _, r := range unreachable {
		if _, ok := patScopeFor(r); ok {
			t.Errorf("%s %s must not be reachable by a token", r.Method, r.URL.Path)
		}
	}
}

// Reading needs no scope at all — the middleware only consults the allowlist
// for non-GET. This is the property that lets another app back its "my reports"
// view and its board with a plain read-only token, instead of a username and a
// password it has to store, refresh and rotate by hand.
func TestReadingNeedsNoScope(t *testing.T) {
	for _, path := range []string{
		"/api/v1/reports/",
		"/api/v1/reports/abc",
		"/api/v1/reports/transitions",
		"/api/v1/reports/taxonomy",
	} {
		if _, ok := patScopeFor(req(http.MethodGet, path)); ok {
			t.Errorf("GET %s should not be in the write allowlist at all", path)
		}
	}
}

// The shared access logger writes the request URI, and several endpoints take a
// credential in the query because the browser API fetching them cannot set a
// header (EventSource, <img>). Without redaction every one of those lands in
// the log in clear text — latent rather than absent, since it only appears once
// those endpoints are actually used.
func TestTheAccessLogNeverWritesACredential(t *testing.T) {
	for _, c := range []struct{ in, leaked string }{
		{"/api/v1/events?token=secret-abc", "secret-abc"},
		{"/api/v1/notes/n1/attachments/a1/raw?token=secret-abc", "secret-abc"},
		{"/api/v1/reports/r1/images/i1?sig=secret-sig&exp=1", "secret-sig"},
		{"/ingest/v1/reports/r1/comments?token=secret-abc", "secret-abc"},
	} {
		got := redactQuery(c.in)
		if strings.Contains(got, c.leaked) {
			t.Errorf("redactQuery(%q) = %q — still leaks the credential", c.in, got)
		}
		if !strings.Contains(got, "REDACTED") {
			t.Errorf("redactQuery(%q) = %q, want the value replaced", c.in, got)
		}
	}

	// Ordinary URLs must survive untouched, or debugging gets worse.
	for _, in := range []string{
		"/api/v1/reports/",
		"/api/v1/reports/?status=open&limit=50",
		"/api/v1/notes/n1",
	} {
		if got := redactQuery(in); got != in {
			t.Errorf("redactQuery(%q) = %q, want it unchanged", in, got)
		}
	}

	// A query we can't parse is dropped rather than logged hopefully.
	if got := redactQuery("/x?%zz"); strings.Contains(got, "%zz") {
		t.Errorf("unparseable query should not be logged verbatim, got %q", got)
	}
}

// Un token configura un servicio; **no** lo despliega, ni vuelve atrás, ni lo
// borra, ni saca la llave del CI. Mutante: abrir alguna de éstas a un token.
func TestATokenConfiguresButNeverDeploys(t *testing.T) {
	for _, c := range []struct{ method, path string }{
		{http.MethodPost, "/api/v1/servers/s1/deployables/d1/deploy"},
		{http.MethodPost, "/api/v1/servers/s1/deployables/d1/deployments/x/rollback"},
		{http.MethodDelete, "/api/v1/servers/s1/deployables/d1"},
		{http.MethodPost, "/api/v1/servers/s1/deployables/d1/ci-key"},
		{http.MethodPost, "/api/v1/servers/s1/deployables/d1/secret-rotations"},
		{http.MethodPatch, "/api/v1/servers/s1"},
		// Ni se borra una plantilla, ni se cambia cómo se entra a un servidor
		// por la ruta de su config (31-oct-2026).
		{http.MethodDelete, "/api/v1/organizations/o1/server-templates/t1"},
		// A published version is never edited nor deleted.
		{http.MethodDelete, "/api/v1/organizations/o1/provisioning-packages/p1"},
		{http.MethodPut, "/api/v1/organizations/o1/provisioning-packages/p1/versions/1"},
		{http.MethodPost, "/api/v1/servers/s1/config"},
		// Un token pide; **nunca** decide. Aprobar su propia petición sería
		// saltarse el protocolo entero (31-oct-2026, decisión 4d28f4ab).
		{http.MethodPost, "/api/v1/servers/s1/provisioning-requests/q1/decision"},
		{http.MethodPut, "/api/v1/servers/s1/provisioning-requests/q1/decision"},
		{http.MethodPatch, "/api/v1/servers/s1/provisioning-requests/q1"},
		{http.MethodDelete, "/api/v1/servers/s1/provisioning-requests/q1"},
	} {
		if scope, ok := patScopeFor(req(c.method, c.path)); ok {
			t.Errorf("%s %s se abrió a un token (%s)", c.method, c.path, scope)
		}
	}
}

// Los pedidos a una persona: un agente los deja, los rehace, los retira, apunta
// la respuesta que la persona dio en la terminal y pide abrirlos en su app,
// todo con `tasks:write`. El «lo abrí» es de la app y un token no lo finge: si
// pudiera, el MCP diría que la app enseñó un pedido que nadie vio.
//
// Roturas que atrapa: una ruta de pedidos que el MCP no puede usar
// (endpoint-not-scoped); pedir otro permiso; dejar que un token conteste «lo
// abrí»; sacar «No debió llegarme» de la lista.
func TestRequestsAreWrittenWithTasksWrite(t *testing.T) {
	for _, r := range []*http.Request{
		req(http.MethodPost, "/api/v1/requests"),
		req(http.MethodPost, "/api/v1/requests/"),
		req(http.MethodPatch, "/api/v1/requests/req-7k2m9x"),
		req(http.MethodPost, "/api/v1/requests/req-7k2m9x/answer"),
		req(http.MethodPost, "/api/v1/requests/req-7k2m9x/withdraw"),
		req(http.MethodPost, "/api/v1/requests/req-7k2m9x/published"),
		req(http.MethodPost, "/api/v1/requests/req-7k2m9x/open"),
		req(http.MethodPost, "/api/v1/requests/req-7k2m9x/misrouted"),
		req(http.MethodPost, "/api/v1/requests/req-7k2m9x/source-check"),
		req(http.MethodPost, "/api/v1/requests/req-7k2m9x/decline"),
	} {
		if got, ok := patScopeFor(r); !ok || got != domain.ScopeTasksWrite {
			t.Errorf("%s %s → %q %v, want tasks:write", r.Method, r.URL.Path, got, ok)
		}
	}
	if _, ok := patScopeFor(req(http.MethodPost, "/api/v1/requests/req-7k2m9x/opened")); ok {
		t.Error("«lo abrí» es de la app: un token no lo puede decir")
	}
	for _, path := range []string{"questions", "reopen", "keep"} {
		if _, ok := patScopeFor(req(http.MethodPost, "/api/v1/requests/req-7k2m9x/"+path)); ok {
			t.Errorf("%s belongs to the person in the app, not to a token", path)
		}
	}
}

func TestOrgSkillsAreVersionedWithTasksWriteAndDeleteStaysRefused(t *testing.T) {
	for _, r := range []*http.Request{
		req(http.MethodPost, "/api/v1/orgs/org-1/skills"),
		req(http.MethodPost, "/api/v1/orgs/org-1/skills/"),
		req(http.MethodPut, "/api/v1/orgs/org-1/skills/ux-review"),
	} {
		if got, ok := patScopeFor(r); !ok || got != domain.ScopeTasksWrite {
			t.Errorf("%s %s -> (%q, %v), want tasks:write", r.Method, r.URL.Path, got, ok)
		}
	}
	if _, ok := patScopeFor(req(http.MethodDelete, "/api/v1/orgs/org-1/skills/ux-review")); ok {
		t.Error("DELETE org skill must stay out of reach for personal access tokens")
	}
}

// Publishing is what saving a server's config is: `servers:manage`.
func TestPublishingAPackageAsksForServersManage(t *testing.T) {
	for _, path := range []string{
		"/api/v1/organizations/o1/provisioning-packages",
		"/api/v1/organizations/o1/provisioning-packages/",
		"/api/v1/organizations/o1/provisioning-packages/p1/versions",
	} {
		if got, ok := patScopeFor(req(http.MethodPost, path)); !ok || got != domain.ScopeServersManage {
			t.Errorf("POST %s → %q %v, want servers:manage", path, got, ok)
		}
	}
}
