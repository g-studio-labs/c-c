package service

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// The events of a private group are loose maps, with no struct for
// `domain.TestTheCoreReadsWhatTheServerWrites` to fill. Here they are taken
// from the hub, as published, and kept where the core reads them
// (`core/tests/contract.rs`). That test says how to write the file again; this
// one needs the database too.
//
// Breakages it catches: a key renamed, added or removed in an event of a
// group; one of its events not published any more.
func TestTheCoreReadsTheEventsOfAGroup(t *testing.T) {
	db, cleanup := dmDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.DMMember{}, &domain.Notification{}, &domain.UserEvent{}, &domain.UserEventHead{}); err != nil {
		t.Fatal(err)
	}
	hub := events.NewHub()
	hears, closeBea := hub.Subscribe("u-bea", []string{"org-1"})
	defer closeBea()
	svc := NewDMService(repository.NewDMRepository(db), hub)

	group, err := svc.CreateGroup("u-ana", domain.CreateDMGroupRequest{OrgID: "org-1", Name: "Mudanza", UserIDs: []string{"u-bea"}})
	if err != nil {
		t.Fatal(err)
	}
	id := group.ConversationID
	line, err := svc.Post(id, "u-ana", "yo llevo la caja")
	if err != nil {
		t.Fatal(err)
	}
	if err := svc.React(id, line.ID, "u-ana", domain.ReactionEmojis[0], true); err != nil {
		t.Fatal(err)
	}
	if err := svc.MarkRead(id, "u-ana"); err != nil {
		t.Fatal(err)
	}
	if _, err := svc.RemoveGroupMember(id, "u-ana", "u-bea"); err != nil {
		t.Fatal(err)
	}

	said := map[string]map[string]any{}
	for len(said) < 5 {
		select {
		case e := <-hears:
			raw, err := json.Marshal(e.Data)
			if err != nil {
				t.Fatal(err)
			}
			var data map[string]any
			if err := json.Unmarshal(raw, &data); err != nil {
				t.Fatal(err)
			}
			// What changes from one run to the next.
			for key, value := range map[string]string{"conversationId": "g1", "messageId": "m1", "at": "2026-09-30T00:00:00Z"} {
				if _, there := data[key]; there {
					data[key] = value
				}
			}
			if _, seen := said[e.Type]; !seen && strings.HasPrefix(e.Type, "dm-group:") {
				said[e.Type] = data
			}
		case <-time.After(2 * time.Second):
			t.Fatalf("an event of the group was not published; heard %v", said)
		}
	}

	got, err := json.MarshalIndent(said, "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	got = append(got, '\n')
	file := filepath.Join("..", "..", "..", "..", "core", "tests", "fixtures", "dm_group_events.json")
	if os.Getenv("UPDATE_CORE_FIXTURES") != "" {
		if err := os.WriteFile(file, got, 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	want, err := os.ReadFile(file)
	if err != nil {
		t.Fatalf("the file the core reads is missing: %v", err)
	}
	if !bytes.Equal(got, want) {
		t.Errorf("the events of a group are not what the core reads: change `core/src` too, write the file again with UPDATE_CORE_FIXTURES=1 and run `cargo test --test contract` in `core/`.\nnow:\n%s\nfile:\n%s", got, want)
	}
}
