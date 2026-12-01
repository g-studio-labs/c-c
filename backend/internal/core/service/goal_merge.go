package service

import (
	"encoding/json"
	"strconv"
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/i18n"
)

// WithRequests: dónde dejar el aviso al dueño de una meta cuando fusiona quien
// lanzó al agente (command-and-control-606, fase 3). Sin él se marca y no se
// avisa.
func (s *GitHubService) WithRequests(requests *RequestService) *GitHubService {
	s.requests = requests
	return s
}

// markedPiece: una pieza que esta PR fusionada marcó, con quien la reclamó
// y la fusionó.
type markedPiece struct {
	item   *domain.Item
	merger string
}

// launcherMerged: una PR de una pieza la fusionó la misma persona que reclamó
// la pieza. GitHub ya fusionó, así que no se bloquea nada (decisión
// 84ba1cb1): se marca la pieza. Devuelve si esta llamada la marcó, que es lo
// que hace que el aviso salga una sola vez por pieza, aunque GitHub entregue
// el evento dos veces o la pieza tenga dos PR. El pedido al dueño no sale
// aquí sino una vez por PR (`askLauncherMerged`): una PR de meta nombra
// muchas piezas y no son un pedido cada una (command-and-control-621).
//
// Quién fusionó se reconoce por el `github_login` del perfil, dentro de la
// organización de la pieza; un login que no es de nadie (o de dos) no marca.
func (s *GitHubService) launcherMerged(item *domain.Item, pr ghPR) (markedPiece, bool) {
	login := pr.mergedBy()
	if item.GoalID == nil || item.LastClaimUserID == nil || login == "" {
		return markedPiece{}, false
	}
	merger, ok, err := s.repo.MemberByGitHubLogin(item.OrgID, login)
	if err != nil || !ok || merger != *item.LastClaimUserID {
		return markedPiece{}, false
	}
	marked, err := s.repo.MarkMergedByLauncher(item.ID)
	if err != nil || !marked {
		return markedPiece{}, false
	}
	return markedPiece{item: item, merger: merger}, true
}

// askLauncherMerged deja un pedido por PR y por meta (el dueño es el de la
// meta), con todas las piezas que esa PR marcó.
func (s *GitHubService) askLauncherMerged(marked []markedPiece, number int, pr ghPR) {
	if s.requests == nil {
		return
	}
	byGoal := map[string][]markedPiece{}
	var goals []string
	for _, m := range marked {
		g := *m.item.GoalID
		if _, ok := byGoal[g]; !ok {
			goals = append(goals, g)
		}
		byGoal[g] = append(byGoal[g], m)
	}
	for _, g := range goals {
		_ = s.requests.launcherMerged(byGoal[g], number, safeURL(pr.HTMLURL), pr.mergedBy())
	}
}

// launcherMerged deja el pedido `decide` al dueño de la meta. Lo escribe el
// servidor, no un agente, así que no pasa por el mapa de autoridad: lo pide
// quien fusionó, que es de quien se trata.
func (s *RequestService) launcherMerged(pieces []markedPiece, number int, url, login string) error {
	item, mergerID := pieces[0].item, pieces[0].merger
	owner, err := s.tasks.GoalOwner(*item.GoalID)
	if err != nil || owner == "" {
		return err
	}
	// Lo escribe el servidor y lo lee el dueño: en su idioma, no en el de
	// quien fusionó ni en el del servidor.
	l := i18n.Resolve(s.tasks.UserLocale(owner))
	open, shut := "“", "”"
	if l == i18n.ES {
		open, shut = "«", "»"
	}
	quoted := make([]string, len(pieces))
	for i, p := range pieces {
		quoted[i] = open + p.item.Title + shut
	}
	args := map[string]string{"number": strconv.Itoa(number), "pieces": strings.Join(quoted, ", "), "login": login, "url": url}
	t := func(key string) string { return i18n.T(l, "request.launcherMerged."+key, args) }
	body, err := json.Marshal(domain.RequestBody{
		Question: t("question"),
		Options: []domain.RequestOption{
			{Label: t("review"), Recommended: true, Consequence: t("reviewConsequence")},
			{Label: t("leave"), Consequence: t("leaveConsequence")},
		},
	})
	if err != nil {
		return err
	}
	q := &domain.Request{
		OrgID: item.OrgID, TaskID: item.ID, Kind: domain.RequestDecide, Version: 1,
		Summary:       t("summary"),
		Body:          body,
		RequestedOfID: owner, RequestedByID: mergerID, Via: domain.ViaApp, Status: domain.RequestOpen,
	}
	if err := s.repo.Create(q); err != nil {
		return err
	}
	s.announce(domain.RequestCreatedEvent, q)
	s.notify(q, item, mergerID, domain.ViaApp)
	return nil
}
