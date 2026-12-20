package service

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func TestBasecampCatchupServiceReadsOnlyAndClassifiesFullThreads(t *testing.T) {
	f := newBasecampFixture(t)
	if err := f.db.AutoMigrate(&domain.BasecampCatchup{}, &domain.DayBrief{}, &domain.ReportProject{}); err != nil {
		t.Fatal(err)
	}

	// Track every HTTP request sent to Basecamp to enforce strict read-only behavior.
	var mu sync.Mutex
	var methods []string
	origSrv := f.fake.srv
	proxy := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		methods = append(methods, r.Method+" "+r.URL.Path)
		mu.Unlock()
		req, err := http.NewRequestWithContext(r.Context(), r.Method, origSrv.URL+r.URL.RequestURI(), r.Body)
		if err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		req.Header = r.Header.Clone()
		res, err := http.DefaultClient.Do(req)
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		defer res.Body.Close()
		for k, vals := range res.Header {
			for _, v := range vals {
				w.Header().Add(k, v)
			}
		}
		w.WriteHeader(res.StatusCode)
		buf := make([]byte, 32*1024)
		for {
			n, rerr := res.Body.Read(buf)
			if n > 0 {
				_, _ = w.Write(buf[:n])
			}
			if rerr != nil {
				break
			}
		}
	}))
	t.Cleanup(proxy.Close)
	f.svc.cfg.APIURL = proxy.URL
	f.fake.mu.Lock()
	f.fake.listNextBase = proxy.URL
	f.fake.mu.Unlock()

	// Link a Basecamp space source so cursor advancement is verified.
	srcRepo := repository.NewSpaceSourceRepository(f.db)
	sources, err := srcRepo.Replace("org-1", "sp-1", []domain.SpaceSourceInput{
		{Role: domain.SourceTracker, System: domain.SystemBasecamp, Ref: fmt.Sprintf("https://3.basecamp.com/%d/projects/%d", bcAccount, bcProject), Note: "Project Alpha"},
	})
	if err != nil || len(sources) != 1 {
		t.Fatalf("Replace sources: %v %+v", err, sources)
	}

	// People: Dana (client), Evan (other client), Ana (matched team member).
	bcDana := domain.BasecampPersonWire{ID: 200, Name: "Dana Acme", EmailAddress: "dana@acme.test", AttachableSGID: "sgid-dana", Client: true, Company: &domain.BasecampCompany{ID: 2, Name: "Acme"}}
	bcEvan := domain.BasecampPersonWire{ID: 201, Name: "Evan Acme", EmailAddress: "evan@acme.test", AttachableSGID: "sgid-evan", Client: true, Company: &domain.BasecampCompany{ID: 2, Name: "Acme"}}

	f.fake.mu.Lock()
	f.fake.peopleJSON = `[
		{"id":101,"name":"Ana Bc","email_address":"ana@dwit.mx","attachable_sgid":"sgid-ana","company":{"id":1,"name":"DWIT"}},
		{"id":200,"name":"Dana Acme","email_address":"dana@acme.test","attachable_sgid":"sgid-dana","client":true,"company":{"id":2,"name":"Acme"}},
		{"id":201,"name":"Evan Acme","email_address":"evan@acme.test","attachable_sgid":"sgid-evan","client":true,"company":{"id":2,"name":"Acme"}}
	]`

	now := time.Date(2026, 11, 26, 15, 0, 0, 0, time.UTC) // 09:00 America/Mexico_City
	tClient := now.Add(-12 * time.Hour)
	tReply := now.Add(-2 * time.Hour)

	recURL := func(kind string, id int64) string {
		return fmt.Sprintf("https://3.basecamp.com/%d/buckets/%d/%s/%d", bcAccount, bcProject, kind, id)
	}

	// 1001: Urgent overdue to-do linked to existing cac task t-1 -> create_request.
	// 1002: Normal pending to-do with no cac task -> create_task.
	// 1003: Status note / FYI -> no_reply_needed.
	// 1004: Addressed to another client person (@Evan Acme) -> no_reply_needed.
	// 1005: Cross-thread reply -> answered in message 1099.
	f.fake.recordings["todos/1001"] = fmt.Sprintf(`{"id":1001,"title":"Fix checkout webhook timeout","app_url":%q,"due_on":"2026-11-25","completed":false,"status":"active","bucket":{"id":%d,"name":"Project Alpha"},"parent":{"id":10,"title":"Incidents","type":"Todolist"},"assignees":[{"id":101,"name":"Ana Bc","email_address":"ana@dwit.mx"}]}`, recURL("todos", 1001), bcProject)
	f.fake.recordings["recordings/1001/comments"] = fmt.Sprintf(`[{"id":9101,"created_at":%q,"content":"<div><bc-attachment sgid=\"sgid-ana\" content-type=\"application/vnd.basecamp.mention\"><figure><figcaption>Ana Bc</figcaption></figure></bc-attachment> urgent blocker in staging, please confirm fix</div>","app_url":%q,"creator":{"id":200,"name":"Dana Acme","client":true}}]`, tClient.Format(time.RFC3339), recURL("todos", 1001)+"#__recording_9101")

	f.fake.recordings["todos/1002"] = fmt.Sprintf(`{"id":1002,"title":"Add reference column to export","app_url":%q,"completed":false,"status":"active","bucket":{"id":%d,"name":"Project Alpha"},"parent":{"id":11,"title":"Backlog","type":"Todolist"}}`, recURL("todos", 1002), bcProject)
	f.fake.recordings["recordings/1002/comments"] = fmt.Sprintf(`[{"id":9102,"created_at":%q,"content":"<div>Can you add the invoice reference column to CSV export?</div>","app_url":%q,"creator":{"id":200,"name":"Dana Acme","client":true}}]`, tClient.Format(time.RFC3339), recURL("todos", 1002)+"#__recording_9102")

	f.fake.recordings["messages/1003"] = fmt.Sprintf(`{"id":1003,"title":"Staging QA update","app_url":%q,"created_at":%q,"content":"<div>Status update: we finished verifying sandbox keys, no action needed.</div>","bucket":{"id":%d,"name":"Project Alpha"},"creator":{"id":200,"name":"Dana Acme","client":true}}`, recURL("messages", 1003), tClient.Format(time.RFC3339), bcProject)
	f.fake.recordings["recordings/1003/comments"] = `[]`

	f.fake.recordings["todos/1004"] = fmt.Sprintf(`{"id":1004,"title":"Upload signed contract","app_url":%q,"completed":false,"status":"active","bucket":{"id":%d,"name":"Project Alpha"},"parent":{"id":12,"title":"Admin","type":"Todolist"}}`, recURL("todos", 1004), bcProject)
	f.fake.recordings["recordings/1004/comments"] = fmt.Sprintf(`[{"id":9104,"created_at":%q,"content":"<div><bc-attachment sgid=\"sgid-evan\" content-type=\"application/vnd.basecamp.mention\"><figure><figcaption>Evan Acme</figcaption></figure></bc-attachment> please upload the signed PO here by Friday.</div>","app_url":%q,"creator":{"id":200,"name":"Dana Acme","client":true}}]`, tClient.Format(time.RFC3339), recURL("todos", 1004)+"#__recording_9104")

	f.fake.recordings["todos/1005"] = fmt.Sprintf(`{"id":1005,"title":"SAML metadata destination","app_url":%q,"completed":false,"status":"active","bucket":{"id":%d,"name":"Project Alpha"},"parent":{"id":11,"title":"Backlog","type":"Todolist"}}`, recURL("todos", 1005), bcProject)
	f.fake.recordings["recordings/1005/comments"] = fmt.Sprintf(`[{"id":9105,"created_at":%q,"content":"<div>Where should we upload the SAML metadata XML?</div>","app_url":%q,"creator":{"id":200,"name":"Dana Acme","client":true}}]`, tClient.Format(time.RFC3339), recURL("todos", 1005)+"#__recording_9105")

	todoRef := func(kind string, id int64, title string) map[string]any {
		return map[string]any{"id": id, "title": title, "type": map[string]string{"todos": "Todo", "messages": "Message"}[kind], "app_url": recURL(kind, id)}
	}
	f.fake.listed["Comment"] = []map[string]any{
		bcItem("Comment", 9199, tReply.Format(time.RFC3339), bcAna, "Re: Release notes",
			fmt.Sprintf(`<div>Answered <a href="%s#__recording_9105">%s</a> — upload it in the admin portal.</div>`, recURL("todos", 1005), recURL("todos", 1005)),
			todoRef("messages", 1099, "Release notes")),
		bcItem("Comment", 9101, tClient.Format(time.RFC3339), bcDana, "Re: Fix checkout webhook timeout", "<div>urgent blocker</div>", todoRef("todos", 1001, "Fix checkout webhook timeout")),
		bcItem("Comment", 9102, tClient.Format(time.RFC3339), bcDana, "Re: Add reference column to export", "<div>Can you add the invoice reference column?</div>", todoRef("todos", 1002, "Add reference column to export")),
		bcItem("Comment", 9104, tClient.Format(time.RFC3339), bcDana, "Re: Upload signed contract", "<div>@Evan Acme please upload the signed PO</div>", todoRef("todos", 1004, "Upload signed contract")),
		bcItem("Comment", 9105, tClient.Format(time.RFC3339), bcDana, "Re: SAML metadata destination", "<div>Where should we upload the SAML metadata XML?</div>", todoRef("todos", 1005, "SAML metadata destination")),
	}
	f.fake.listed["Message"] = []map[string]any{
		bcItem("Message", 1003, tClient.Format(time.RFC3339), bcDana, "Staging QA update", "<div>Status update: we finished verifying sandbox keys, no action needed.</div>", nil),
	}
	// Seed a duplicate BasecampLink / task link for 1001 -> t-1.
	f.fake.mu.Unlock()

	if err := f.db.Create(&domain.BasecampLink{
		OrgID: "org-1", RecordingID: 1001, ItemID: "t-1", ProjectID: bcProject, AppURL: recURL("todos", 1001),
	}).Error; err != nil {
		t.Fatal(err)
	}
	// Also test deduplication by pre-seeding a duplicate recording/URL variant for 1002 if read via DB or second list:
	// Here 1002 is read once from Basecamp; let's also verify Evan exists in basecamp_people before catchup.
	if _, err := f.svc.repo.UpsertPerson("org-1", bcEvan); err != nil {
		t.Fatal(err)
	}

	svc := NewBasecampCatchupService(
		repository.NewBasecampCatchupRepository(f.db),
		f.svc.repo,
		srcRepo,
		f.svc,
	).WithClock(func() time.Time { return now })

	view, err := svc.RunSpaceCatchup(context.Background(), "sp-1", true)
	if err != nil {
		t.Fatalf("RunSpaceCatchup: %v", err)
	}

	// Verify 100% read-only HTTP calls to Basecamp (only GET).
	mu.Lock()
	for _, m := range methods {
		if !strings.HasPrefix(m, http.MethodGet+" ") {
			t.Fatalf("non-GET request sent to Basecamp: %s", m)
		}
	}
	if len(methods) == 0 {
		t.Fatal("expected Basecamp API GET requests, got 0")
	}
	mu.Unlock()

	if view.Summary.TotalCandidates != 5 || view.Summary.Pending != 2 || view.Summary.Answered != 1 || view.Summary.NoReplyNeeded != 2 {
		t.Fatalf("unexpected summary: %+v", view.Summary)
	}
	if len(view.Items) != 5 {
		t.Fatalf("len(view.Items) = %d, want 5", len(view.Items))
	}

	// Sorted by urgency: 1001 (urgent overdue) before 1002 (normal).
	if view.Items[0].RecordingID != 1001 || view.Items[0].Status != domain.CatchupStatusPending || view.Items[0].Urgency != domain.CatchupUrgencyUrgent || !view.Items[0].Overdue {
		t.Fatalf("first item = %+v, want urgent overdue 1001", view.Items[0])
	}
	if view.Items[0].ProposedAction == nil || view.Items[0].ProposedAction.Kind != domain.CatchupActionCreateRequest || view.Items[0].ProposedAction.TaskID != "t-1" {
		t.Fatalf("1001 proposal = %+v", view.Items[0].ProposedAction)
	}
	if view.Items[1].RecordingID != 1002 || view.Items[1].Status != domain.CatchupStatusPending || view.Items[1].ProposedAction == nil || view.Items[1].ProposedAction.Kind != domain.CatchupActionCreateTask {
		t.Fatalf("second item = %+v, want pending create_task 1002", view.Items[1])
	}
	if view.Items[2].RecordingID != 1005 || view.Items[2].Status != domain.CatchupStatusAnswered || view.Items[2].Reason != domain.CatchupReasonCrossThreadReply {
		t.Fatalf("third item = %+v, want cross_thread_reply 1005", view.Items[2])
	}

	// Verify source cursor advanced cleanly.
	updatedSources, err := srcRepo.List("sp-1")
	if err != nil || len(updatedSources) != 1 || updatedSources[0].LastSyncAt == nil {
		t.Fatalf("expected Basecamp source cursor updated, got %+v (%v)", updatedSources, err)
	}

	// Verify persisted snapshot can be read back by day.
	persisted, err := svc.GetSpaceCatchup("sp-1", "2026-11-26")
	if err != nil || persisted == nil || len(persisted.Items) != 5 {
		t.Fatalf("GetSpaceCatchup = %+v (%v)", persisted, err)
	}
}

func TestBasecampCatchupMorningClockAndBriefIntegration(t *testing.T) {
	f := newBasecampFixture(t)
	if err := f.db.AutoMigrate(&domain.BasecampCatchup{}, &domain.DayBrief{}, &domain.ReportProject{}, &domain.ItemBlock{}, &domain.WorkflowRun{}, &domain.TaskGitLink{}); err != nil {
		t.Fatal(err)
	}
	f.db.Model(&domain.Organization{}).Where("id = ?", "org-1").Update("daily_brief", true)
	f.db.Model(&domain.User{}).Where("id = ?", "u-ana").Update("timezone", "America/Mexico_City")

	// Seed two awaiting threads directly in DB (disconnected/no live API calls needed here):
	// 2001 is a real pending question, 2002 is an acknowledgment ("Gracias!").
	tOld := time.Date(2026, 11, 25, 16, 0, 0, 0, time.UTC)
	for _, th := range []domain.BasecampThread{
		{
			OrgID: "org-1", RecordingID: 2001, ProjectID: bcProject, Type: "Todo", Title: "Urgent DNS switch",
			AppURL: "https://3.basecamp.com/999/buckets/42/todos/2001", AwaitingReply: true, AwaitingSince: &tOld,
			LastExternalAt: &tOld, LastExternalName: "Dana Acme", LastExternalClient: true, LastExternalExcerpt: "Urgent: please confirm DNS cutover time?",
		},
		{
			OrgID: "org-1", RecordingID: 2002, ProjectID: bcProject, Type: "Todo", Title: "Logo upload",
			AppURL: "https://3.basecamp.com/999/buckets/42/todos/2002", AwaitingReply: true, AwaitingSince: &tOld,
			LastExternalAt: &tOld, LastExternalName: "Dana Acme", LastExternalClient: true, LastExternalExcerpt: "Gracias!",
		},
	} {
		if err := f.db.Create(&th).Error; err != nil {
			t.Fatal(err)
		}
	}

	var clock time.Time
	catchup := NewBasecampCatchupService(
		repository.NewBasecampCatchupRepository(f.db),
		f.svc.repo,
		repository.NewSpaceSourceRepository(f.db),
		nil,
	).WithClock(func() time.Time { return clock })

	briefs := NewBriefService(
		repository.NewBriefRepository(f.db),
		NewEventJournal(repository.NewUserEventRepository(f.db), nil),
	).WithClock(func() time.Time { return clock }).WithBeforeTick(catchup.MorningTick)

	// 1. Before 08:00 America/Mexico_City (07:59 CST = 13:59 UTC on Thursday 2026-11-26): does nothing.
	clock = time.Date(2026, 11, 26, 13, 59, 0, 0, time.UTC)
	if n, err := briefs.BriefTick(); err != nil || n != 0 {
		t.Fatalf("before 08:00 built %d briefs (%v)", n, err)
	}
	if got, _ := catchup.GetSpaceCatchup("sp-1", "2026-11-26"); got != nil {
		t.Fatalf("expected no catchup before 08:00, got %+v", got)
	}

	// 2. Weekend (Saturday 2026-11-28 09:00 CST = 15:00 UTC): does nothing.
	clock = time.Date(2026, 11, 28, 15, 0, 0, 0, time.UTC)
	if err := catchup.MorningTick(); err != nil {
		t.Fatal(err)
	}
	if got, _ := catchup.GetSpaceCatchup("sp-1", "2026-11-28"); got != nil {
		t.Fatalf("expected no catchup on weekend, got %+v", got)
	}

	// 3. Thursday 2026-11-26 09:00 CST = 15:00 UTC: builds catchup AND personal brief filtered by catchup!
	clock = time.Date(2026, 11, 26, 15, 0, 0, 0, time.UTC)
	if n, err := briefs.BriefTick(); err != nil || n == 0 {
		t.Fatalf("at 09:00 BriefTick built %d (%v)", n, err)
	}
	got, err := catchup.GetSpaceCatchup("sp-1", "2026-11-26")
	if err != nil || got == nil || got.Summary.Pending != 1 || got.Summary.NoReplyNeeded != 1 {
		t.Fatalf("catchup = %+v (%v)", got, err)
	}

	// Brief should only surface 2001 ("Urgent DNS switch"), excluding 2002 ("Gracias!").
	briefView, err := briefs.Get("u-ana", "2026-11-26", map[string]bool{"org-1": true})
	if err != nil || briefView == nil {
		t.Fatalf("briefs.Get = %v", err)
	}
	if len(briefView.Sections.BasecampTeam) != 1 || briefView.Sections.BasecampTeam[0].Title != "Urgent DNS switch" {
		t.Fatalf("expected brief BasecampTeam filtered to pending thread 2001, got %+v", briefView.Sections.BasecampTeam)
	}

	// Subsequent tick on the same morning does not create a duplicate row.
	var countBefore int64
	f.db.Model(&domain.BasecampCatchup{}).Count(&countBefore)
	if err := catchup.MorningTick(); err != nil {
		t.Fatal(err)
	}
	var countAfter int64
	f.db.Model(&domain.BasecampCatchup{}).Count(&countAfter)
	if countBefore != 1 || countAfter != 1 {
		t.Fatalf("expected 1 catchup row, before=%d after=%d", countBefore, countAfter)
	}
}

func TestBasecampCatchupDoesNotAdvanceCursorOnAPIError(t *testing.T) {
	f := newBasecampFixture(t)
	if err := f.db.AutoMigrate(&domain.BasecampCatchup{}, &domain.ReportProject{}); err != nil {
		t.Fatal(err)
	}
	srcRepo := repository.NewSpaceSourceRepository(f.db)
	sources, err := srcRepo.Replace("org-1", "sp-1", []domain.SpaceSourceInput{
		{Role: domain.SourceTracker, System: domain.SystemBasecamp, Ref: fmt.Sprintf("https://3.basecamp.com/%d/projects/%d", bcAccount, bcProject)},
	})
	if err != nil || len(sources) != 1 {
		t.Fatal(err)
	}

	f.fake.mu.Lock()
	f.fake.recordingsStatus = http.StatusInternalServerError
	f.fake.listed["Comment"] = []map[string]any{
		bcItem("Comment", 9201, "2026-11-26T10:00:00Z", bcClient, "Re: Broken", "<div>Still broken?</div>",
			map[string]any{"id": 3001, "title": "Broken", "type": "Todo", "app_url": bcURL("todos", 3001)}),
	}
	f.fake.mu.Unlock()

	svc := NewBasecampCatchupService(
		repository.NewBasecampCatchupRepository(f.db),
		f.svc.repo,
		srcRepo,
		f.svc,
	).WithClock(func() time.Time { return time.Date(2026, 11, 26, 15, 0, 0, 0, time.UTC) })

	view, err := svc.RunSpaceCatchup(context.Background(), "sp-1", true)
	if err != nil {
		t.Fatalf("RunSpaceCatchup returned fatal error instead of recording partial error: %v", err)
	}
	if len(view.Summary.Errors) == 0 {
		t.Fatalf("expected summary.Errors populated on Basecamp 500, got %+v", view.Summary)
	}

	after, _ := srcRepo.List("sp-1")
	if after[0].LastSyncAt != nil {
		t.Fatalf("expected source cursor NOT to advance on API errors, got %v", after[0].LastSyncAt)
	}

	// Silence unused encoding/json warning if any future refactor removes it.
	_ = json.Marshal
}
