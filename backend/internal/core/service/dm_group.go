package service

import (
	"errors"
	"sort"
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// ErrGroupNameEmpty: only spaces.
var ErrGroupNameEmpty = errors.New("a group needs a name")

// Private groups. Who may read and from when is domain.DMConversation.Since,
// the same answer as in a pair; here is only what changes the group itself.

func (s *DMService) CreateGroup(userID string, req domain.CreateDMGroupRequest) (*domain.DMGroupInfo, error) {
	name := strings.TrimSpace(req.Name)
	if name == "" {
		return nil, ErrGroupNameEmpty
	}
	id, line, err := s.repo.CreateGroup(req.OrgID, name, userID, req.UserIDs)
	if err != nil {
		return nil, err
	}
	return s.changed(id, userID, line)
}

func (s *DMService) RenameGroup(conversationID, userID, name string) (*domain.DMGroupInfo, error) {
	name = strings.TrimSpace(name)
	if name == "" {
		// Not said to somebody outside: to them there is no group to name.
		if _, err := s.mine(conversationID, userID); err != nil {
			return nil, err
		}
		return nil, ErrGroupNameEmpty
	}
	line, err := s.repo.RenameGroup(conversationID, userID, name)
	if err != nil {
		return nil, err
	}
	return s.changed(conversationID, userID, line)
}

func (s *DMService) AddGroupMembers(conversationID, userID string, userIDs []string) (*domain.DMGroupInfo, error) {
	line, err := s.repo.AddGroupMembers(conversationID, userID, userIDs)
	if err != nil {
		return nil, err
	}
	return s.changed(conversationID, userID, line)
}

func (s *DMService) RemoveGroupMember(conversationID, userID, targetID string) (*domain.DMGroupInfo, error) {
	line, err := s.repo.RemoveGroupMember(conversationID, userID, targetID)
	if err != nil {
		return nil, err
	}
	s.announceRemoved(conversationID, targetID)
	if targetID == userID {
		s.announceChange(conversationID, userID, line)
		return nil, nil
	}
	return s.changed(conversationID, userID, line)
}

func (s *DMService) LeaveGroup(conversationID, userID string) error {
	_, err := s.RemoveGroupMember(conversationID, userID, userID)
	return err
}

// Group: the people of a group, for one of them.
func (s *DMService) Group(conversationID, userID string) (*domain.DMGroupInfo, error) {
	c, err := s.mine(conversationID, userID)
	if err != nil {
		return nil, err
	}
	if c.Kind != domain.DMKindGroup {
		return nil, repository.ErrNotAGroup
	}
	members, err := s.repo.GroupMembers(c)
	if err != nil {
		return nil, err
	}
	return &domain.DMGroupInfo{
		ConversationID: c.ID, OrgID: c.OrgID, Kind: c.Kind, Name: c.Name, CreatedAt: c.CreatedAt, Members: members,
	}, nil
}

func (s *DMService) changed(conversationID, userID string, line *domain.DMMessage) (*domain.DMGroupInfo, error) {
	s.announceChange(conversationID, userID, line)
	return s.Group(conversationID, userID)
}

// AnnounceLeft tells what happened in each group somebody was taken out of by
// leaving the organization. `lines` are the ones those groups keep.
func (s *DMService) AnnounceLeft(userID string, lines []*domain.DMMessage) {
	for _, line := range lines {
		s.announceRemoved(line.ConversationID, userID)
		s.announceChange(line.ConversationID, userID, line)
	}
}

// announceRemoved tells somebody, in all their open apps, that a group is no
// longer theirs. Also when it was them who left. Which one and nothing else:
// they can no longer read its name.
func (s *DMService) announceRemoved(conversationID, userID string) {
	if s.hub == nil {
		return
	}
	s.hub.Publish(events.Event{
		Type: "dm-group:removed", UserID: userID,
		Data: map[string]any{"conversationId": conversationID},
	})
}

// announceChange tells the members who are left that the group is another one.
// No row in the bell: nobody wrote to them.
func (s *DMService) announceChange(conversationID, actorID string, line *domain.DMMessage) {
	if s.hub == nil || line == nil || line.Event == nil {
		return
	}
	c, err := s.repo.FindConversation(conversationID)
	if err != nil {
		return
	}
	for _, to := range c.Others(actorID) {
		s.hub.Publish(events.Event{
			Type: eventType(c, "changed"), UserID: to,
			Data: map[string]any{
				"conversationId": c.ID, "messageId": line.ID, "actorId": actorID,
				"action": line.Event.Action, "groupName": c.Name,
			},
		})
	}
}

// ConversationsWithGroups is Conversations plus the private groups, for a
// client that says it knows them. The newest first, whatever it is.
func (s *DMService) ConversationsWithGroups(userID string, orgIDs []string) ([]domain.DMSummary, error) {
	out, err := s.repo.Conversations(userID, orgIDs)
	if err != nil {
		return nil, err
	}
	groups, err := s.repo.Groups(userID, orgIDs)
	if err != nil {
		return nil, err
	}
	out = append(out, groups...)
	sort.SliceStable(out, func(i, j int) bool {
		a, b := out[i].LastMessageAt, out[j].LastMessageAt
		return a != nil && (b == nil || a.After(*b))
	})
	return out, nil
}
