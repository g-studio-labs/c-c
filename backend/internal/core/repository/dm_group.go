package repository

import (
	"errors"
	"time"

	"github.com/google/uuid"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

var (
	// ErrNotAGroup: a pair has no name and nobody can be added to it.
	ErrNotAGroup = errors.New("this conversation is not a group")
	// ErrNotGroupOwner: only one member may remove the others.
	ErrNotGroupOwner = errors.New("only the owner of the group can remove somebody else")
	// ErrGroupMemberNotFound: the person to remove is not in the group.
	ErrGroupMemberNotFound = errors.New("that person is not in the group")
	// ErrGroupNeedsPeople: a group of one.
	ErrGroupNeedsPeople = errors.New("a group needs at least one other person")
)

// groupMembershipJoin is the same rule as DMConversation.Since for the queries
// that read many groups at once: a row in the group AND the organization today.
// `gm.joined_at` is from when.
const groupMembershipJoin = `JOIN dm_members gm ON gm.conversation_id = c.id AND gm.user_id = ?
	JOIN org_memberships gom ON gom.org_id = c.org_id AND gom.user_id = gm.user_id`

// liveGroupMembers: who is in the group and still in the organization, oldest
// first. People who joined in the same call share the date; the creator, who
// added themself, goes before the people they added.
func liveGroupMembers(db *gorm.DB, c *domain.DMConversation) ([]domain.DMMember, error) {
	out := []domain.DMMember{}
	err := db.Raw(`
		SELECT m.* FROM dm_members m
		JOIN org_memberships o ON o.org_id = ? AND o.user_id = m.user_id
		WHERE m.conversation_id = ?
		ORDER BY m.joined_at, (m.added_by_id = m.user_id) DESC, m.user_id`, c.OrgID, c.ID).Scan(&out).Error
	return out, err
}

// Groups lists somebody's private groups with their unread counts. Everything
// is counted from when they joined.
func (r *DMRepository) Groups(userID string, orgIDs []string) ([]domain.DMSummary, error) {
	out := []domain.DMSummary{}
	if userID == "" || len(orgIDs) == 0 {
		return out, nil
	}
	err := r.db.Raw(`
		SELECT c.id AS conversation_id, c.org_id, c.kind, c.name,
		       (SELECT COUNT(*) FROM dm_members o
		          JOIN org_memberships oo ON oo.org_id = c.org_id AND oo.user_id = o.user_id
		         WHERE o.conversation_id = c.id) AS member_count,
		       (SELECT COUNT(*) FROM dm_messages m
		         WHERE m.conversation_id = c.id AND m.deleted_at IS NULL
		           AND m.created_at >= gm.joined_at
		           AND m.kind <> '`+domain.DMLineSystem+`' AND m.author_user_id <> gm.user_id
		           AND (r.last_read_at IS NULL OR m.created_at > r.last_read_at)) AS unread,
		       (SELECT MAX(m.created_at) FROM dm_messages m
		         WHERE m.conversation_id = c.id AND m.deleted_at IS NULL
		           AND m.created_at >= gm.joined_at) AS last_message_at,
		       l.body AS last_body, l.author_user_id AS last_author_id,
		       COALESCE((SELECT `+nombreVisible+` FROM users WHERE id = l.author_user_id), '') AS last_author_name
		FROM dm_conversations c
		`+groupMembershipJoin+`
		LEFT JOIN dm_reads r ON r.conversation_id = c.id AND r.user_id = gm.user_id
		LEFT JOIN LATERAL (
			SELECT LEFT(m.body, 200) AS body, m.author_user_id FROM dm_messages m
			 WHERE m.conversation_id = c.id AND m.deleted_at IS NULL
			   AND m.created_at >= gm.joined_at AND m.kind <> '`+domain.DMLineSystem+`'
			 ORDER BY m.created_at DESC LIMIT 1) l ON true
		WHERE c.kind = '`+domain.DMKindGroup+`' AND c.org_id IN ?
		ORDER BY last_message_at DESC NULLS LAST`, userID, orgIDs).Scan(&out).Error
	return out, err
}

// GroupMembers: the people of a group with their names, for the screen.
func (r *DMRepository) GroupMembers(c *domain.DMConversation) ([]domain.DMGroupMember, error) {
	type person struct {
		ID, Username, Name string
		LastReadAt         *time.Time
	}
	ids := make([]string, len(c.Members))
	for i, m := range c.Members {
		ids[i] = m.UserID
	}
	var people []person
	if err := r.db.Raw(`
		SELECT u.id, u.username, (SELECT `+nombreVisible+` FROM users WHERE id = u.id) AS name, r.last_read_at
		FROM users u LEFT JOIN dm_reads r ON r.user_id = u.id AND r.conversation_id = ?
		WHERE u.id IN ?`, c.ID, ids).Scan(&people).Error; err != nil {
		return nil, err
	}
	byID := map[string]person{}
	for _, p := range people {
		byID[p.ID] = p
	}
	out := make([]domain.DMGroupMember, len(c.Members))
	for i, m := range c.Members {
		p := byID[m.UserID]
		out[i] = domain.DMGroupMember{
			UserID: m.UserID, Username: p.Username, Name: p.Name, AddedByID: m.AddedByID,
			JoinedAt: m.JoinedAt, Owner: m.UserID == c.OwnerID(), LastReadAt: p.LastReadAt,
		}
	}
	return out, nil
}

// CreateGroup opens a group with its creator and the people named. Everybody
// has to be in the organization, the creator too.
func (r *DMRepository) CreateGroup(orgID, name, creatorID string, userIDs []string) (string, *domain.DMMessage, error) {
	others := distinctExcept(userIDs, creatorID)
	if len(others) == 0 {
		return "", nil, ErrGroupNeedsPeople
	}
	c := domain.DMConversation{OrgID: orgID, Kind: domain.DMKindGroup, Name: name}
	c.ID = uuid.NewString()
	var line *domain.DMMessage
	err := r.db.Transaction(func(tx *gorm.DB) error {
		if err := allInOrg(tx, orgID, append([]string{creatorID}, others...)); err != nil {
			return err
		}
		if err := tx.Create(&c).Error; err != nil {
			return err
		}
		at, err := nextInstant(tx, c.ID)
		if err != nil {
			return err
		}
		if err := insertMembers(tx, c.ID, creatorID, append([]string{creatorID}, others...), at); err != nil {
			return err
		}
		people, err := groupPeople(tx, others)
		if err != nil {
			return err
		}
		line, err = systemLine(tx, &c, creatorID, at, domain.DMGroupEvent{Action: domain.DMGroupCreated, People: people, Name: name})
		return err
	})
	return c.ID, line, err
}

// RenameGroup: the same name again changes nothing and leaves no line.
func (r *DMRepository) RenameGroup(conversationID, userID, name string) (*domain.DMMessage, error) {
	return r.changeGroup(conversationID, userID, func(tx *gorm.DB, c *domain.DMConversation, at time.Time) (*domain.DMMessage, error) {
		if c.Name == name {
			return nil, nil
		}
		if err := tx.Model(&domain.DMConversation{}).Where("id = ?", c.ID).Update("name", name).Error; err != nil {
			return nil, err
		}
		return systemLine(tx, c, userID, at, domain.DMGroupEvent{Action: domain.DMGroupRenamed, Name: name, PreviousName: c.Name})
	})
}

// AddGroupMembers: any member may. Somebody already inside keeps their date.
func (r *DMRepository) AddGroupMembers(conversationID, userID string, userIDs []string) (*domain.DMMessage, error) {
	return r.changeGroup(conversationID, userID, func(tx *gorm.DB, c *domain.DMConversation, at time.Time) (*domain.DMMessage, error) {
		var fresh []string
		for _, id := range distinctExcept(userIDs, userID) {
			if !c.Includes(id) {
				fresh = append(fresh, id)
			}
		}
		if len(fresh) == 0 {
			return nil, nil
		}
		if err := allInOrg(tx, c.OrgID, fresh); err != nil {
			return nil, err
		}
		if err := insertMembers(tx, c.ID, userID, fresh, at); err != nil {
			return nil, err
		}
		people, err := groupPeople(tx, fresh)
		if err != nil {
			return nil, err
		}
		return systemLine(tx, c, userID, at, domain.DMGroupEvent{Action: domain.DMGroupAdded, People: people})
	})
}

// RemoveGroupMember takes somebody out: oneself always, somebody else only the
// owner.
func (r *DMRepository) RemoveGroupMember(conversationID, userID, targetID string) (*domain.DMMessage, error) {
	return r.changeGroup(conversationID, userID, func(tx *gorm.DB, c *domain.DMConversation, at time.Time) (*domain.DMMessage, error) {
		if targetID == userID {
			return leaveGroup(tx, c, userID, at)
		}
		if c.OwnerID() != userID {
			return nil, ErrNotGroupOwner
		}
		if !c.Includes(targetID) {
			return nil, ErrGroupMemberNotFound
		}
		people, err := groupPeople(tx, []string{targetID})
		if err != nil {
			return nil, err
		}
		if err := deleteMember(tx, c.ID, targetID); err != nil {
			return nil, err
		}
		return systemLine(tx, c, userID, at, domain.DMGroupEvent{Action: domain.DMGroupRemoved, People: people})
	})
}

// changeGroup runs one change with the group locked, so that two of them cannot
// both decide on the same list of members.
func (r *DMRepository) changeGroup(
	conversationID, userID string,
	change func(tx *gorm.DB, c *domain.DMConversation, at time.Time) (*domain.DMMessage, error),
) (*domain.DMMessage, error) {
	var line *domain.DMMessage
	err := r.db.Transaction(func(tx *gorm.DB) error {
		c, err := lockConversation(tx, conversationID)
		if err != nil {
			return err
		}
		if !c.Includes(userID) {
			return ErrConversationNotFound
		}
		if c.Kind != domain.DMKindGroup {
			return ErrNotAGroup
		}
		at, err := nextInstant(tx, c.ID)
		if err != nil {
			return err
		}
		line, err = change(tx, c, at)
		return err
	})
	return line, err
}

func lockConversation(tx *gorm.DB, id string) (*domain.DMConversation, error) {
	var c domain.DMConversation
	err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).First(&c, "id = ?", id).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrConversationNotFound
	}
	if err != nil {
		return nil, err
	}
	if c.Kind == domain.DMKindGroup {
		if c.Members, err = liveGroupMembers(tx, &c); err != nil {
			return nil, err
		}
	}
	return &c, nil
}

// leaveGroupsOf takes somebody out of every group of an organization, or of all
// of them with orgID empty. For when they leave it or their account is deleted.
func leaveGroupsOf(tx *gorm.DB, userID, orgID string) error {
	q := tx.Table("dm_members m").Joins("JOIN dm_conversations c ON c.id = m.conversation_id").
		Where("m.user_id = ?", userID)
	if orgID != "" {
		q = q.Where("c.org_id = ?", orgID)
	}
	var ids []string
	if err := q.Order("c.id").Pluck("c.id", &ids).Error; err != nil {
		return err
	}
	for _, id := range ids {
		c, err := lockConversation(tx, id)
		if err != nil {
			return err
		}
		at, err := nextInstant(tx, id)
		if err != nil {
			return err
		}
		if _, err := leaveGroup(tx, c, userID, at); err != nil {
			return err
		}
	}
	return nil
}

func leaveGroup(tx *gorm.DB, c *domain.DMConversation, userID string, at time.Time) (*domain.DMMessage, error) {
	if err := deleteMember(tx, c.ID, userID); err != nil {
		return nil, err
	}
	return systemLine(tx, c, userID, at, domain.DMGroupEvent{Action: domain.DMGroupLeft})
}

func deleteMember(tx *gorm.DB, conversationID, userID string) error {
	return tx.Where("conversation_id = ? AND user_id = ?", conversationID, userID).Delete(&domain.DMMember{}).Error
}

// NextInstant dates what is written in a group: after everything it already
// holds, by the clock of the database. The clocks of the replicas differ, and
// here a date decides who reads: a line dated a moment before the group was
// made would have no reader at all, and one dated ahead would reach somebody
// who joined after it.
func (r *DMRepository) NextInstant(conversationID string) (time.Time, error) {
	return nextInstant(r.db, conversationID)
}

func nextInstant(tx *gorm.DB, conversationID string) (time.Time, error) {
	var at time.Time
	err := tx.Raw(`
		SELECT GREATEST(clock_timestamp(),
			(SELECT MAX(created_at) FROM dm_messages WHERE conversation_id = ?) + interval '1 microsecond',
			(SELECT MAX(created_at) FROM dm_attachments WHERE conversation_id = ?) + interval '1 microsecond')`,
		conversationID, conversationID).Scan(&at).Error
	return at, err
}

func insertMembers(tx *gorm.DB, conversationID, addedByID string, userIDs []string, at time.Time) error {
	rows := make([]domain.DMMember, len(userIDs))
	for i, id := range userIDs {
		rows[i] = domain.DMMember{ConversationID: conversationID, UserID: id, AddedByID: addedByID, JoinedAt: at}
	}
	return tx.Create(&rows).Error
}

// systemLine carries the same date as the change, so whoever just joined reads
// the line that says so.
func systemLine(tx *gorm.DB, c *domain.DMConversation, actorID string, at time.Time, ev domain.DMGroupEvent) (*domain.DMMessage, error) {
	m := &domain.DMMessage{
		ConversationID: c.ID, OrgID: c.OrgID, AuthorUserID: actorID,
		Kind: domain.DMLineSystem, Event: &ev, CreatedAt: at,
	}
	m.ID, m.UpdatedAt = uuid.NewString(), at
	return m, tx.Create(m).Error
}

func allInOrg(tx *gorm.DB, orgID string, userIDs []string) error {
	var n int64
	if err := tx.Model(&domain.OrgMembership{}).Where("org_id = ? AND user_id IN ?", orgID, userIDs).Count(&n).Error; err != nil {
		return err
	}
	if n < int64(len(userIDs)) {
		return ErrNotColleagues
	}
	return nil
}

func groupPeople(tx *gorm.DB, ids []string) ([]domain.DMGroupPerson, error) {
	out := []domain.DMGroupPerson{}
	err := tx.Raw(`SELECT id, `+nombreVisible+` AS name FROM users WHERE id IN ? ORDER BY name, id`, ids).Scan(&out).Error
	return out, err
}

func distinctExcept(ids []string, except string) []string {
	seen := map[string]bool{except: true}
	var out []string
	for _, id := range ids {
		if id != "" && !seen[id] {
			seen[id] = true
			out = append(out, id)
		}
	}
	return out
}
