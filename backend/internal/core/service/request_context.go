package service

import (
	"regexp"
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

var citedPR = regexp.MustCompile(`https://github\.com/[\w.-]+/([\w.-]+)/pull/(\d+)`)

const requestWhereRunes = 400

// requestTask is what every open request of one task shares.
type requestTask struct {
	ctx         *domain.RequestTaskContext
	deliverable domain.RequestTaskRef
	started     bool
}

// decorate adds the task's context and group to an open request. Errors leave
// the part empty: the card still opens.
func (s *RequestService) decorate(v *domain.RequestView, seen map[string]*requestTask) {
	if v.Status != domain.RequestOpen {
		return
	}
	info, ok := seen[v.Task.ID]
	if !ok {
		info = s.readTask(v.Task.ID)
		seen[v.Task.ID] = info
	}
	if info == nil {
		return
	}
	v.TaskContext = info.ctx
	d := info.deliverable
	v.Deliverable = &d
	v.Stage = domain.RequestStageRest
	if (v.Kind == domain.RequestDecide || v.Kind == domain.RequestObtain) && !info.started {
		v.Stage = domain.RequestStageStart
	}
}

func (s *RequestService) readTask(taskID string) *requestTask {
	t, err := s.tasks.FindTask(taskID)
	if err != nil {
		return nil
	}
	ctx := &domain.RequestTaskContext{Where: whereItStands(t.Handoff), WhereAt: t.HandoffAt}
	pages := map[string]bool{}
	if links, err := s.tasks.TaskLinks(t); err == nil {
		for _, l := range links {
			if l.Removed {
				continue
			}
			pages[l.PageID] = true
			title := l.Title
			if l.Heading != "" {
				title += " › " + l.Heading
			}
			link := domain.RequestContextLink{Title: title, URL: l.URL}
			if l.Rel == domain.RelSatisfies {
				ctx.Requirements = append(ctx.Requirements, link)
			} else {
				ctx.Pages = append(ctx.Pages, link)
			}
		}
	}
	comments, _ := s.tasks.Comments(t.ID)
	var cited []string
	for _, id := range linkedPageIDs(t.Description, comments) {
		if !pages[id] {
			cited = append(cited, id)
		}
	}
	if len(cited) > 0 {
		if found, err := s.tasks.LinkedDocPages(t.OrgID, cited); err == nil {
			for _, p := range found {
				ctx.Pages = append(ctx.Pages, domain.RequestContextLink{Title: p.Title, URL: p.URL})
			}
		}
	}
	if ds, err := s.tasks.Decisions(t.ID); err == nil {
		for _, d := range ds {
			if d.SupersededByID == "" {
				ctx.Decisions = append(ctx.Decisions, domain.RequestContextLink{
					Title: d.DecidedAt.Format("2006-01-02") + " · " + d.Title})
			}
		}
	}
	texts := []string{t.Handoff, t.Description}
	for _, c := range comments {
		texts = append(texts, c.Body)
	}
	ctx.PRs = s.prsOf(t.ID, texts)

	info := &requestTask{ctx: ctx}
	deliverable := t
	if t.ParentID != nil && *t.ParentID != "" {
		if p, err := s.tasks.FindTask(*t.ParentID); err == nil {
			deliverable = p
		}
	}
	info.deliverable = domain.RequestTaskRef{ID: deliverable.ID, Ref: s.taskRef(deliverable),
		Title: deliverable.Title, Link: "/tasks?task=" + deliverable.ID}
	info.started = len(ctx.PRs) > 0 || s.built(t.ID) || s.built(deliverable.ID) ||
		(deliverable.ID != t.ID && len(s.prsOf(deliverable.ID, []string{deliverable.Handoff, deliverable.Description})) > 0)
	if !info.started {
		info.started = s.repo.HasDoneSubtask(deliverable.ID)
	}
	return info
}

// built: the task has a commit linked.
func (s *RequestService) built(taskID string) bool {
	git, err := s.tasks.GitLinks(taskID)
	return err == nil && git != nil && len(git.Commits) > 0
}

// prsOf: the PRs linked to the task and, for repositories cac is not connected
// to, the ones its texts cite.
func (s *RequestService) prsOf(taskID string, texts []string) []domain.RequestContextLink {
	var out []domain.RequestContextLink
	seen := map[string]bool{}
	if git, err := s.tasks.GitLinks(taskID); err == nil && git != nil {
		for _, pr := range git.PRs {
			seen[pr.HTMLURL] = true
			title := "#" + pr.Key + " " + pr.Title
			if pr.State != "" {
				title += " · " + pr.State
			}
			out = append(out, domain.RequestContextLink{Title: title, URL: pr.HTMLURL})
		}
	}
	for _, text := range texts {
		for _, m := range citedPR.FindAllStringSubmatch(text, -1) {
			if !seen[m[0]] {
				seen[m[0]] = true
				out = append(out, domain.RequestContextLink{Title: m[1] + "#" + m[2], URL: m[0]})
			}
		}
	}
	return out
}

// whereItStands: the first paragraph of a handoff, without its markdown marks.
func whereItStands(handoff string) string {
	first, _, _ := strings.Cut(strings.TrimSpace(handoff), "\n\n")
	first = strings.NewReplacer("**", "", "`", "").Replace(first)
	return clipRunes(strings.TrimSpace(first), requestWhereRunes)
}
