package service

import (
	"encoding/json"
	"errors"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func TestOutboundMessagesRequireApprovalAndBindToTask(t *testing.T) {
	f := newRequestFixture(t)
	// Ensure a user without a display name falls back to username via nombreVisible,
	// while Bea Gil uses her display name.
	noName := &domain.User{Username: "carl", Name: "", Password: "x"}
	noName.ID = "u-carl"
	if err := f.db.Create(noName).Error; err != nil {
		t.Fatal(err)
	}
	if err := f.db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: "u-carl", Role: domain.OrgRoleMember}).Error; err != nil {
		t.Fatal(err)
	}

	t0 := time.Date(2026, 12, 19, 10, 0, 0, 0, time.UTC)
	now := t0
	f.svc.now = func() time.Time { return now }

	// Two approve_message drafts + one open + one rejected + one withdrawn + one non-approve_message on it-1.
	first := f.create(t, "it-1", "u-ana", "bea", domain.ViaMCP, domain.RequestApproveMessage,
		`{"draft":"Original draft one","destination":"Basecamp thread","destinationUrl":"https://3.basecamp.com/1/buckets/2/messages/1"}`)
	second := f.create(t, "it-1", "u-ana", "carl", domain.ViaMCP, domain.RequestApproveMessage,
		`{"draft":"Draft two exact","destination":"Slack #ops"}`)
	openDraft := f.create(t, "it-1", "u-ana", "bea", domain.ViaMCP, domain.RequestApproveMessage,
		`{"draft":"Still open","destination":"Email"}`)
	rejected := f.create(t, "it-1", "u-ana", "bea", domain.ViaMCP, domain.RequestApproveMessage,
		`{"draft":"Do not send","destination":"Slack #general"}`)
	withdrawn := f.create(t, "it-1", "u-ana", "bea", domain.ViaMCP, domain.RequestApproveMessage,
		`{"draft":"Withdrawn draft","destination":"Basecamp"}`)
	decideReq := f.create(t, "it-1", "u-ana", "bea", domain.ViaMCP, domain.RequestDecide,
		`{"options":[{"label":"Yes","consequence":"go"},{"label":"No","consequence":"stop"}]}`)

	// Refuses recording delivery before approval or for non-approved/non-approve_message requests.
	if _, err := f.svc.Publish(f.find(t, openDraft.Code), "u-ana", "https://3.basecamp.com/1/buckets/2/messages/99"); !errors.Is(err, ErrRequestNotPublishable) {
		t.Fatalf("open draft must be refused: %v", err)
	}
	no := false
	if _, err := f.svc.Answer(f.find(t, rejected.Code), "u-bea", false, domain.RequestAnswer{Approved: &no, Reason: "wrong tone"}); err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Publish(f.find(t, rejected.Code), "u-ana", "https://3.basecamp.com/1/buckets/2/messages/99"); !errors.Is(err, ErrRequestNotPublishable) {
		t.Fatalf("rejected draft must be refused: %v", err)
	}
	if _, err := f.svc.Withdraw(f.find(t, withdrawn.Code), "u-ana"); err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Publish(f.find(t, withdrawn.Code), "u-ana", "https://3.basecamp.com/1/buckets/2/messages/99"); !errors.Is(err, ErrRequestNotPublishable) {
		t.Fatalf("withdrawn draft must be refused: %v", err)
	}
	if _, err := f.svc.Answer(f.find(t, decideReq.Code), "u-bea", false, domain.RequestAnswer{Option: "Yes"}); err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Publish(f.find(t, decideReq.Code), "u-ana", "https://3.basecamp.com/1/buckets/2/messages/99"); !errors.Is(err, ErrRequestNotPublishable) {
		t.Fatalf("non-approve_message request must be refused: %v", err)
	}

	// Approve both drafts: first is edited, second is approved verbatim.
	yes := true
	now = t0.Add(5 * time.Minute)
	if _, err := f.svc.Answer(f.find(t, first.Code), "u-bea", false, domain.RequestAnswer{
		Approved: &yes, FinalText: "Edited final text one",
	}); err != nil {
		t.Fatal(err)
	}
	now = t0.Add(10 * time.Minute)
	if _, err := f.svc.Answer(f.find(t, second.Code), "u-carl", true, domain.RequestAnswer{
		Approved: &yes,
	}); err != nil {
		t.Fatal(err)
	}

	// Invalid sentUrl is rejected even after approval.
	if _, err := f.svc.Publish(f.find(t, first.Code), "u-ana", "   "); !errors.Is(err, domain.ErrRequestBody) {
		t.Fatalf("blank url must fail validation: %v", err)
	}
	if _, err := f.svc.Publish(f.find(t, first.Code), "u-ana", "javascript:alert(1)"); !errors.Is(err, domain.ErrRequestBody) {
		t.Fatalf("javascript url must fail validation: %v", err)
	}

	// Record sentUrl for first only; second stays approved, pending send.
	now = t0.Add(15 * time.Minute)
	pub, err := f.svc.Publish(f.find(t, first.Code), "u-ana", "https://3.basecamp.com/1/buckets/2/messages/1#__recording_42")
	if err != nil {
		t.Fatal(err)
	}
	if pub.Published != "https://3.basecamp.com/1/buckets/2/messages/1#__recording_42" || pub.PublishedAt == nil || !pub.PublishedAt.Equal(now) {
		t.Fatalf("unexpected published view: %+v", pub)
	}

	tasks := NewTaskService(f.tasks, repository.NewReportRepository(f.db), repository.NewOrganizationRepository(f.db), nil)
	detail, err := tasks.Detail("it-1")
	if err != nil {
		t.Fatal(err)
	}
	if len(detail.OutboundMessages) != 2 {
		t.Fatalf("expected 2 outbound messages (open/rejected/withdrawn/decide excluded), got %d: %+v", len(detail.OutboundMessages), detail.OutboundMessages)
	}

	m0, m1 := detail.OutboundMessages[0], detail.OutboundMessages[1]
	if m0.RequestCode != first.Code || m0.Destination != "Basecamp thread" ||
		m0.DestinationURL != "https://3.basecamp.com/1/buckets/2/messages/1" ||
		m0.FinalText != "Edited final text one" || !m0.Edited ||
		m0.ApprovedByID != "u-bea" || m0.ApprovedBy != "Bea Gil" ||
		m0.ApprovedVia != domain.AnsweredViaApp ||
		m0.ApprovedAt == nil || !m0.ApprovedAt.Equal(t0.Add(5*time.Minute)) ||
		m0.SentURL != "https://3.basecamp.com/1/buckets/2/messages/1#__recording_42" ||
		m0.SentAt == nil || !m0.SentAt.Equal(t0.Add(15*time.Minute)) {
		t.Fatalf("first outbound message mismatch: %+v", m0)
	}
	if m1.RequestCode != second.Code || m1.Destination != "Slack #ops" ||
		m1.DestinationURL != "" || m1.FinalText != "Draft two exact" || m1.Edited ||
		m1.ApprovedByID != "u-carl" || m1.ApprovedBy != "carl" ||
		m1.ApprovedVia != domain.AnsweredViaSession ||
		m1.ApprovedAt == nil || !m1.ApprovedAt.Equal(t0.Add(10*time.Minute)) ||
		m1.SentURL != "" || m1.SentAt != nil {
		t.Fatalf("second outbound message mismatch: %+v", m1)
	}

	// Client/reporter public views must never expose internal outbound messages.
	if err := f.db.AutoMigrate(&domain.ReportImage{}); err != nil {
		t.Fatal(err)
	}
	proj := &domain.ReportProject{OrgID: "org-1", Name: "Client", Slug: "client", IngestKeyHash: []byte("hash-proj-1")}
	proj.ID = "proj-1"
	if err := f.db.Create(proj).Error; err != nil {
		t.Fatal(err)
	}
	if err := f.db.Model(&domain.Item{}).Where("id = ?", "it-1").Updates(map[string]any{
		"project_id": "proj-1", "visibility": domain.VisibilityPublic,
	}).Error; err != nil {
		t.Fatal(err)
	}
	reportSvc := NewReportService(repository.NewReportRepository(f.db), repository.NewOrganizationRepository(f.db),
		repository.NewAuthRepository(f.db), nil, nil, nil)
	tenantView, err := reportSvc.Detail("it-1", false)
	if err != nil {
		t.Fatal(err)
	}
	tenantJSON, _ := json.Marshal(tenantView)
	if strings.Contains(string(tenantJSON), "Edited final text one") || strings.Contains(string(tenantJSON), "outboundMessages") {
		t.Fatalf("tenant report detail leaked outbound message: %s", tenantJSON)
	}
	repView, err := reportSvc.ReporterView("it-1")
	if err != nil {
		t.Fatal(err)
	}
	repJSON, _ := json.Marshal(repView)
	if strings.Contains(string(repJSON), "Edited final text one") || strings.Contains(string(repJSON), "outboundMessages") {
		t.Fatalf("reporter view leaked outbound message: %s", repJSON)
	}

	// Legacy DB rows with unsafe URLs are sanitized to empty on TaskDetail.
	unsafeBody, _ := json.Marshal(domain.RequestBody{
		Draft: "Legacy draft", Destination: "Basecamp", DestinationURL: "javascript:alert(1)",
	})
	unsafeAns, _ := json.Marshal(domain.RequestAnswer{Approved: &yes, FinalText: "Legacy approved"})
	legacy := &domain.Request{
		OrgID: "org-1", TaskID: "it-2", Kind: domain.RequestApproveMessage,
		Summary: "Legacy", Body: unsafeBody, Version: 1,
		RequestedOfID: "u-bea", RequestedByID: "u-ana",
		Status: domain.RequestAnswered, Answer: unsafeAns,
		AnsweredByID: "u-bea", AnsweredAt: &t0, AnsweredVia: domain.AnsweredViaApp,
		PublishedURL: "data:text/html,<script>alert(1)</script>", PublishedAt: &t0,
	}
	if err := f.svc.repo.Create(legacy); err != nil {
		t.Fatal(err)
	}
	legacyDetail, err := tasks.Detail("it-2")
	if err != nil {
		t.Fatal(err)
	}
	if len(legacyDetail.OutboundMessages) != 1 || legacyDetail.OutboundMessages[0].DestinationURL != "" || legacyDetail.OutboundMessages[0].SentURL != "" {
		t.Fatalf("unsafe legacy URLs must be cleared: %+v", legacyDetail.OutboundMessages)
	}
}
