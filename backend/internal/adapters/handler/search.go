package handler

import (
	"context"
	"net/http"
	"strconv"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

type SearchHandler interface {
	Search(w http.ResponseWriter, r *http.Request)
	Misses(w http.ResponseWriter, r *http.Request)
	MapProposals(w http.ResponseWriter, r *http.Request)
}

// searcher: lo que el handler usa de service.SearchService. Interfaz para que
// la prueba de las búsquedas fallidas no necesite todas las tablas que busca.
type searcher interface {
	SearchWith(query, orgID, userID string, limit int, opts domain.SearchOptions) (domain.SearchResults, error)
	SearchOrgsWith(query string, orgIDs []string, userID string, limit int, opts domain.SearchOptions) (domain.SearchResults, error)
	RecordMiss(userID, orgID, query, kind string) error
	Misses(orgID string, unscoped bool, days int) ([]domain.SearchMissSummary, error)
	ResolveMisses(userID, orgID string, hit domain.SearchHit) error
	MapProposals(orgID string, unscoped bool, days int) ([]domain.MapProposal, error)
}

type searchHandler struct{ svc searcher }

func NewSearchHandler(svc *service.SearchService) SearchHandler {
	return &searchHandler{svc: svc}
}

// Search answers for whoever holds the token, in the organization they name.
//
// Membership is checked here and the organization dropped if they are not in
// it, rather than trusted downstream: every source that takes an org id treats
// an empty one as "nothing", so a non-member gets their own notes and their own
// messages and not one row more.
func (h *searchHandler) Search(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	orgID := r.URL.Query().Get("orgId")
	limit, _ := strconv.Atoi(r.URL.Query().Get("limit"))
	opts := searchOptions(r)
	var res domain.SearchResults
	var err error
	if orgID == "" {
		// Sin org: en las organizaciones de las que el token es **miembro**, y
		// en ninguna más — tampoco siendo superadmin, que vería las de todo el
		// servidor. Es lo que pide el MCP, y lo que sale de ahí va al contexto
		// de un agente.
		res, err = h.svc.SearchOrgsWith(r.URL.Query().Get("q"), MemberOrgs(user), user.UserID, limit, opts)
	} else {
		// Not even a superadmin: a personal token copies Superadmin, so an
		// agent holding it would read any org on the server. Nobody sees an
		// org they do not belong to (José, 08-12, command-and-control-698).
		if _, member := user.RoleInOrg(orgID); !member {
			orgID = ""
		}
		res, err = h.svc.SearchWith(r.URL.Query().Get("q"), orgID, user.UserID, limit, opts)
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Search failed", err.Error())
		return
	}
	if agentFoundNothing(r.Context(), res) {
		_ = h.svc.RecordMiss(user.UserID, missOrg(user, orgID), r.URL.Query().Get("q"), res.MissKind())
	} else if domain.ViaFrom(r.Context()) == domain.ViaMCP {
		if hit, ok := res.ResolvingHit(); ok {
			_ = h.svc.ResolveMisses(user.UserID, missOrg(user, orgID), hit)
		}
	}
	SendResult(w, http.StatusOK, domain.APIResponse[domain.SearchResults]{Success: true, Data: res})
}

// searchOptions: qué fuentes se buscan. Todas para la app; para el MCP, sólo
// lo que le llega al agente (ver domain.SearchOptions); y `kinds`, si viene,
// manda sobre las dos.
func searchOptions(r *http.Request) domain.SearchOptions {
	opts := domain.SearchForPeople()
	if domain.ViaFrom(r.Context()) == domain.ViaMCP {
		opts = domain.SearchForAgent()
	}
	if k := r.URL.Query().Get("kinds"); k != "" {
		opts = opts.WithKinds(k)
	}
	opts.Groups = wantsGroups(r)
	return opts
}

// agentFoundNothing: si es una búsqueda del MCP que no le dio nada al agente
// (ver domain.SearchMiss), o sólo lo que casaba con alguna de sus palabras
// (`partial`): eso también es no haber encontrado lo que preguntó, y es lo
// que la revisión necesita ver. Las de la app no se guardan.
// Only semantic doc hits count too (see SearchResults.MissKind): the review
// must still see what the lexical branch misses.
func agentFoundNothing(ctx context.Context, res domain.SearchResults) bool {
	return domain.ViaFrom(ctx) == domain.ViaMCP && res.MissKind() != ""
}

// MemberOrgs: las organizaciones de las que el token es miembro, según sus
// membresías. Nunca «todas»: ser superadmin no cuenta aquí.
func MemberOrgs(user *domain.ClaimsJWT) []string {
	out := make([]string, 0, len(user.Orgs))
	for _, o := range user.Orgs {
		if o.OrgID != "" {
			out = append(out, o.OrgID)
		}
	}
	return out
}

// missOrg: la org con la que se guarda una búsqueda fallida. La que se pidió;
// y si no se pidió ninguna (el MCP casi nunca la pasa) y el token es de una
// sola, ésa. Con varias no se sabe de cuál era, y se guarda sin org: hasta el
// 2-nov-2026 se guardaban todas así, y la revisión no podía separarlas.
func missOrg(user *domain.ClaimsJWT, orgID string) string {
	if orgID != "" {
		return orgID
	}
	if orgs := MemberOrgs(user); len(orgs) == 1 {
		return orgs[0]
	}
	return ""
}

// Misses: GET /api/v1/search/misses?orgId=&days=. Lo que los agentes buscaron
// y no encontraron, agrupado: el dato con el que se decide si hace falta
// búsqueda por significado o lo que falta es escribirlo (decisión 82f9678a).
//
// Sólo un admin de la org, o un superadmin: son consultas de todo el equipo, y
// el texto de una puede ser de una tarea que quien pregunta no ve. Las que se
// guardaron sin org sólo las ve un superadmin.
func (h *searchHandler) Misses(w http.ResponseWriter, r *http.Request) {
	user, orgID, days, ok := missesReader(w, r)
	if !ok {
		return
	}
	out, err := h.svc.Misses(orgID, user.Superadmin, days)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the failed searches", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.SearchMissSummary]{Success: true, Data: out})
}

// missesReader: who may read the team's failed searches, shared by Misses and
// MapProposals. It answers the error itself when it refuses.
func missesReader(w http.ResponseWriter, r *http.Request) (user *domain.ClaimsJWT, orgID string, days int, ok bool) {
	user, ok = currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	orgID = r.URL.Query().Get("orgId")
	days, _ = strconv.Atoi(r.URL.Query().Get("days"))
	if !user.Superadmin {
		if role, member := user.RoleInOrg(orgID); orgID == "" || !member || role != domain.OrgRoleAdmin {
			SendErrorResponse(w, http.StatusForbidden, "Only an admin of the organization can read its failed searches", "insufficient-role")
			return user, orgID, days, false
		}
	}
	return user, orgID, days, true
}

// MapProposals: GET /api/v1/search/map-proposals?orgId=&days=. Lines for the
// «Mapa» that failed-then-resolved searches suggest. Proposals only.
func (h *searchHandler) MapProposals(w http.ResponseWriter, r *http.Request) {
	user, orgID, days, ok := missesReader(w, r)
	if !ok {
		return
	}
	out, err := h.svc.MapProposals(orgID, user.Superadmin, days)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the map proposals", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.MapProposal]{Success: true, Data: out})
}
