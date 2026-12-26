package service

import (
	"errors"
	"fmt"
	"strings"

	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// «Preguntar» (command-and-control-779) is a message to the person's «Mi PC»
// aimed at the session that made the request. It goes by its own route, so
// nothing said here can count as an answer.

// ErrNoLinkedPC: there is nowhere to send the question.
var ErrNoLinkedPC = errors.New("no-linked-pc")

const questionHandoffRunes = 1500

// Ask sends the person's question about an open request.
func (s *RequestService) Ask(pcs *LinkedPCService, q *domain.Request, userID, text string) (*domain.RequestView, error) {
	if q.RequestedOfID != userID {
		return nil, ErrRequestNotYours
	}
	if q.Status != domain.RequestOpen {
		return nil, repository.ErrRequestNotOpen
	}
	text = strings.TrimSpace(text)
	if text == "" {
		return nil, ErrPCEmpty
	}
	pcID, err := pcs.pcFor(userID, q.CreatorSession)
	if err != nil {
		return nil, err
	}
	ref, handoff := "", ""
	if t, err := s.tasks.FindTask(q.TaskID); err == nil {
		ref, handoff = s.taskRef(t), clipRunes(strings.TrimSpace(t.Handoff), questionHandoffRunes)
	}
	body := fmt.Sprintf("Question about request %s (%s): «%s»\n\nThis is a question, not an answer: it approves nothing. "+
		"Read it with get_request %s and reply to this message. If your proposal changes, use update_request.\n\n"+
		"Request: %s", q.Code, ref, text, q.Code, q.Summary)
	if handoff != "" {
		body += "\n\nTask handoff: " + handoff
	}
	m := &domain.PCMessage{ID: uuid.NewString(), PCID: pcID, UserID: userID, Body: body, Question: text,
		RequestID: q.ID, RequestOrgID: q.OrgID, TargetSessionID: q.CreatorSession, CreatedAt: s.now()}
	if err := pcs.deliver(m); err != nil {
		return nil, err
	}
	s.announce(domain.RequestUpdatedEvent, q)
	v := s.View(q, userID, false)
	return &v, nil
}

// pcFor: the computer where the asking session is listening, else the one used
// last.
func (s *LinkedPCService) pcFor(userID, session string) (string, error) {
	pcs, err := s.repo.ListByUser(userID)
	if err != nil {
		return "", err
	}
	if len(pcs) == 0 {
		return "", ErrNoLinkedPC
	}
	live := ""
	for _, pc := range pcs {
		sessions, err := s.repo.LiveSessions(pc.ID, s.now().Add(-domain.PCSessionLive))
		if err != nil {
			return "", err
		}
		for _, x := range sessions {
			if session != "" && x.SessionID == session {
				return pc.ID, nil
			}
			if live == "" {
				live = pc.ID
			}
		}
	}
	if live != "" {
		return live, nil
	}
	return pcs[0].ID, nil
}

// deliver stores a message for a computer and hands it to a session.
func (s *LinkedPCService) deliver(m *domain.PCMessage) error {
	err := s.repo.Locked(m.PCID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		if err := tx.Create(m); err != nil {
			return err
		}
		_, err := s.dispatch(tx, pc)
		return err
	})
	if err == nil {
		s.announce(m.UserID, m.PCID)
	}
	return err
}

// announceQuestion tells the card that its question moved.
func (s *LinkedPCService) announceQuestion(m *domain.PCMessage) {
	if s.hub == nil || m.RequestID == "" {
		return
	}
	s.hub.Publish(events.Event{Type: domain.RequestUpdatedEvent, OrgID: m.RequestOrgID, Data: map[string]string{
		"id": m.RequestID, "status": string(domain.RequestOpen),
	}})
}

// questions reads a request's thread.
func (s *RequestService) questions(q *domain.Request) []domain.RequestQuestion {
	msgs, replies, live, err := s.repo.Questions(q.ID, s.now().Add(-domain.PCSessionLive))
	if err != nil || len(msgs) == 0 {
		return nil
	}
	out := make([]domain.RequestQuestion, 0, len(msgs))
	for _, m := range msgs {
		x := domain.RequestQuestion{ID: m.ID, Text: m.Question, AskedAt: m.CreatedAt,
			State: pcView(m, live).State, SessionName: m.SessionName,
			ByCreator: m.SessionID != "" && m.SessionID == q.CreatorSession}
		for _, r := range replies {
			if r.ReplyToID == m.ID {
				x.Reply = &domain.RequestReply{Text: r.Body, SessionName: r.SessionName, At: r.CreatedAt}
			}
		}
		out = append(out, x)
	}
	return out
}
