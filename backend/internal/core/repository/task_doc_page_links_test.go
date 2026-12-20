package repository

import (
	"testing"

	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func TestTaskDocPageLinksPopulateBacklinksAndLiveTitles(t *testing.T) {
	f := newPagesFixture(t, "o1")
	parent := f.page(t, "o1", "Architecture", "", nil)
	child := f.page(t, "o1", "Old Title", "body", &parent.ID)

	tr := NewTaskRepository(f.db)
	taskDesc := &domain.Task{
		OrgID:       "o1",
		ListID:      f.list.ID,
		SpaceID:     f.list.SpaceID,
		Title:       "Link from description",
		Description: "See [Old Title](/tasks?doc=list:" + f.list.ID + "&page=" + child.ID + ")",
		Status:      domain.ReportPending,
		Visibility:  domain.VisibilityInternal,
	}
	taskDesc.ID = uuid.NewString()
	if err := tr.CreateTask(taskDesc, f.list.SpaceID); err != nil {
		t.Fatal(err)
	}

	taskComment := &domain.Task{
		OrgID:      "o1",
		ListID:     f.list.ID,
		SpaceID:    f.list.SpaceID,
		Title:      "Link from comment",
		Status:     domain.ReportPending,
		Visibility: domain.VisibilityInternal,
	}
	taskComment.ID = uuid.NewString()
	if err := tr.CreateTask(taskComment, f.list.SpaceID); err != nil {
		t.Fatal(err)
	}
	cmt := &domain.TaskComment{
		ItemID:     taskComment.ID,
		Kind:       domain.CommentKindUser,
		Visibility: domain.VisibilityInternal,
		Body:       "Notes in [Old Title](/tasks?doc=list:" + f.list.ID + "&page=" + child.ID + ")",
	}
	cmt.ID = uuid.NewString()
	if err := tr.CreateComment(cmt); err != nil {
		t.Fatal(err)
	}

	// Both tasks appear as backlinks on the page via graph_links.
	got := backlinkTitles(t, f, "o1", child.ID)
	if !got["task:Link from description"] || !got["task:Link from comment"] {
		t.Fatalf("expected both tasks in page backlinks, got %v", got)
	}

	// Renaming the page updates the live title and keeps the breadcrumb path.
	newTitle := "Live Renamed Title"
	if err := f.r.SavePage(child, &newTitle, nil, "u1"); err != nil {
		t.Fatal(err)
	}
	resolved, err := tr.LinkedDocPages("o1", []string{child.ID})
	if err != nil {
		t.Fatal(err)
	}
	if len(resolved) != 1 {
		t.Fatalf("expected 1 resolved page, got %d", len(resolved))
	}
	if resolved[0].Title != "Live Renamed Title" {
		t.Fatalf("expected live title %q, got %q", "Live Renamed Title", resolved[0].Title)
	}
	if resolved[0].Path != "Apps › Architecture" {
		t.Fatalf("expected breadcrumb path %q, got %q", "Apps › Architecture", resolved[0].Path)
	}
	if resolved[0].URL != "/tasks?doc=list:"+f.list.ID+"&page="+child.ID {
		t.Fatalf("unexpected canonical URL: %q", resolved[0].URL)
	}

	// Removing the link from the task description removes its backlink.
	if err := tr.UpdateTask(taskDesc.ID, map[string]any{"description": "no link anymore"}); err != nil {
		t.Fatal(err)
	}
	got = backlinkTitles(t, f, "o1", child.ID)
	if got["task:Link from description"] || !got["task:Link from comment"] {
		t.Fatalf("expected description task unlinked and comment task kept, got %v", got)
	}
}

func TestSearchPagesAndLinkedDocPagesEnforceOrgBoundary(t *testing.T) {
	f := newPagesFixture(t, "o1")
	ownPage := f.page(t, "o1", "Own Runbook", "", nil)

	sp2 := &domain.TaskSpace{OrgID: "o2", Name: "Foreign Space"}
	if err := f.db.Create(sp2).Error; err != nil {
		t.Fatal(err)
	}
	l2 := &domain.TaskList{SpaceID: sp2.ID, Name: "Foreign List"}
	if err := f.db.Create(l2).Error; err != nil {
		t.Fatal(err)
	}
	foreignPage, err := f.r.CreatePage("o2", domain.DocOwnerList, l2.ID, domain.CreateDocPageRequest{
		Title: "Secret Foreign Runbook",
	}, "u2")
	if err != nil {
		t.Fatal(err)
	}

	// Searching in o1 never returns o2's page, even by exact title or explicit ID.
	hits, err := f.r.SearchPages("o1", "Secret Foreign", nil, 20)
	if err != nil {
		t.Fatal(err)
	}
	if len(hits) != 0 {
		t.Fatalf("cross-org search leaked pages: %+v", hits)
	}

	hitsByID, err := f.r.SearchPages("o1", "", []string{ownPage.ID, foreignPage.ID}, 20)
	if err != nil {
		t.Fatal(err)
	}
	if len(hitsByID) != 1 || hitsByID[0].ID != ownPage.ID {
		t.Fatalf("expected only ownPage %q, got %+v", ownPage.ID, hitsByID)
	}

	tr := NewTaskRepository(f.db)
	linked, err := tr.LinkedDocPages("o1", []string{foreignPage.ID, ownPage.ID})
	if err != nil {
		t.Fatal(err)
	}
	if len(linked) != 1 || linked[0].PageID != ownPage.ID {
		t.Fatalf("expected only same-org linked page, got %+v", linked)
	}
}
