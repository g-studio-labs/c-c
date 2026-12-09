package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

// Token identities (command-and-control-669): a name of its own, unique and
// never a person's; and a task handed to it, which tells only its owner's
// journal.

const (
	idAna  = "11111111-1111-4111-8111-1111111111aa"
	idBea  = "22222222-2222-4222-8222-2222222222bb"
	idOlga = "33333333-3333-4333-8333-3333333333cc"
)

// Breakages it catches: accepting a name equal to a username, or another
// token's with other capitals; not lowercasing; letting a reserved or badly
// shaped name through; an edit of scopes wiping the name; failing to remove
// it; a token clashing with itself on re-save.
func TestAnAgentNameIsUniqueAndNeverAPerson(t *testing.T) {
	db, cleanup := agentIdentityDB(t)
	defer cleanup()
	svc := NewTokenService(repository.NewTokenRepository(db), repository.NewAuthRepository(db))

	mine, err := svc.Mint(idAna, domain.CreateTokenRequest{Name: "factory", Scopes: []string{domain.ScopeEventsRead}})
	if err != nil {
		t.Fatal(err)
	}
	other, err := svc.Mint(idAna, domain.CreateTokenRequest{Name: "laptop"})
	if err != nil {
		t.Fatal(err)
	}
	name := func(s string) *domain.TokenAgent { return &domain.TokenAgent{Name: s} }

	got, err := svc.Update(mine.Token.ID, idAna, domain.UpdateTokenRequest{Agent: name("  Foundry-Ana ")})
	if err != nil || got.Agent == nil || got.Agent.Name != "foundry-ana" || len(got.Scopes) != 1 {
		t.Fatalf("setting the name: %+v, %v", got, err)
	}
	if _, err := svc.Update(mine.Token.ID, idAna, domain.UpdateTokenRequest{Agent: name("foundry-ana")}); err != nil {
		t.Fatalf("re-saving its own name clashed with itself: %v", err)
	}
	for _, c := range []struct {
		name string
		want error
	}{
		{"FOUNDRY-ANA", domain.ErrAgentNameTaken},
		{"BEA", domain.ErrAgentNameTaken},
		{"cac", domain.ErrAgentNameTaken},
		{"system", domain.ErrAgentNameTaken},
		{"foundry ana", domain.ErrAgentNameInvalid},
		{"-foundry", domain.ErrAgentNameInvalid},
	} {
		if _, err := svc.Update(other.Token.ID, idAna, domain.UpdateTokenRequest{Agent: name(c.name)}); !errors.Is(err, c.want) {
			t.Errorf("%q: got %v, want %v", c.name, err, c.want)
		}
	}
	if _, err := svc.Mint(idBea, domain.CreateTokenRequest{Name: "x", Agent: name("Foundry-ANA")}); !errors.Is(err, domain.ErrAgentNameTaken) {
		t.Errorf("minting with a taken name: %v", err)
	}

	scopes := []string{domain.ScopeChatWrite}
	got, err = svc.Update(mine.Token.ID, idAna, domain.UpdateTokenRequest{Scopes: &scopes})
	if err != nil || got.Agent == nil || got.Agent.Name != "foundry-ana" {
		t.Fatalf("editing scopes touched the name: %+v, %v", got, err)
	}
	got, err = svc.Update(mine.Token.ID, idAna, domain.UpdateTokenRequest{Agent: name("")})
	if err != nil || got.Agent != nil {
		t.Fatalf("an empty name should remove it: %+v, %v", got, err)
	}
	if _, err := svc.Update(other.Token.ID, idAna, domain.UpdateTokenRequest{Agent: name("foundry-ana")}); err != nil {
		t.Fatalf("a removed name is free again: %v", err)
	}
	if _, err := svc.Update(mine.Token.ID, idBea, domain.UpdateTokenRequest{Agent: name("foundry-bea")}); !errors.Is(err, repository.ErrTokenNotFound) {
		t.Fatalf("someone else named my token: %v", err)
	}
}

// The unique index refuses to be built over duplicates (it says which) and,
// once there, stops what the service check would let through in a race.
func TestTheAgentNameIndexReportsDuplicatesAndThenHoldsTheLine(t *testing.T) {
	db, cleanup := agentIdentityDB(t)
	defer cleanup()
	insert := func(id, name string) error {
		return db.Exec(`INSERT INTO personal_access_tokens (id, user_id, name, token_hash, agent_name, created_at, updated_at)
			VALUES (?, ?, 't', '\x00', ?, now(), now())`, id, idAna, name).Error
	}
	if err := insert("t-1", "sf"); err != nil {
		t.Fatal(err)
	}
	if err := insert("t-2", "SF"); err != nil {
		t.Fatal(err)
	}
	if err := insert("t-3", "bea"); err != nil {
		t.Fatal(err)
	}
	conflicts, err := repository.AgentNameConflicts(db)
	if err != nil {
		t.Fatal(err)
	}
	if fmt.Sprintf("%+v", conflicts) != "[{Name:bea Tokens:1 Username:true} {Name:sf Tokens:2 Username:false}]" {
		t.Fatalf("conflicts: %+v", conflicts)
	}
	if err := repository.EnsureTokenAgentIndex(db); err == nil || !strings.Contains(err.Error(), `"sf" is on 2 tokens`) {
		t.Fatalf("over a duplicate the index must say which name: %v", err)
	}

	if err := db.Exec(`DELETE FROM personal_access_tokens WHERE id IN ('t-2', 't-3')`).Error; err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureTokenAgentIndex(db); err != nil {
		t.Fatalf("a clean table should take the index: %v", err)
	}
	if err := insert("t-4", "Sf"); !repository.IsUniqueViolation(err) {
		t.Fatalf("the index let a duplicate in: %v", err)
	}
	if err := insert("t-5", ""); err != nil {
		t.Fatalf("tokens without a name must not collide: %v", err)
	}
	if err := insert("t-6", ""); err != nil {
		t.Fatalf("tokens without a name must not collide: %v", err)
	}
}

// Breakages it catches: someone other than the owner putting an identity on a
// task or taking it off; an owner outside the task's organization; a nameless
// token taken for an identity; no event when the owner assigns their own
// identity (the actor is skipped); an event without the agent's name; a second
// event for an unchanged set; a bell row; revoking leaving the row behind; the
// list offering an outsider's, a nameless or an expired token.
func TestOnlyItsOwnerHandsATaskToAnIdentityAndOnlyTheirJournalHears(t *testing.T) {
	db, cleanup := agentIdentityDB(t)
	defer cleanup()
	SetEventJournal(NewEventJournal(repository.NewUserEventRepository(db), nil))
	t.Cleanup(func() { SetEventJournal(nil) })

	tokens := NewTokenService(repository.NewTokenRepository(db), repository.NewAuthRepository(db))
	mint := func(owner, agent string) string {
		t.Helper()
		var a *domain.TokenAgent
		if agent != "" {
			a = &domain.TokenAgent{Name: agent}
		}
		r, err := tokens.Mint(owner, domain.CreateTokenRequest{Name: "t", Agent: a})
		if err != nil {
			t.Fatal(err)
		}
		return r.Token.ID
	}
	anaBot, beaBot, olgaBot, plain := mint(idAna, "foundry-ana"), mint(idBea, "foundry-bea"), mint(idOlga, "foundry-olga"), mint(idAna, "")
	expired := mint(idAna, "old-ana")
	db.Exec(`UPDATE personal_access_tokens SET expires_at = now() - interval '1 day' WHERE id = ?`, expired)

	repo := repository.NewTaskRepository(db)
	svc := NewTaskService(repo, repository.NewReportRepository(db), repository.NewOrganizationRepository(db), nil)
	set := func(actor string, ids ...string) error {
		return svc.UpdateTask(context.Background(), "item-1", actor, domain.UpdateTaskRequest{AgentIDs: &ids})
	}

	if err := set(idBea, anaBot); !errors.Is(err, ErrAgentNotYours) {
		t.Fatalf("Bea put Ana's identity on a task: %v", err)
	}
	if err := set(idOlga, olgaBot); !errors.Is(err, ErrAssigneeNotMember) {
		t.Fatalf("an owner outside the organization: %v", err)
	}
	if err := set(idAna, plain); !errors.Is(err, ErrAgentNotFound) {
		t.Fatalf("a nameless token is not an identity: %v", err)
	}
	if err := set(idAna, anaBot); err != nil {
		t.Fatal(err)
	}
	if err := set(idAna, anaBot); err != nil {
		t.Fatal(err)
	}
	if err := set(idBea, anaBot, beaBot); err != nil {
		t.Fatalf("Bea adding her own next to Ana's: %v", err)
	}
	if err := set(idBea, beaBot); !errors.Is(err, ErrAgentNotYours) {
		t.Fatalf("Bea took Ana's identity off: %v", err)
	}

	agents, err := repo.AgentsOf("item-1")
	if err != nil {
		t.Fatal(err)
	}
	if len(agents) != 2 || agents[0].Name != "foundry-ana" || agents[0].OwnerName != "ana" || agents[1].Name != "foundry-bea" {
		t.Fatalf("on the task: %+v", agents)
	}

	var events []domain.UserEvent
	db.Where("type = ?", domain.UserEventAgentAssigned).Order("user_id, seq").Find(&events)
	if len(events) != 2 || events[0].UserID != idAna || events[1].UserID != idBea {
		t.Fatalf("one event per new identity, to its owner: %+v", events)
	}
	var data struct {
		TaskID string `json:"taskId"`
		Ref    string `json:"ref"`
		Agent  struct {
			TokenID string `json:"tokenId"`
			Name    string `json:"name"`
		} `json:"agent"`
		AssignedBy struct {
			ID string `json:"id"`
		} `json:"assignedBy"`
	}
	if err := json.Unmarshal(events[0].Data, &data); err != nil {
		t.Fatal(err)
	}
	if data.TaskID != "item-1" || data.Ref != "uno-7" || data.Agent.Name != "foundry-ana" || data.Agent.TokenID != anaBot || data.AssignedBy.ID != idAna {
		t.Fatalf("event data: %s", events[0].Data)
	}
	var bell int64
	db.Model(&domain.Notification{}).Count(&bell)
	if bell != 0 {
		t.Fatalf("assigning an identity rang the bell %d times", bell)
	}

	offered, err := svc.OrgAgents("org-1")
	if err != nil {
		t.Fatal(err)
	}
	if fmt.Sprint(len(offered)) != "2" || offered[0].Name != "foundry-ana" || offered[1].Name != "foundry-bea" {
		t.Fatalf("assignable identities: %+v", offered)
	}

	if err := tokens.Revoke(anaBot, idAna); err != nil {
		t.Fatal(err)
	}
	var left int64
	db.Model(&domain.ItemAgentAssignee{}).Where("token_id = ?", anaBot).Count(&left)
	if left != 0 {
		t.Fatalf("revoking left %d assignments", left)
	}
}

func agentIdentityDB(t *testing.T) (*gorm.DB, func()) {
	t.Helper()
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			repository.GetEnv("DB_HOST", "localhost"), repository.GetEnv("DB_PORT", "5432"),
			repository.GetEnv("DB_USER", "postgres"), repository.GetEnv("DB_PASSWORD", ""),
			name, repository.GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(repository.GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	const name = "cac_test_agent_identity"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	if err := db.AutoMigrate(
		&domain.User{}, &domain.Organization{}, &domain.OrgMembership{}, &domain.PersonalAccessToken{},
		&domain.TaskSpace{}, &domain.TaskList{}, &domain.Item{}, &domain.ItemAssignee{}, &domain.ItemAgentAssignee{},
		&domain.ItemComment{}, &domain.ReportProject{}, &domain.SpaceAgent{},
		&domain.Notification{}, &domain.NotificationPrefs{}, &domain.UserEvent{}, &domain.UserEventHead{},
	); err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	must := func(tx *gorm.DB) {
		t.Helper()
		if tx.Error != nil {
			t.Fatalf("fixture: %v", tx.Error)
		}
	}
	must(db.Exec(`INSERT INTO users (id, username, email, password, created_at, updated_at) VALUES
		(?,'ana','a@x.io','x',?,?), (?,'bea','b@x.io','x',?,?), (?,'olga','o@x.io','x',?,?)`,
		idAna, now, now, idBea, now, now, idOlga, now, now))
	must(db.Exec(`INSERT INTO organizations (id, name, slug, created_at, updated_at) VALUES
		('org-1','Uno','uno',?,?), ('org-2','Dos','dos',?,?)`, now, now, now, now))
	must(db.Exec(`INSERT INTO org_memberships (org_id, user_id, role, created_at) VALUES
		('org-1',?,'admin',?), ('org-1',?,'member',?), ('org-2',?,'admin',?)`, idAna, now, idBea, now, idOlga, now))
	must(db.Exec(`INSERT INTO task_spaces (id, org_id, name, key, color, rank, created_at, updated_at)
		VALUES ('esp-1','org-1','Uno','uno','#fff','0.5',?,?)`, now, now))
	must(db.Exec(`INSERT INTO task_lists (id, space_id, name, rank, created_at, updated_at)
		VALUES ('lista-1','esp-1','tasks','0.5',?,?)`, now, now))
	must(db.Exec(`INSERT INTO items (id, org_id, list_id, space_id, seq, title, description,
		status, category, priority, origin, visibility, created_at, updated_at)
		VALUES ('item-1','org-1','lista-1','esp-1',7,'Deploy the factory','...',
		'pending','other','normal','internal','internal',?,?)`, now, now))
	return db, func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	}
}
