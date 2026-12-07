package repository

import (
	"testing"

	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func backlinkTitles(t *testing.T, f pagesFixture, org, pageID string) map[string]bool {
	t.Helper()
	refs, err := f.r.PageBacklinks(org, pageID)
	if err != nil {
		t.Fatal(err)
	}
	got := map[string]bool{}
	for _, r := range refs {
		got[r.Kind+":"+r.Title] = true
	}
	return got
}

// The backlinks read `graph_links`, and the table is not trusted to be clean:
// an edge stamped with another org, or one whose source lives in another org,
// never shows its title.
func TestALinkFromAnotherOrganizationDoesNotShow(t *testing.T) {
	f := newPagesFixture(t, "o1")
	target := f.page(t, "o1", "Nereus", "", nil)
	link := "[n](/tasks?doc=list:" + f.list.ID + "&page=" + target.ID + ")"

	// A page of another org that links to it: no edge is even written.
	sp2 := &domain.TaskSpace{OrgID: "o2", Name: "Ajeno"}
	f.db.Create(sp2)
	l2 := &domain.TaskList{SpaceID: sp2.ID, Name: "Ajena"}
	f.db.Create(l2)
	foreign, err := f.r.CreatePage("o2", domain.DocOwnerList, l2.ID, domain.CreateDocPageRequest{Title: "Secreto ajeno", Body: link}, "u2")
	if err != nil {
		t.Fatal(err)
	}
	var n int64
	f.db.Model(&domain.GraphLink{}).Where("from_id = ?", foreign.ID).Count(&n)
	if n != 0 {
		t.Fatalf("a link to another org was stored (%d edges)", n)
	}

	// Forged edges: one stamped with o1 whose source is in o2, one stamped o2.
	foreignTask := &domain.Item{OrgID: "o2", ListID: l2.ID, Title: "Tarea ajena", Status: domain.ReportPending}
	f.db.Create(foreignTask)
	for _, e := range []domain.GraphLink{
		{OrgID: "o1", FromKind: domain.EntityPage, FromID: foreign.ID},
		{OrgID: "o1", FromKind: domain.EntityTask, FromID: foreignTask.ID},
		{OrgID: "o2", FromKind: domain.EntityPage, FromID: foreign.ID},
	} {
		e.ID, e.Rel, e.ToKind, e.ToID, e.Source = uuid.NewString(), domain.RelMentions, domain.EntityPage, target.ID, domain.LinkSourceText
		if err := f.db.Create(&e).Error; err != nil {
			t.Fatal(err)
		}
	}
	f.page(t, "o1", "Triton", link, nil)

	got := backlinkTitles(t, f, "o1", target.ID)
	if !got["page:Triton"] || len(got) != 1 {
		t.Fatalf("backlinks: %v", got)
	}
	if got := backlinkTitles(t, f, "o2", target.ID); len(got) != 0 {
		t.Fatalf("another org reads this page's backlinks: %v", got)
	}
}

// Saving writes the edge and removing the link removes it: the backlinks follow
// the text with no LIKE at read time.
func TestBacklinksFollowTheTextOnSave(t *testing.T) {
	f := newPagesFixture(t, "o1")
	target := f.page(t, "o1", "Nereus", "", nil)
	src := f.page(t, "o1", "Triton", "nada", nil)
	if got := backlinkTitles(t, f, "o1", target.ID); len(got) != 0 {
		t.Fatalf("before linking: %v", got)
	}
	link := "[n](/tasks?doc=list:" + f.list.ID + "&page=" + target.ID + ")"
	if err := f.r.SavePage(src, nil, ptr(link), "u1"); err != nil {
		t.Fatal(err)
	}
	if got := backlinkTitles(t, f, "o1", target.ID); !got["page:Triton"] {
		t.Fatalf("after linking: %v", got)
	}
	if err := f.r.SavePage(src, nil, ptr("ya no"), "u1"); err != nil {
		t.Fatal(err)
	}
	if got := backlinkTitles(t, f, "o1", target.ID); len(got) != 0 {
		t.Fatalf("after unlinking: %v", got)
	}
}

// A link to a page in the trash is kept, so restoring the page brings its
// backlinks back without re-saving whoever links to it.
func TestRestoringAPageBringsBackWhatLinksToIt(t *testing.T) {
	f := newPagesFixture(t, "o1")
	target := f.page(t, "o1", "Nereus", "", nil)
	if _, err := f.r.TrashPage(target.DocID, target.ID); err != nil {
		t.Fatal(err)
	}
	f.page(t, "o1", "Triton", "[n](/tasks?doc=list:"+f.list.ID+"&page="+target.ID+")", nil)
	if err := f.r.RestorePage(target.DocID, target.ID); err != nil {
		t.Fatal(err)
	}
	if got := backlinkTitles(t, f, "o1", target.ID); !got["page:Triton"] {
		t.Fatalf("after restoring: %v", got)
	}
}

// Tabs and sections are link targets too, and the backfill writes the same
// edges as a save, however many times it runs.
func TestTabsAndSectionsAreLinkTargetsAndTheBackfillIsIdempotent(t *testing.T) {
	f := newPagesFixture(t, "o1")
	if err := f.db.AutoMigrate(&GraphLinkBackfill{}); err != nil {
		t.Fatal(err)
	}
	tab := &domain.DocTab{DocID: "", Key: domain.DocRunbook, Body: "## Desplegar\n\nkubectl"}
	holder := f.page(t, "o1", "Nereus", "## Capas\n\nTres.", nil)
	tab.DocID = holder.DocID
	if err := f.db.Create(tab).Error; err != nil {
		t.Fatal(err)
	}
	sec := &domain.DocSection{OrgID: "o1", DocID: holder.DocID, PageID: &holder.ID, Heading: "Capas", Level: 2}
	if err := f.db.Create(sec).Error; err != nil {
		t.Fatal(err)
	}
	body := "[runbook](/tasks?doc=list:" + f.list.ID + "&tab=runbook) y " +
		"[capas](/tasks?doc=list:" + f.list.ID + "&page=" + holder.ID + "&section=" + sec.ID + ")"
	src := f.page(t, "o1", "Triton", body, nil)

	edges := func() map[domain.EntityKind]string {
		var rows []domain.GraphLink
		f.db.Where("from_id = ? AND source = ?", src.ID, domain.LinkSourceText).Find(&rows)
		out := map[domain.EntityKind]string{}
		for _, r := range rows {
			if _, dup := out[r.ToKind]; dup {
				t.Fatalf("two edges to a %s", r.ToKind)
			}
			out[r.ToKind] = r.ToID
		}
		return out
	}
	want := map[domain.EntityKind]string{domain.EntityTab: tab.ID, domain.EntitySection: sec.ID, domain.EntityPage: holder.ID}
	check := func(when string) {
		got := edges()
		if len(got) != len(want) {
			t.Fatalf("%s: edges %v", when, got)
		}
		for k, id := range want {
			if got[k] != id {
				t.Fatalf("%s: edge to the %s is %q, want %q", when, k, got[k], id)
			}
		}
	}
	check("on save")

	// The backfill from scratch writes the same, and twice changes nothing.
	f.db.Where("source = ?", domain.LinkSourceText).Delete(&domain.GraphLink{})
	BackfillGraphLinks(f.db)
	check("after the backfill")
	f.db.Where("version = ?", GraphLinksVersion).Delete(&GraphLinkBackfill{})
	BackfillGraphLinks(f.db)
	check("after the backfill ran twice")

	ns, _, err := NewGraphRepository(f.db).Neighbors("o1", domain.EntityTab, tab.ID)
	if err != nil {
		t.Fatal(err)
	}
	if len(ns) != 1 || ns[0].ID != src.ID || ns[0].Dir != domain.NeighborIn {
		t.Fatalf("the tab's neighbours: %+v", ns)
	}
}
