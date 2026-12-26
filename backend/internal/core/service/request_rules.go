package service

import (
	"encoding/json"
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// gate: what a new request has to pass before it reaches a person
// (command-and-control-779). `body` is the normalized one.
func (s *RequestService) gate(task *domain.Task, of string, req domain.CreateRequestRequest, body []byte) error {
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
	key := b.DedupeKey(req.Kind)
	if key == "" {
		return nil
	}
	open, err := s.repo.List(repository.RequestFilter{OrgIDs: []string{task.OrgID}, TaskID: task.ID,
		RequestedOf: of, Kinds: []domain.RequestKind{req.Kind}, Statuses: []domain.RequestStatus{domain.RequestOpen}})
	if err != nil {
		return err
	}
	for _, q := range open {
		var other domain.RequestBody
		_ = json.Unmarshal(q.Body, &other)
		if other.DedupeKey(q.Kind) == key {
			return &domain.RequestDuplicateError{Code: q.Code}
		}
	}
	return nil
}
