package domain

import (
	"testing"
	"time"
)

func TestCanonicalBasecampThreadURL(t *testing.T) {
	cases := []struct {
		raw  string
		want string
	}{
		{"https://3.basecamp.com/999/buckets/42/todos/5001", "https://3.basecamp.com/999/buckets/42/todos/5001"},
		{"https://3.basecamp.com/999/buckets/42/todos/5001#__recording_9001", "https://3.basecamp.com/999/buckets/42/todos/5001"},
		{"https://3.basecamp.com/999/buckets/42/todos/5001.json?view=list", "https://3.basecamp.com/999/buckets/42/todos/5001"},
		{"https://3.Basecamp.com/999/buckets/42/todos/5001/", "https://3.basecamp.com/999/buckets/42/todos/5001"},
		{"javascript:alert(1)", ""},
		{"https://evil.example.com/999/buckets/42/todos/5001", ""},
	}
	for _, tc := range cases {
		if got := CanonicalBasecampThreadURL(tc.raw); got != tc.want {
			t.Errorf("CanonicalBasecampThreadURL(%q) = %q, want %q", tc.raw, got, tc.want)
		}
	}
}

func TestClassifyBasecampCatchupRulesAndSorting(t *testing.T) {
	loc := time.UTC
	day := time.Date(2026, 12, 10, 0, 0, 0, 0, time.UTC)

	teamAlice := BasecampCatchupPerson{PersonID: 101, SGID: "sgid-alice", Name: "Alice Team", Team: true, Matched: true, UserID: "u-alice"}
	teamBob := BasecampCatchupPerson{PersonID: 102, SGID: "sgid-bob", Name: "Bob Team", Team: true, Matched: true, UserID: "u-bob"}
	clientDana := BasecampCatchupPerson{PersonID: 201, SGID: "sgid-dana", Name: "Dana Acme", Client: true, External: true}
	clientEvan := BasecampCatchupPerson{PersonID: 202, SGID: "sgid-evan", Name: "Evan Acme", Client: true, External: true}

	t0 := time.Date(2026, 12, 8, 10, 0, 0, 0, time.UTC)
	t1 := time.Date(2026, 12, 9, 10, 0, 0, 0, time.UTC)
	t2 := time.Date(2026, 12, 9, 15, 0, 0, 0, time.UTC)

	threads := []BasecampCatchupThreadInput{
		// 1. Duplicate across two lists and URL variants -> deduplicated into one normal pending request with create_task.
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			ListNames:   []string{"Sprint 1"},
			RecordingID: 5001,
			Type:        "Recording",
			Title:       "CSV export columns",
			AppURL:      "https://3.basecamp.com/999/buckets/42/recordings/5001#__recording_8001",
			Entries: []BasecampCatchupEntry{
				{ID: 8001, CreatedAt: t1, Author: clientDana, Text: "Can you add the invoice reference column to the export?"},
			},
		},
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			ListNames:   []string{"Client Requests"},
			RecordingID: 5001,
			Type:        "Todo",
			Title:       "CSV export columns",
			AppURL:      "https://3.basecamp.com/999/buckets/42/todos/5001.json",
			Entries: []BasecampCatchupEntry{
				{ID: 8001, CreatedAt: t1, Author: clientDana, Text: "Can you add the invoice reference column to the export?"},
			},
		},
		// 2. Urgent overdue to-do linked to an existing cac task -> create_request, sorted first.
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			ListNames:   []string{"Incidents"},
			RecordingID: 5002,
			Type:        "Todo",
			Title:       "Checkout webhook timeout",
			AppURL:      "https://3.basecamp.com/999/buckets/42/todos/5002",
			DueOn:       "2026-12-09",
			TaskID:      "task-5002",
			TaskRef:     "alpha-12",
			Entries: []BasecampCatchupEntry{
				{ID: 8002, CreatedAt: t1, Author: clientDana, Text: "@Alice Team urgent blocker in staging, please confirm fix", Mentions: []BasecampCatchupPerson{teamAlice}},
			},
		},
		// 3. Status note / FYI -> no_reply_needed.
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			RecordingID: 5003,
			Type:        "Message",
			Title:       "Weekly staging check",
			AppURL:      "https://3.basecamp.com/999/buckets/42/messages/5003",
			Entries: []BasecampCatchupEntry{
				{ID: 8003, CreatedAt: t1, Author: clientDana, Text: "Status update: our QA team finished validating the sandbox keys, no action needed."},
			},
		},
		// 4. Ask addressed to another client person (no team mention) -> no_reply_needed (addressed_to_client).
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			RecordingID: 5004,
			Type:        "Todo",
			Title:       "Billing sign-off",
			AppURL:      "https://3.basecamp.com/999/buckets/42/todos/5004",
			Entries: []BasecampCatchupEntry{
				{ID: 8004, CreatedAt: t1, Author: clientDana, Text: "@Evan Acme please upload the signed PO here by Friday.", Mentions: []BasecampCatchupPerson{clientEvan}},
			},
		},
		// 5. Cross-thread reply -> answered (team answered in thread 5099 after client asked in 5005).
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			RecordingID: 5005,
			Type:        "Todo",
			Title:       "SSO metadata XML",
			AppURL:      "https://3.basecamp.com/999/buckets/42/todos/5005",
			Entries: []BasecampCatchupEntry{
				{ID: 8005, CreatedAt: t1, Author: clientDana, Text: "Where should we upload the SAML metadata XML?"},
			},
		},
		// 6. Earlier team reply in another thread BEFORE a new client question does NOT resolve 5006.
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			RecordingID: 5006,
			Type:        "Todo",
			Title:       "Webhook retry policy",
			AppURL:      "https://3.basecamp.com/999/buckets/42/todos/5006",
			Entries: []BasecampCatchupEntry{
				{ID: 8006, CreatedAt: t2, Author: clientDana, Text: "@Bob Team can you confirm the retry backoff by 2026-12-11?", Mentions: []BasecampCatchupPerson{teamBob}},
			},
		},
	}

	teamActivity := []BasecampCatchupTeamActivity{
		{
			RecordingID: 9001,
			ThreadID:    5099,
			ThreadTitle: "Release notes December",
			ThreadURL:   "https://3.basecamp.com/999/buckets/42/messages/5099",
			Author:      teamAlice,
			CreatedAt:   t2, // After t1!
			Text:        "Answered https://3.basecamp.com/999/buckets/42/todos/5005#__recording_8005 — please use the admin portal upload.",
		},
		{
			RecordingID: 9002,
			ThreadID:    5098,
			ThreadTitle: "Old notes",
			ThreadURL:   "https://3.basecamp.com/999/buckets/42/messages/5098",
			Author:      teamBob,
			CreatedAt:   t0, // Before t2!
			Text:        "Discussed https://3.basecamp.com/999/buckets/42/todos/5006 earlier.",
		},
	}

	summary, items := ClassifyBasecampCatchup(threads, teamActivity, day, loc)

	if summary.TotalCandidates != 6 {
		t.Fatalf("TotalCandidates = %d, want 6", summary.TotalCandidates)
	}
	if summary.Deduplicated != 1 {
		t.Fatalf("Deduplicated = %d, want 1", summary.Deduplicated)
	}
	if summary.Pending != 3 || summary.Answered != 1 || summary.NoReplyNeeded != 2 {
		t.Fatalf("unexpected summary counts: %+v", summary)
	}
	if len(items) != 6 {
		t.Fatalf("len(items) = %d, want 6", len(items))
	}

	// Pending items come first, sorted by urgency: 5002 (urgent/overdue) -> 5006 (high, due 2026-12-11) -> 5001 (normal).
	if items[0].RecordingID != 5002 || items[0].Status != CatchupStatusPending || items[0].Urgency != CatchupUrgencyUrgent || !items[0].Overdue {
		t.Fatalf("items[0] = %+v, want urgent overdue 5002", items[0])
	}
	if items[0].ProposedAction == nil || items[0].ProposedAction.Kind != CatchupActionCreateRequest || items[0].ProposedAction.TaskRef != "alpha-12" {
		t.Fatalf("items[0] proposal = %+v, want create_request for alpha-12", items[0].ProposedAction)
	}
	if items[0].AssigneeUserID != "u-alice" {
		t.Fatalf("items[0] assignee = %q, want u-alice", items[0].AssigneeUserID)
	}

	if items[1].RecordingID != 5006 || items[1].Status != CatchupStatusPending || items[1].Urgency != CatchupUrgencyHigh || items[1].DueOn != "2026-12-11" {
		t.Fatalf("items[1] = %+v, want high 5006 due 2026-12-11", items[1])
	}
	if items[1].AssigneeUserID != "u-bob" {
		t.Fatalf("items[1] assignee = %q, want u-bob", items[1].AssigneeUserID)
	}

	if items[2].RecordingID != 5001 || items[2].Status != CatchupStatusPending || items[2].Urgency != CatchupUrgencyNormal {
		t.Fatalf("items[2] = %+v, want normal 5001", items[2])
	}
	if items[2].CanonicalURL != "https://3.basecamp.com/999/buckets/42/todos/5001" {
		t.Fatalf("items[2] CanonicalURL = %q, want specific /todos/ URL", items[2].CanonicalURL)
	}
	if len(items[2].ListNames) != 2 || items[2].DuplicateCount != 1 {
		t.Fatalf("items[2] dedup metadata = lists:%v dups:%d", items[2].ListNames, items[2].DuplicateCount)
	}
	if items[2].ProposedAction == nil || items[2].ProposedAction.Kind != CatchupActionCreateTask {
		t.Fatalf("items[2] proposal = %+v, want create_task", items[2].ProposedAction)
	}

	// Answered item comes next: 5005 via cross-thread reply in 5099.
	if items[3].RecordingID != 5005 || items[3].Status != CatchupStatusAnswered || items[3].Reason != CatchupReasonCrossThreadReply {
		t.Fatalf("items[3] = %+v, want cross_thread_reply for 5005", items[3])
	}
	if items[3].AnsweredInURL != "https://3.basecamp.com/999/buckets/42/messages/5099" {
		t.Fatalf("items[3] AnsweredInURL = %q", items[3].AnsweredInURL)
	}

	// No-reply-needed items come last: 5003 (status_note) and 5004 (addressed_to_client).
	reasons := map[int64]string{items[4].RecordingID: items[4].Reason, items[5].RecordingID: items[5].Reason}
	if reasons[5003] != CatchupReasonStatusNote || reasons[5004] != CatchupReasonAddressedToClient {
		t.Fatalf("no_reply_needed reasons = %v", reasons)
	}
}

func TestClassifyBasecampCatchupOutboundCrossThreadAndEarlierClientQuestion(t *testing.T) {
	day := time.Date(2026, 12, 10, 0, 0, 0, 0, time.UTC)
	teamAlice := BasecampCatchupPerson{PersonID: 101, Name: "Alice Team", Team: true, Matched: true, UserID: "u-alice"}
	clientDana := BasecampCatchupPerson{PersonID: 201, Name: "Dana Acme", Client: true, External: true}
	t1 := time.Date(2026, 12, 9, 10, 0, 0, 0, time.UTC)
	t2 := time.Date(2026, 12, 9, 11, 0, 0, 0, time.UTC)
	t3 := time.Date(2026, 12, 9, 12, 0, 0, 0, time.UTC)

	threads := []BasecampCatchupThreadInput{
		// Outbound link from 6001 to 6002, and 6002 has a team reply after t1 -> 6001 is answered.
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			RecordingID: 6001,
			Type:        "Todo",
			Title:       "See design review",
			AppURL:      "https://3.basecamp.com/999/buckets/42/todos/6001",
			Entries: []BasecampCatchupEntry{
				{ID: 1, CreatedAt: t1, Author: clientDana, Text: "Posted our questions in https://3.basecamp.com/999/buckets/42/messages/6002"},
			},
		},
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			RecordingID: 6002,
			Type:        "Message",
			Title:       "Design review thread",
			AppURL:      "https://3.basecamp.com/999/buckets/42/messages/6002",
			Entries: []BasecampCatchupEntry{
				{ID: 2, CreatedAt: t1, Author: clientDana, Text: "Question about header spacing?"},
				{ID: 3, CreatedAt: t2, Author: teamAlice, Text: "Updated the spacing to 16px."},
			},
		},
		// Client asked a real question at t1, then appended an FYI screenshot at t3 (no team reply in between) -> still pending!
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			RecordingID: 6003,
			Type:        "Todo",
			Title:       "Login error",
			AppURL:      "https://3.basecamp.com/999/buckets/42/todos/6003",
			Entries: []BasecampCatchupEntry{
				{ID: 4, CreatedAt: t1, Author: clientDana, Text: "Why is SSO returning 403 for new users?"},
				{ID: 5, CreatedAt: t3, Author: clientDana, Text: "FYI attached the browser trace."},
			},
		},
		// Pure acknowledgment -> no_reply_needed (acknowledgment).
		{
			OrgID:       "org-acme",
			SpaceID:     "sp-alpha",
			ProjectID:   42,
			ProjectName: "Project Alpha",
			RecordingID: 6004,
			Type:        "Todo",
			Title:       "Deploy confirmation",
			AppURL:      "https://3.basecamp.com/999/buckets/42/todos/6004",
			Entries: []BasecampCatchupEntry{
				{ID: 6, CreatedAt: t1, Author: teamAlice, Text: "Deployed to production."},
				{ID: 7, CreatedAt: t2, Author: clientDana, Text: "@Alice Team gracias, perfecto!", Mentions: []BasecampCatchupPerson{teamAlice}},
			},
		},
	}

	_, items := ClassifyBasecampCatchup(threads, nil, day, time.UTC)
	byID := map[int64]BasecampCatchupItem{}
	for _, it := range items {
		byID[it.RecordingID] = it
	}
	if byID[6001].Status != CatchupStatusAnswered || byID[6001].Reason != CatchupReasonCrossThreadReply {
		t.Fatalf("6001 = %+v, want answered cross_thread_reply", byID[6001])
	}
	if byID[6003].Status != CatchupStatusPending || byID[6003].Reason != CatchupReasonPendingRequest {
		t.Fatalf("6003 = %+v, want pending because earlier question was unanswered", byID[6003])
	}
	if byID[6004].Status != CatchupStatusNoReplyNeeded || byID[6004].Reason != CatchupReasonAcknowledgment {
		t.Fatalf("6004 = %+v, want acknowledgment", byID[6004])
	}
}
