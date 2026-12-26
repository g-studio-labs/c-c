package service

import (
	"encoding/json"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// Automatic withdrawal (command-and-control-779) happens only on facts: the
// task was finished after the request was made, or the same message is already
// published. Anything less is a doubt mark and the person decides.

func finishedSince(t *domain.Task, q *domain.Request) bool {
	return (t.Status == domain.ReportResolved || t.Status == domain.ReportClosed) &&
		t.ResolvedAt != nil && t.ResolvedAt.After(q.CreatedAt)
}

// protected: money, production, access and client messages. A finished task
// does not say they are no longer needed.
func protected(q *domain.Request) bool {
	return q.ActionClass != nil && *q.ActionClass == 4 || domain.IsOutward(q.Surface)
}

// retirement is the fact that retires an open request, or "".
func (s *RequestService) retirement(q *domain.Request, published map[string]bool) string {
	if q.KeepOpen {
		return ""
	}
	switch q.Kind {
	case domain.RequestApproveMessage:
		if published[messageKey(q)] {
			return domain.WithdrawAlreadyPublished
		}
	// A test is asked for after the work is finished, so it is never retired.
	case domain.RequestDecide, domain.RequestRun, domain.RequestObtain:
		if protected(q) {
			return ""
		}
		if t, err := s.tasks.FindTask(q.TaskID); err == nil && finishedSince(t, q) {
			return domain.WithdrawTaskDone
		}
	}
	return ""
}

func messageKey(q *domain.Request) string {
	var b domain.RequestBody
	_ = json.Unmarshal(q.Body, &b)
	if b.Draft == "" || b.Destination == "" && b.DestinationURL == "" {
		return ""
	}
	return q.OrgID + "\x00" + b.DestinationURL + "\x00" + b.Destination + "\x00" + b.Draft
}

// sweep withdraws what the facts retire, before the inbox is read. A failure
// leaves the request open.
func (s *RequestService) sweep(orgIDs []string) {
	open, published, err := s.repo.RetireCandidates(orgIDs)
	if err != nil {
		return
	}
	sent := map[string]bool{}
	for i := range published {
		if k := messageKey(&published[i]); k != "" {
			sent[k] = true
		}
	}
	for i := range open {
		q := &open[i]
		reason := s.retirement(q, sent)
		if reason == "" {
			continue
		}
		if s.repo.Settle(q.ID, map[string]any{"status": domain.RequestWithdrawn, "withdrawn_at": s.now(),
			"withdraw_reason": reason, "withdraw_note": ""}) != nil {
			continue
		}
		if fresh, err := s.repo.Find(q.ID); err == nil {
			s.announce(domain.RequestWithdrawnEvent, fresh)
		}
	}
}

// doubt marks an open request whose task finished but that nothing retires.
func (s *RequestService) doubt(q *domain.Request) string {
	if q.Status != domain.RequestOpen || q.Kind == domain.RequestTest || q.KeepOpen {
		return ""
	}
	if t, err := s.tasks.FindTask(q.TaskID); err == nil && finishedSince(t, q) {
		return domain.DoubtTaskDone
	}
	return ""
}

// Reopen brings back what the server withdrew; it is not retired again.
func (s *RequestService) Reopen(q *domain.Request, userID string) (*domain.RequestView, error) {
	if q.RequestedOfID != userID {
		return nil, ErrRequestNotYours
	}
	if err := s.repo.Reopen(q.ID); err != nil {
		return nil, err
	}
	fresh, err := s.repo.Find(q.ID)
	if err != nil {
		return nil, err
	}
	s.announce(domain.RequestUpdatedEvent, fresh)
	v := s.View(fresh, userID, false)
	return &v, nil
}
