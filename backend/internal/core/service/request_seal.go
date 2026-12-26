package service

import (
	"encoding/json"
	"slices"
	"strings"
	"time"
	"unicode"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func storedSources(raw []byte) []domain.RequestSource {
	var out []domain.RequestSource
	_ = json.Unmarshal(raw, &out)
	return out
}

// seal computes the request's «Source-checked» as of now; nil when nobody gave
// sources.
func (s *RequestService) seal(q *domain.Request) *domain.RequestSeal {
	sources := storedSources(q.Sources)
	if len(sources) == 0 {
		return nil
	}
	out := &domain.RequestSeal{State: domain.SealPending, Sources: sources}
	var check domain.SourceCheck
	if len(q.SourceCheck) == 0 || json.Unmarshal(q.SourceCheck, &check) != nil {
		return out
	}
	var body domain.RequestBody
	_ = json.Unmarshal(q.Body, &body)
	// A check of another text is no check at all.
	if check.TextHash != domain.SealHash(q.Kind, body, sources) {
		return out
	}
	out.Check = &check
	switch {
	case check.Verdict != domain.SourcesPass:
		out.State = domain.SealFailed
	default:
		out.State = domain.SealChecked
		change := check.Change
		if change == nil {
			change = s.changedSince(q.OrgID, body, sources, check.At, outgoing(q, body))
		}
		if change != nil {
			out.State, out.Change = domain.SealStale, change
		}
	}
	return out
}

func requestThreads(body domain.RequestBody, sources []domain.RequestSource) []int64 {
	var out []int64
	urls := []string{body.DestinationURL}
	for _, x := range sources {
		urls = append(urls, x.URL)
	}
	for _, u := range urls {
		if _, _, rec, err := domain.ParseBasecampRecordingURL(u); err == nil && !slices.Contains(out, rec) {
			out = append(out, rec)
		}
	}
	return out
}

// changedSince: the first thing that changed after the check among what cac
// receives: comments of linked Basecamp threads and pages of cac. The hub and
// the cerebro send nothing.
func (s *RequestService) changedSince(orgID string, body domain.RequestBody, sources []domain.RequestSource, at time.Time, own string) *domain.RequestChange {
	for _, t := range s.repo.TouchedThreads(orgID, requestThreads(body, sources), at) {
		if isOwnText(t.LastTouchedExcerpt, own) {
			continue
		}
		return &domain.RequestChange{Kind: "comment", Who: t.LastTouchedName, Title: t.Title, URL: t.AppURL,
			Excerpt: t.LastTouchedExcerpt, At: *t.LastTouchedAt}
	}
	var pages []string
	for _, x := range sources {
		if _, after, ok := strings.Cut(x.URL, "page="); ok {
			id, _, _ := strings.Cut(after, "&")
			pages = append(pages, id)
		}
	}
	for _, p := range s.repo.PagesUpdatedSince(orgID, pages, at) {
		return &domain.RequestChange{Kind: "page", Title: p.Title, At: p.UpdatedAt}
	}
	return nil
}

// CheckSources records another session's verdict on the sources.
func (s *RequestService) CheckSources(q *domain.Request, callerID string, req domain.SourceCheckRequest) (*domain.RequestView, error) {
	verdict := strings.ToUpper(strings.TrimSpace(req.Verdict))
	session := strings.TrimSpace(req.Session)
	sources := storedSources(q.Sources)
	switch {
	case verdict != domain.SourcesPass && verdict != domain.SourcesFail, strings.TrimSpace(req.What) == "", session == "":
		return nil, domain.ErrSourceInvalid
	case len(sources) == 0:
		return nil, domain.ErrSourcesMissing
	case session == q.CreatorSession || slices.Contains(textSessions(q), session):
		return nil, domain.ErrSourceCheckOwn
	case q.Status == domain.RequestWithdrawn || q.PublishedURL != "":
		return nil, repository.ErrRequestNotOpen
	}
	var body domain.RequestBody
	_ = json.Unmarshal(q.Body, &body)
	raw, _ := json.Marshal(domain.SourceCheck{Verdict: verdict, What: strings.TrimSpace(req.What), Session: session,
		ByID: callerID, At: s.now(), TextHash: domain.SealHash(q.Kind, body, sources)})
	if err := s.repo.SetSourceCheck(q.ID, raw); err != nil {
		return nil, err
	}
	fresh, err := s.repo.Find(q.ID)
	if err != nil {
		return nil, err
	}
	s.announce(domain.RequestUpdatedEvent, fresh)
	v := s.View(fresh, callerID, false)
	return &v, nil
}

// ThreadChanged tells the session that drafted a checked message that its
// thread moved. Never fails: it runs inside a webhook.
func (s *RequestService) ThreadChanged(orgID string, recordingID int64) {
	rows, err := s.repo.CheckedUnpublished(orgID)
	if err != nil {
		return
	}
	for i := range rows {
		q := &rows[i]
		var body domain.RequestBody
		_ = json.Unmarshal(q.Body, &body)
		if !slices.Contains(requestThreads(body, storedSources(q.Sources)), recordingID) {
			continue
		}
		seal := s.seal(q)
		if seal == nil || seal.State != domain.SealStale {
			continue
		}
		var check domain.SourceCheck
		if json.Unmarshal(q.SourceCheck, &check) == nil && check.Change == nil {
			check.Change = seal.Change
			if raw, err := json.Marshal(check); err == nil && s.repo.SetSourceCheck(q.ID, raw) != nil {
				continue
			}
		}
		s.announce(domain.RequestUpdatedEvent, q)
		if journalOut != nil && q.RequestedByID != "" {
			_, _, _ = journalOut.Append(domain.UserEventInput{
				UserID: q.RequestedByID, OrgID: q.OrgID, Type: domain.RequestSealStaleEvent,
				Key: domain.RequestSealStaleEvent + ":" + q.ID + ":" + seal.Change.At.UTC().Format(time.RFC3339), Mine: true,
				Data: map[string]any{"code": q.Code, "session": q.CreatorSession},
			})
		}
	}
}

// outgoing: the approved text, once there is one.
func outgoing(q *domain.Request, body domain.RequestBody) string {
	var a domain.RequestAnswer
	if json.Unmarshal(q.Answer, &a) != nil || a.Approved == nil || !*a.Approved {
		return ""
	}
	if a.FinalText != "" {
		return a.FinalText
	}
	return body.Draft
}

// isOwnText: the thread's last comment is this message, published. The excerpt
// is plain text and cut, so only letters and digits are compared, as a prefix.
func isOwnText(excerpt, own string) bool {
	plain := func(s string) string {
		return strings.Map(func(r rune) rune {
			if unicode.IsLetter(r) || unicode.IsDigit(r) {
				return unicode.ToLower(r)
			}
			return -1
		}, s)
	}
	e, o := plain(excerpt), plain(own)
	return e != "" && strings.HasPrefix(o, e) && (len(e) >= 40 || e == o)
}

func textSessions(q *domain.Request) []string {
	var out []string
	_ = json.Unmarshal(q.TextSessions, &out)
	return out
}
