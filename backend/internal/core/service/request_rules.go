package service

import (
	"encoding/json"
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// gate: what a new request has to pass before it reaches a person
// (command-and-control-779). `body` is the normalized one.
func (s *RequestService) gate(task *domain.Task, req domain.CreateRequestRequest, body []byte) error {
	var b domain.RequestBody
	_ = json.Unmarshal(body, &b)
	// An older client keeps working as it did.
	if req.Rules < domain.RequestRules {
		return nil
	}
	if req.Context == nil || strings.TrimSpace(req.Context.Checked) == "" {
		return domain.ErrRequestNotRead
	}
	if len(req.Sources) == 0 && domain.AsksAClient(req.Kind, b, req.Surface) {
		return domain.ErrSourcesMissing
	}
	// Built and left off: it takes both `enforce` and the organization's switch.
	if strings.TrimSpace(req.Action) == "" && s.authority.Mode(task.OrgID) == domain.PolicyEnforce &&
		s.authority.repo.RequiresAction(task.OrgID) {
		return domain.ErrRequestActionMissing
	}
	return nil
}

// duplicate: another open request of the task, for the same person, going to the
// same place.
func duplicate(repo *repository.RequestRepository, q *domain.Request) error {
	var b domain.RequestBody
	_ = json.Unmarshal(q.Body, &b)
	key := b.DedupeKey(q.Kind)
	if key == "" {
		return nil
	}
	open, err := repo.List(repository.RequestFilter{OrgIDs: []string{q.OrgID}, TaskID: q.TaskID,
		RequestedOf: q.RequestedOfID, Kinds: []domain.RequestKind{q.Kind}, Statuses: []domain.RequestStatus{domain.RequestOpen}})
	if err != nil {
		return err
	}
	for _, x := range open {
		var other domain.RequestBody
		_ = json.Unmarshal(x.Body, &other)
		if x.ID != q.ID && other.DedupeKey(x.Kind) == key {
			return &domain.RequestDuplicateError{Code: x.Code}
		}
	}
	return nil
}
