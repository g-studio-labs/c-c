package domain

import (
	"testing"
	"time"
)

func TestExtractSourceCitations(t *testing.T) {
	text := `
See [Auth spec](/tasks?doc=list:11111111-1111-1111-1111-111111111111&page=22222222-2222-2222-2222-222222222222#token-refresh).
Also https://cac.guz-studio.dev/app/tasks?doc=space:11111111-1111-1111-1111-111111111111&tab=runbook&section=Deploy%20Steps
and [Repo](/docs?repoDoc=33333333-3333-3333-3333-333333333333#rollback)
and [Section](/tasks?doc=list:11111111-1111-1111-1111-111111111111&section=44444444-4444-4444-4444-444444444444)
and [Decision](/tasks?decision=55555555-5555-5555-5555-555555555555).
`
	got := ExtractSourceCitations(text)
	if len(got.Pages) != 1 || got.Pages[0].PageID != "22222222-2222-2222-2222-222222222222" || got.Pages[0].Section != "token-refresh" {
		t.Fatalf("unexpected pages: %+v", got.Pages)
	}
	if len(got.Tabs) != 1 || got.Tabs[0].OwnerKind != DocOwnerSpace || got.Tabs[0].Key != DocRunbook || got.Tabs[0].Section != "Deploy Steps" {
		t.Fatalf("unexpected tabs: %+v", got.Tabs)
	}
	if len(got.RepoDocs) != 1 || got.RepoDocs[0].RepoDocID != "33333333-3333-3333-3333-333333333333" || got.RepoDocs[0].Section != "rollback" {
		t.Fatalf("unexpected repoDocs: %+v", got.RepoDocs)
	}
	if len(got.SectionIDs) != 1 || got.SectionIDs[0] != "44444444-4444-4444-4444-444444444444" {
		t.Fatalf("unexpected sectionIDs: %+v", got.SectionIDs)
	}
	if len(got.Decisions) != 1 || got.Decisions[0] != "55555555-5555-5555-5555-555555555555" {
		t.Fatalf("unexpected decisions: %+v", got.Decisions)
	}
}

func TestExtractSectionTextAndOutline(t *testing.T) {
	body := "# Intro\nHello\n## Token Refresh\nUse short-lived tokens.\n### Details\nRotate every hour.\n## Other\nIgnored"
	server := []DocSectionView{
		{ID: "sec-intro", Heading: "Intro", Level: 1, Index: 0},
		{ID: "sec-token", Heading: "Token Refresh", Level: 2, Index: 1},
	}

	outline := BuildSourceSectionOutline(body, server)
	if len(outline) != 4 {
		t.Fatalf("want 4 headings, got %d", len(outline))
	}
	if outline[1].ID != "sec-token" || outline[1].SectionHash == "" {
		t.Fatalf("unexpected outline[1]: %+v", outline[1])
	}

	h, text, ok := ExtractSectionText(body, "token-refresh", server)
	if !ok || h != "Token Refresh" {
		t.Fatalf("anchor match failed: ok=%v heading=%q", ok, h)
	}
	if text == "" || text == body {
		t.Fatalf("expected bounded section text, got %q", text)
	}

	h2, text2, ok2 := ExtractSectionText(body, "sec-token", server)
	if !ok2 || h2 != "Token Refresh" || text2 != text {
		t.Fatalf("section id match failed: ok=%v heading=%q", ok2, h2)
	}
}

func TestHasSourceChanged(t *testing.T) {
	t0 := time.Date(2026, 12, 1, 10, 0, 0, 0, time.UTC)
	t1 := t0.Add(time.Minute)

	if HasSourceChanged(t0, 2, "hash-a", &t0, nil, "p1") {
		t.Fatal("same timestamp should not be marked changed")
	}
	if !HasSourceChanged(t1, 2, "hash-a", &t0, nil, "p1") {
		t.Fatal("updated after since should be marked changed")
	}
	if HasSourceChanged(t0, 2, "hash-a", nil, map[string]string{"p1": "hash-a"}, "p1") {
		t.Fatal("matching bodyHash should not be marked changed")
	}
	if HasSourceChanged(t0, 2, "hash-a", nil, map[string]string{"p1": "2"}, "p1") {
		t.Fatal("matching version number should not be marked changed")
	}
	if !HasSourceChanged(t0, 3, "hash-b", nil, map[string]string{"p1": "hash-a"}, "p1") {
		t.Fatal("mismatched hash should be marked changed")
	}
}

func TestClipRunes(t *testing.T) {
	clipped, total, trunc := ClipRunes("áéíóú", 3)
	if !trunc || total != 5 || clipped != "áéí" {
		t.Fatalf("got (%q, %d, %v)", clipped, total, trunc)
	}
	clipped2, total2, trunc2 := ClipRunes("abc", 10)
	if trunc2 || total2 != 3 || clipped2 != "abc" {
		t.Fatalf("got (%q, %d, %v)", clipped2, total2, trunc2)
	}
}
