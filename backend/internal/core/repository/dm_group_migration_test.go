package repository

import (
	"testing"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// The conversation and the message as the server before the groups declares
// them (command-and-control-798).
type dmConversationBefore struct {
	domain.BaseModel
	OrgID    string `gorm:"type:varchar(36);not null;uniqueIndex:idx_dm_pair,priority:1"`
	UserLoID string `gorm:"type:varchar(36);not null;uniqueIndex:idx_dm_pair,priority:2"`
	UserHiID string `gorm:"type:varchar(36);not null;uniqueIndex:idx_dm_pair,priority:3"`
}

func (dmConversationBefore) TableName() string { return "dm_conversations" }

type dmMessageBefore struct {
	ID             string `gorm:"primaryKey;type:varchar(36)"`
	ConversationID string `gorm:"type:varchar(36);not null;index:idx_dm_feed,priority:1"`
	OrgID          string `gorm:"type:varchar(36);not null;index"`
	AuthorUserID   string `gorm:"type:varchar(36);not null"`
	Body           string `gorm:"type:text"`
	CreatedAt      time.Time
	UpdatedAt      time.Time
	DeletedAt      gorm.DeletedAt `gorm:"index"`
}

func (dmMessageBefore) TableName() string { return "dm_messages" }

// The groups arrive over a database that already holds pairs, twice, and the
// pairs come out as they went in. Then the server before boots over it again.
func TestGroupsArriveOverStoredPairsAndCanGoBack(t *testing.T) {
	db, cleanup := freshDB(t)
	defer cleanup()
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	must(db.AutoMigrate(&domain.User{}, &domain.Organization{}, &domain.OrgMembership{}, &dmConversationBefore{}, &dmMessageBefore{}))
	for _, id := range []string{"ana", "bea", "carla"} {
		u := &domain.User{Username: id, Email: id + "@example.com", Password: "x"}
		u.ID = id
		must(db.Create(u).Error)
		must(db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: id, Role: domain.OrgRoleMember}).Error)
	}
	for _, hi := range []string{"bea", "carla"} {
		c := &dmConversationBefore{OrgID: "org-1", UserLoID: "ana", UserHiID: hi}
		c.ID = "pair-" + hi
		must(db.Create(c).Error)
		must(db.Create(&dmMessageBefore{ID: "m-" + hi, ConversationID: c.ID, OrgID: "org-1", AuthorUserID: "ana", Body: "hello"}).Error)
	}
	snapshot := func() string {
		t.Helper()
		var out string
		must(db.Raw(`SELECT
			(SELECT string_agg(concat_ws('|', id, org_id, user_lo_id, user_hi_id, created_at, updated_at), E'\n' ORDER BY id) FROM dm_conversations WHERE user_lo_id IS NOT NULL) || E'\n' ||
			(SELECT string_agg(concat_ws('|', id, conversation_id, author_user_id, body, created_at, updated_at), E'\n' ORDER BY id) FROM dm_messages WHERE id LIKE 'm-%')`).Scan(&out).Error)
		return out
	}
	before := snapshot()

	for range 2 {
		must(db.AutoMigrate(&domain.DMConversation{}, &domain.DMMember{}, &domain.DMMessage{}, &domain.DMRead{}, &domain.DMAttachment{}))
	}
	if after := snapshot(); after != before {
		t.Errorf("the stored pairs changed:\n%s\nwere:\n%s", after, before)
	}
	repo := NewDMRepository(db)
	if same, err := repo.OpenWith("org-1", "bea", "ana"); err != nil || same.ID != "pair-bea" || same.Kind != "" {
		t.Errorf("the pair opens as %+v, %v", same, err)
	}

	first, _, err := repo.CreateGroup("org-1", "One", "ana", []string{"bea"})
	must(err)
	_, _, err = repo.CreateGroup("org-1", "Two", "ana", []string{"bea"})
	must(err)
	var nulls int64
	db.Raw(`SELECT COUNT(*) FROM dm_conversations WHERE kind = 'group' AND user_lo_id IS NULL AND user_hi_id IS NULL`).Scan(&nulls)
	if nulls != 2 {
		t.Errorf("%d groups without a pair, want 2", nulls)
	}
	for _, bad := range []string{
		`UPDATE dm_conversations SET user_lo_id = 'ana' WHERE id = '` + first + `'`,
		`UPDATE dm_conversations SET user_lo_id = NULL WHERE id = 'pair-bea'`,
	} {
		if db.Exec(bad).Error == nil {
			t.Errorf("the database takes %s", bad)
		}
	}

	// Back to the server before, with groups stored.
	must(db.AutoMigrate(&dmConversationBefore{}, &dmMessageBefore{}))
	var seen []string
	must(db.Raw(`SELECT id FROM dm_conversations WHERE user_lo_id = 'ana' OR user_hi_id = 'ana' ORDER BY id`).Scan(&seen).Error)
	if len(seen) != 2 || seen[0] != "pair-bea" || seen[1] != "pair-carla" {
		t.Errorf("the server before lists %v", seen)
	}
	old := &dmConversationBefore{OrgID: "org-1", UserLoID: "bea", UserHiID: "carla"}
	old.ID = "pair-new"
	must(db.Create(old).Error)
	must(db.Create(&dmMessageBefore{ID: "n-1", ConversationID: old.ID, OrgID: "org-1", AuthorUserID: "bea", Body: "hi"}).Error)
	// Somebody leaves the organization and comes back while it runs. It knows
	// nothing of the groups; the database takes her out of them all the same.
	must(db.Exec(`DELETE FROM org_memberships WHERE user_id = 'bea'`).Error)
	must(db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: "bea", Role: domain.OrgRoleMember}).Error)
	// And forward again.
	must(db.AutoMigrate(&domain.DMConversation{}, &domain.DMMember{}, &domain.DMMessage{}))
	if c, err := repo.FindConversation(first); err != nil || !c.Includes("ana") || c.Includes("bea") || c.Includes("carla") {
		t.Errorf("the group after going back and forth: %+v, %v", c, err)
	}
}
