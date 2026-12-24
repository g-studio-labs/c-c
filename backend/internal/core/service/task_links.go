package service

import (
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// SetLink links a task to a page or section and returns the link as the task
// detail shows it.
func (s *TaskService) SetLink(t *domain.Task, req domain.SetTaskLinkRequest) (*domain.TaskDocLink, error) {
	id, err := s.repo.SetTaskLink(t, req)
	if err != nil {
		return nil, err
	}
	return s.link(t, id)
}

func (s *TaskService) DeleteLink(t *domain.Task, linkID string) error {
	return s.repo.DeleteTaskLink(t, linkID)
}

func (s *TaskService) ReviewLink(t *domain.Task, linkID, userID string) (*domain.TaskDocLink, error) {
	if err := s.repo.ReviewTaskLink(t, linkID, userID); err != nil {
		return nil, err
	}
	return s.link(t, linkID)
}

func (s *TaskService) link(t *domain.Task, id string) (*domain.TaskDocLink, error) {
	links, err := s.repo.TaskLinks(t)
	if err != nil {
		return nil, err
	}
	for i := range links {
		if links[i].ID == id {
			return &links[i], nil
		}
	}
	return nil, nil
}

// Coverage: which tasks point at a page (or, with pageID empty, a home tab).
func (s *DocService) Coverage(kind domain.DocOwnerKind, ownerID, pageID string, tab domain.DocTabKey) (*domain.DocCoverage, error) {
	doc, err := s.repo.Find(kind, ownerID)
	if err != nil {
		return nil, err
	}
	if doc == nil {
		return nil, repository.ErrTaskLinkTarget
	}
	return s.repo.Coverage(doc.OrgID, doc.ID, pageID, tab)
}
