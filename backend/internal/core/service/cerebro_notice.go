package service

import (
	"encoding/json"
	"errors"
	"fmt"
	"sync"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

var (
	ErrCerebroRateLimited = errors.New("cerebro-rate-limited")
	ErrCerebroOff         = errors.New("cerebro-off")
)

// cerebroRatePerMinute: notices accepted per source per minute. The sender
// coalesces to one per tenant per minute, so this only stops a runaway.
const cerebroRatePerMinute = 60

// CerebroNoticeService receives the signed notices of the knowledge base and
// leaves them in the journal of whoever follows the space of the source. It
// stores no content: the detail is read from the knowledge base by cursor.
type CerebroNoticeService struct {
	repo    *repository.CerebroRepository
	journal *EventJournal
	now     func() time.Time

	mu      sync.Mutex
	windows map[string]*rateWindow
}

type rateWindow struct {
	start time.Time
	n     int
}

func NewCerebroNoticeService(repo *repository.CerebroRepository, journal *EventJournal) *CerebroNoticeService {
	return &CerebroNoticeService{repo: repo, journal: journal, now: time.Now, windows: map[string]*rateWindow{}}
}

// SetSecret stores or rotates the secret of a source.
func (s *CerebroNoticeService) SetSecret(sourceID, secret string) error {
	if len(secret) < domain.CerebroSecretMinLen || len(secret) > domain.CerebroSecretMaxLen {
		return domain.ErrCerebroSecret
	}
	if _, err := s.repo.Source(sourceID); err != nil {
		return err
	}
	if !repository.TelemetryEncryptionEnabled() {
		return ErrCerebroOff
	}
	sealed, err := repository.EncryptTelemetry([]byte(secret))
	if err != nil {
		return err
	}
	return s.repo.SaveSecret(sourceID, sealed, s.now().UTC(), domain.CerebroPrevSecretGrace)
}

// HandleNotice checks and records one notice. Everything that is not a valid
// signed notice from that source writes nothing.
func (s *CerebroNoticeService) HandleNotice(sourceID, timestamp, signature string, body []byte) error {
	if len(body) > domain.CerebroNoticeMaxBody {
		return domain.ErrCerebroBody
	}
	src, err := s.repo.Source(sourceID)
	if err != nil {
		return err
	}
	hook, err := s.repo.Hook(sourceID)
	if err != nil {
		return err
	}
	now := s.now().UTC()
	if err := domain.CheckCerebroTimestamp(timestamp, now); err != nil {
		return err
	}
	current, err := repository.DecryptTelemetry(hook.Secret)
	if err != nil {
		return err
	}
	ok := domain.VerifyCerebroSignature(string(current), timestamp, body, signature)
	if ok && hook.PrevSecret != nil {
		if err := s.repo.ClearPrevious(sourceID); err != nil {
			return err
		}
	}
	if !ok && hook.PrevSecret != nil && hook.PrevUntil != nil && now.Before(*hook.PrevUntil) {
		if prev, err := repository.DecryptTelemetry(hook.PrevSecret); err == nil {
			ok = domain.VerifyCerebroSignature(string(prev), timestamp, body, signature)
		}
	}
	if !ok {
		return domain.ErrCerebroSignature
	}
	if !s.allow(sourceID, now) {
		return ErrCerebroRateLimited
	}
	var n domain.CerebroNotice
	if err := json.Unmarshal(body, &n); err != nil {
		return domain.ErrCerebroBody
	}
	if err := n.Validate(src.Ref); err != nil {
		return err
	}
	return s.publish(src, n)
}

func (s *CerebroNoticeService) allow(sourceID string, now time.Time) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	w := s.windows[sourceID]
	if w == nil || now.Sub(w.start) >= time.Minute {
		w = &rateWindow{start: now}
		s.windows[sourceID] = w
	}
	w.n++
	return w.n <= cerebroRatePerMinute
}

// publish writes one cerebro:changed per follower and one
// cerebro:spec-approved per approved spec and follower. Keys make a repeated
// notice write nothing.
func (s *CerebroNoticeService) publish(src *domain.SpaceSource, n domain.CerebroNotice) error {
	if s.journal == nil {
		return nil
	}
	followers, err := s.repo.Followers(src.OrgID, src.SpaceID)
	if err != nil {
		return err
	}
	changed := len(n.Counts) > 0
	for _, u := range followers {
		if changed {
			_, _, err := s.journal.Append(domain.UserEventInput{UserID: u, OrgID: src.OrgID, Type: domain.UserEventCerebroChanged,
				Key: fmt.Sprintf("cerebro:%s:%d", src.ID, n.ToCursor),
				Data: map[string]any{"sourceId": src.ID, "spaceId": src.SpaceID, "tenant": n.Tenant,
					"fromCursor": n.FromCursor, "toCursor": n.ToCursor, "counts": n.Counts}})
			if err != nil {
				return err
			}
		}
		for _, sp := range n.SpecsApproved {
			_, _, err := s.journal.Append(domain.UserEventInput{UserID: u, OrgID: src.OrgID, Type: domain.UserEventCerebroSpecApproved,
				Key: fmt.Sprintf("cerebro:%s:spec:%s:%d", src.ID, sp.ID, sp.Version),
				Data: map[string]any{"sourceId": src.ID, "spaceId": src.SpaceID, "tenant": n.Tenant,
					"specId": sp.ID, "version": sp.Version}})
			if err != nil {
				return err
			}
		}
	}
	return nil
}

// Source: the knowledge-base source with that id.
func (s *CerebroNoticeService) Source(id string) (*domain.SpaceSource, error) {
	return s.repo.Source(id)
}
