package domain

import "time"

// ─── Private groups ───────────────────────────────────────────────────────────
//
// A direct conversation between more than two people. It lives in the direct
// messages tables and not as a channel with a permission, so that a query
// written against the channels can never return one. To anybody who is not a
// member, a superadmin included, it does not exist.

const (
	// DMKindGroup marks a private group among the conversations.
	DMKindGroup = "group"
	// DMLineSystem marks a line cac wrote.
	DMLineSystem = "system"
)

// DMMember is one person in a private group. A pair has no rows here.
//
// JoinedAt is also the fence: that person reads nothing written before it. It
// is the whole record of a membership, so leaving deletes the row and coming
// back writes another one with a new date.
//
// The foreign key takes the row away with the membership of the organization,
// whichever road removes it: another server version, or a hand in the database.
type DMMember struct {
	ConversationID string `gorm:"type:varchar(36);primaryKey" json:"conversationId"`
	// Not called OrgID: with the same names on both sides GORM takes the
	// relation the other way around and hangs org_memberships from this table.
	GroupOrgID string    `gorm:"column:org_id;type:varchar(36);not null" json:"-"`
	UserID     string    `gorm:"type:varchar(36);primaryKey;index" json:"userId"`
	AddedByID  string    `gorm:"type:varchar(36);not null;default:''" json:"addedById"`
	JoinedAt   time.Time `gorm:"not null" json:"joinedAt"`

	Membership *OrgMembership `gorm:"foreignKey:GroupOrgID,UserID;references:OrgID,UserID;constraint:OnDelete:CASCADE" json:"-"`
}

func (DMMember) TableName() string { return "dm_members" }

// OwnerID is who may remove somebody else: whoever created the group while they
// stay in it, then the oldest member. Derived from the order of Members rather
// than stored, so it cannot point at somebody who left.
func (c *DMConversation) OwnerID() string {
	if len(c.Members) == 0 {
		return ""
	}
	return c.Members[0].UserID
}

type DMGroupAction string

const (
	DMGroupCreated DMGroupAction = "created"
	DMGroupAdded   DMGroupAction = "added"
	DMGroupRemoved DMGroupAction = "removed"
	DMGroupLeft    DMGroupAction = "left"
	DMGroupRenamed DMGroupAction = "renamed"
)

// DMGroupEvent is what a system line says. Structured and not a sentence: its
// readers may each use another language. The line's author is who did it, and
// the names are the ones of that moment.
type DMGroupEvent struct {
	Action DMGroupAction `json:"action"`
	// People: who was added or removed. Absent in `left` and `renamed`.
	People []DMGroupPerson `json:"people,omitempty"`
	// Name: the group's, in `created` and `renamed`.
	Name         string `json:"name,omitempty"`
	PreviousName string `json:"previousName,omitempty"`
}

type DMGroupPerson struct {
	ID   string `json:"id"`
	Name string `json:"name"`
}

// ─── Requests / responses ─────────────────────────────────────────────────────

type CreateDMGroupRequest struct {
	OrgID   string   `json:"orgId"   validate:"required"`
	Name    string   `json:"name"    validate:"required,max=80"`
	UserIDs []string `json:"userIds" validate:"required,min=1,max=100,dive,required,max=36"`
}

type RenameDMGroupRequest struct {
	Name string `json:"name" validate:"required,max=80"`
}

type AddDMMembersRequest struct {
	UserIDs []string `json:"userIds" validate:"required,min=1,max=100,dive,required,max=36"`
}

// DMGroupInfo is a group with the people in it, as every route that changes one
// answers.
type DMGroupInfo struct {
	ConversationID string          `json:"conversationId"`
	OrgID          string          `json:"orgId"`
	Kind           string          `json:"kind"`
	Name           string          `json:"name"`
	CreatedAt      time.Time       `json:"createdAt"`
	Members        []DMGroupMember `json:"members"`
}

type DMGroupMember struct {
	UserID    string    `json:"userId"`
	Username  string    `json:"username"`
	Name      string    `json:"name"`
	AddedByID string    `json:"addedById"`
	JoinedAt  time.Time `json:"joinedAt"`
	// Owner: the one who may remove the others.
	Owner      bool       `json:"owner"`
	LastReadAt *time.Time `json:"lastReadAt,omitempty"`
}
