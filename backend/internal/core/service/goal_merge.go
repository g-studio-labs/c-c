package service

import (
	"encoding/json"
	"strconv"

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

// launcherMerged: una PR de una pieza la fusionó la misma persona que reclamó
// la pieza. GitHub ya fusionó, así que no se bloquea nada (decisión
// 84ba1cb1): se marca la pieza y se le pregunta al dueño de la meta en «Por
// atender». Una sola vez por pieza, aunque GitHub entregue el evento dos
// veces o la pieza tenga dos PR.
//
// Quién fusionó se reconoce por el `github_login` del perfil, dentro de la
// organización de la pieza; un login que no es de nadie (o de dos) no marca.
func (s *GitHubService) launcherMerged(item *domain.Item, number int, pr ghPR) {
	login := pr.mergedBy()
	if item.GoalID == nil || item.LastClaimUserID == nil || login == "" {
		return
	}
	merger, ok, err := s.repo.MemberByGitHubLogin(item.OrgID, login)
	if err != nil || !ok || merger != *item.LastClaimUserID {
		return
	}
	marked, err := s.repo.MarkMergedByLauncher(item.ID)
	if err != nil || !marked || s.requests == nil {
		return
	}
	_ = s.requests.launcherMerged(item, merger, number, safeURL(pr.HTMLURL), login)
}

// launcherMerged deja el pedido `decide` al dueño de la meta. Lo escribe el
// servidor, no un agente, así que no pasa por el mapa de autoridad: lo pide
// quien fusionó, que es de quien se trata.
func (s *RequestService) launcherMerged(item *domain.Item, mergerID string, number int, url, login string) error {
	owner, err := s.tasks.GoalOwner(*item.GoalID)
	if err != nil || owner == "" {
		return err
	}
	// Lo escribe el servidor y lo lee el dueño: en su idioma, no en el de
	// quien fusionó ni en el del servidor.
	l := i18n.Resolve(s.tasks.UserLocale(owner))
	args := map[string]string{"number": strconv.Itoa(number), "piece": item.Title, "login": login, "url": url}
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
