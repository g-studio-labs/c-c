package service

import (
	"encoding/json"
	"fmt"

	"github.com/guz-studio/cac/backend/internal/core/domain"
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
	body, err := json.Marshal(domain.RequestBody{
		Question: fmt.Sprintf("Pull request #%d of “%s” was merged by @%s, the same person who launched the agent that wrote it. Should someone else review it?",
			number, item.Title, login),
		Options: []domain.RequestOption{
			{Label: "Someone else reviews it", Recommended: true,
				Consequence: "Someone who did not launch the agent reviews the merged pull request, and it is reverted if it fails."},
			{Label: "Leave it", Consequence: "The piece stays marked as merged by whoever launched it, and it is counted."},
		},
	})
	if err != nil {
		return err
	}
	q := &domain.Request{
		OrgID: item.OrgID, TaskID: item.ID, Kind: domain.RequestDecide, Version: 1,
		Summary:       fmt.Sprintf("Pull request #%d was merged by whoever launched the agent: %s", number, url),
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
