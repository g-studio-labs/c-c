package http_test

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"
	"gorm.io/gorm"

	adapterhttp "github.com/guz-studio/cac/backend/internal/adapters/http"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

type linkRig struct {
	t                     *testing.T
	db                    *gorm.DB
	url                   string
	member, viewer, other string
	org, space, list      string
	userID                string
	docs                  *repository.DocRepository
	tasks                 *repository.TaskRepository
}

func newLinkRig(t *testing.T) *linkRig {
	// Its own name: a background job can hold the previous one open.
	db := namedTaskDB(t, fmt.Sprintf("cac_test_task_links_%d", time.Now().UnixNano()))
	// Twice: the migration has to be safe to run again.
	for range 2 {
		if err := repository.EnsureTaskLinkIndex(db); err != nil {
			t.Fatal(err)
		}
	}
	r := chi.NewRouter()
	hub := events.NewHub()
	adapterhttp.InitTaskRoutes(db, r, hub, nil, nil)
	adapterhttp.InitReportRoutes(db, r, hub)
	srv := httptest.NewServer(r)
	t.Cleanup(srv.Close)
	rig := &linkRig{t: t, db: db, url: srv.URL, docs: repository.NewDocRepository(db), tasks: repository.NewTaskRepository(db)}
	org := &domain.Organization{Name: "Org One", Slug: "org-" + uuid.NewString()[:8]}
	org.ID = uuid.NewString()
	rig.org = org.ID
	rig.create(org)
	token := func(name, orgID string, role domain.OrgRole) (string, string) {
		u := &domain.User{Username: name, Name: name, Email: name + "@example.test", Password: "x"}
		u.ID = uuid.NewString()
		rig.create(u)
		rig.create(&domain.OrgMembership{OrgID: orgID, UserID: u.ID, Role: role})
		pair, err := repository.GenerateTokens(u.ID, name, false, []domain.OrgMembershipClaim{{OrgID: orgID, Role: role}})
		if err != nil {
			t.Fatal(err)
		}
		return pair.AccessToken, u.ID
	}
	rig.member, rig.userID = token("alice", org.ID, domain.OrgRoleMember)
	rig.viewer, _ = token("vera", org.ID, domain.OrgRoleViewer)
	foreign := &domain.Organization{Name: "Org Two", Slug: "org-" + uuid.NewString()[:8]}
	foreign.ID = uuid.NewString()
	rig.create(foreign)
	rig.other, _ = token("bob", foreign.ID, domain.OrgRoleMember)
	sp := &domain.TaskSpace{OrgID: org.ID, Name: "Platform", Key: "platform"}
	sp.ID = uuid.NewString()
	rig.create(sp)
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Backend"}
	l.ID = uuid.NewString()
	rig.create(l)
	rig.space, rig.list = sp.ID, l.ID
	return rig
}

func (r *linkRig) create(v any) {
	r.t.Helper()
	if err := r.db.Create(v).Error; err != nil {
		r.t.Fatal(err)
	}
}

func (r *linkRig) task(title string, parent *domain.Task) *domain.Task {
	r.t.Helper()
	task := &domain.Task{OrgID: r.org, ListID: r.list, SpaceID: r.space, Title: title,
		Status: domain.ReportPending, Visibility: domain.VisibilityInternal}
	task.ID = uuid.NewString()
	if parent != nil {
		task.ParentID = &parent.ID
	}
	if err := r.tasks.CreateTask(task, r.space); err != nil {
		r.t.Fatal(err)
	}
	return task
}

func (r *linkRig) page(title, body string) *domain.DocPage {
	r.t.Helper()
	p, err := r.docs.CreatePage(r.org, domain.DocOwnerSpace, r.space, domain.CreateDocPageRequest{Title: title, Body: body}, r.userID)
	if err != nil {
		r.t.Fatal(err)
	}
	return p
}

func (r *linkRig) save(p *domain.DocPage, title, body string) {
	r.t.Helper()
	if err := r.docs.SavePage(p, &title, &body, r.userID); err != nil {
		r.t.Fatal(err)
	}
}

func (r *linkRig) section(p *domain.DocPage, heading string) string {
	r.t.Helper()
	var s domain.DocSection
	if err := r.db.Where("page_id = ? AND heading = ?", p.ID, heading).First(&s).Error; err != nil {
		r.t.Fatal(err)
	}
	return s.ID
}

func (r *linkRig) call(method, path, token, body string) (int, string) {
	r.t.Helper()
	req, _ := http.NewRequest(method, r.url+path, strings.NewReader(body))
	req.Header.Set("Authorization", "Bearer "+token)
	req.Header.Set("Content-Type", "application/json")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		r.t.Fatal(err)
	}
	defer resp.Body.Close()
	b, _ := io.ReadAll(resp.Body)
	return resp.StatusCode, string(b)
}

func (r *linkRig) put(task *domain.Task, body string) domain.TaskDocLink {
	r.t.Helper()
	code, out := r.call(http.MethodPut, "/api/v1/tasks/"+task.ID+"/links", r.member, body)
	if code != http.StatusOK {
		r.t.Fatalf("PUT link → %d: %s", code, out)
	}
	var res struct{ Data domain.TaskDocLink }
	if err := json.Unmarshal([]byte(out), &res); err != nil {
		r.t.Fatal(err)
	}
	return res.Data
}

func (r *linkRig) links(task *domain.Task) []domain.TaskDocLink {
	r.t.Helper()
	code, out := r.call(http.MethodGet, "/api/v1/tasks/"+task.ID, r.member, "")
	if code != http.StatusOK {
		r.t.Fatalf("GET task → %d: %s", code, out)
	}
	var res struct{ Data domain.TaskDetail }
	if err := json.Unmarshal([]byte(out), &res); err != nil {
		r.t.Fatal(err)
	}
	return res.Data.Links
}

const linkBody = "## Overtime\n\nOver 8 hours is paid double.\n\n## Holidays\n\nThe office closes.\n"

func TestTypedTaskLinks(t *testing.T) {
	r := newLinkRig(t)
	page := r.page("Requirements", linkBody)
	overtime, holidays := r.section(page, "Overtime"), r.section(page, "Holidays")
	deliverable := r.task("Time clock", nil)
	sub := r.task("Overtime report", deliverable)

	link := r.put(deliverable, `{"rel":"satisfies","sectionId":"`+overtime+`"}`)
	if link.Rel != domain.RelSatisfies || link.PageID != page.ID || link.Heading != "Overtime" ||
		link.Title != "Requirements" || link.Changed || link.LinkedHash == "" ||
		!strings.Contains(link.URL, "&page="+page.ID+"&section="+overtime) {
		t.Fatalf("link: %+v", link)
	}

	t.Run("another section and renames do not mark it", func(t *testing.T) {
		r.save(page, "Requirements v2", strings.Replace(linkBody, "office closes", "office stays open", 1))
		if got := r.links(deliverable)[0]; got.Changed || got.Removed || got.Title != "Requirements v2" {
			t.Fatalf("after another section changed: %+v", got)
		}
		r.save(page, "Requirements v2", strings.Replace(linkBody, "## Overtime", "## Extra hours", 1))
		if got := r.links(deliverable)[0]; got.Changed || got.Removed || got.Heading != "Extra hours" {
			t.Fatalf("after renaming the heading: %+v", got)
		}
	})

	changed := strings.Replace(linkBody, "paid double", "paid triple", 1)
	r.save(page, "Requirements", changed)

	t.Run("its section changing marks it, a subtask inherits and can review", func(t *testing.T) {
		if got := r.links(deliverable)[0]; !got.Changed {
			t.Fatalf("not marked: %+v", got)
		}
		// Linking again, or changing the type, keeps the version that was read.
		if got := r.put(deliverable, `{"rel":"planned_in","sectionId":"`+overtime+`"}`); !got.Changed || got.ID != link.ID || got.Rel != domain.RelPlannedIn {
			t.Fatalf("retype: %+v", got)
		}
		r.put(deliverable, `{"rel":"satisfies","sectionId":"`+overtime+`"}`)
		got := r.links(sub)
		if len(got) != 1 || !got[0].Inherited || got[0].FromTaskID != deliverable.ID || got[0].FromTaskRef == "" || !got[0].Changed {
			t.Fatalf("inherited: %+v", got)
		}
		if code, out := r.call(http.MethodDelete, "/api/v1/tasks/"+sub.ID+"/links/"+link.ID, r.member, ""); code != http.StatusNotFound {
			t.Fatalf("deleting an inherited link → %d: %s", code, out)
		}
		if code, out := r.call(http.MethodPost, "/api/v1/tasks/"+sub.ID+"/links/"+link.ID+"/review", r.member, ""); code != http.StatusOK {
			t.Fatalf("review → %d: %s", code, out)
		}
		if got := r.links(deliverable)[0]; got.Changed || got.ReviewedBy != "alice" || got.ReviewedAt == nil {
			t.Fatalf("after review: %+v", got)
		}
	})

	t.Run("coverage says which sections nobody covers", func(t *testing.T) {
		r.put(sub, `{"rel":"documents","pageId":"`+page.ID+`"}`)
		code, out := r.call(http.MethodGet, "/api/v1/docs/space/"+r.space+"/pages/"+page.ID+"/coverage", r.viewer, "")
		if code != http.StatusOK {
			t.Fatalf("coverage → %d: %s", code, out)
		}
		var res struct{ Data domain.DocCoverage }
		if err := json.Unmarshal([]byte(out), &res); err != nil {
			t.Fatal(err)
		}
		c := res.Data
		if len(c.Tasks) != 1 || c.Tasks[0].TaskID != sub.ID || len(c.Sections) != 2 ||
			c.Sections[0].SectionID != overtime || len(c.Sections[0].Tasks) != 1 || c.Sections[0].Tasks[0].Ref == "" ||
			c.Sections[1].SectionID != holidays || len(c.Sections[1].Tasks) != 0 {
			t.Fatalf("coverage: %+v", c)
		}
	})

	t.Run("saving the task text keeps typed links", func(t *testing.T) {
		code, out := r.call(http.MethodPatch, "/api/v1/tasks/"+deliverable.ID, r.member, `{"description":"rewritten"}`)
		if code != http.StatusOK {
			t.Fatalf("PATCH → %d: %s", code, out)
		}
		if got := r.links(deliverable); len(got) != 1 {
			t.Fatalf("links after saving: %+v", got)
		}
	})

	t.Run("outsiders and viewers", func(t *testing.T) {
		body := `{"rel":"satisfies","sectionId":"` + holidays + `"}`
		for _, c := range []struct {
			method, path, token, body string
			want                      int
		}{
			{http.MethodPut, "/api/v1/tasks/" + deliverable.ID + "/links", r.other, body, http.StatusNotFound},
			{http.MethodPut, "/api/v1/tasks/" + deliverable.ID + "/links", r.viewer, body, http.StatusForbidden},
			{http.MethodGet, "/api/v1/tasks/" + deliverable.ID, r.other, "", http.StatusNotFound},
			{http.MethodGet, "/api/v1/docs/space/" + r.space + "/pages/" + page.ID + "/coverage", r.other, "", http.StatusNotFound},
		} {
			code, out := r.call(c.method, c.path, c.token, c.body)
			if code != c.want || strings.Contains(out, "Requirements") {
				t.Fatalf("%s %s → %d: %s", c.method, c.path, code, out)
			}
		}
		// A page of another organization cannot be linked, and is not named.
		foreign := &domain.TaskSpace{Name: "Secret"}
		foreign.ID = uuid.NewString()
		var org domain.Organization
		r.db.Where("name = ?", "Org Two").First(&org)
		foreign.OrgID = org.ID
		r.create(foreign)
		secret, err := r.docs.CreatePage(org.ID, domain.DocOwnerSpace, foreign.ID, domain.CreateDocPageRequest{Title: "Blueprint"}, r.userID)
		if err != nil {
			t.Fatal(err)
		}
		code, out := r.call(http.MethodPut, "/api/v1/tasks/"+deliverable.ID+"/links", r.member, `{"rel":"satisfies","pageId":"`+secret.ID+`"}`)
		if code != http.StatusBadRequest || strings.Contains(out, "Blueprint") {
			t.Fatalf("foreign page → %d: %s", code, out)
		}
	})

	t.Run("a removed section or page says so", func(t *testing.T) {
		r.save(page, "Requirements", "## Holidays\n\nThe office closes.\n")
		got := r.links(deliverable)
		if len(got) != 1 || !got[0].Removed || got[0].Changed || got[0].Heading != "Overtime" {
			t.Fatalf("removed section: %+v", got)
		}
		if code, out := r.call(http.MethodPost, "/api/v1/tasks/"+deliverable.ID+"/links/"+link.ID+"/review", r.member, ""); code != http.StatusConflict {
			t.Fatalf("review of a removed target → %d: %s", code, out)
		}
		if err := r.db.Delete(page).Error; err != nil {
			t.Fatal(err)
		}
		if got := r.links(sub); len(got) != 2 || !got[0].Removed || !got[1].Removed {
			t.Fatalf("removed page: %+v", got)
		}
		if err := r.db.Unscoped().Delete(page).Error; err != nil {
			t.Fatal(err)
		}
		if got := r.links(deliverable); len(got) != 1 || !got[0].Removed || got[0].Title != "Requirements v2" && got[0].Title != "Requirements" {
			t.Fatalf("hard-deleted page: %+v", got)
		}
		code, out := r.call(http.MethodDelete, "/api/v1/tasks/"+deliverable.ID+"/links/"+link.ID, r.member, "")
		if code != http.StatusOK || len(r.links(deliverable)) != 0 {
			t.Fatalf("delete → %d: %s", code, out)
		}
	})
}

// A task with 200 links opens in at most twice the time it took without them.
// What a task with many links costs is checked without a clock: as many queries
// as with one link, and no more text than the caps allow.
func TestTaskDetailWithTwoHundredLinks(t *testing.T) {
	r := newLinkRig(t)
	task := r.task("Big deliverable", nil)
	for i := range 20 {
		var body strings.Builder
		for j := range 10 {
			// The first section is short, so the budget is not spent on the first links.
			fmt.Fprintf(&body, "## Rule %d\n\n%s\n\n", j, strings.Repeat("Some requirement text. ", 1+j*20))
		}
		r.page(fmt.Sprintf("Requirements %d", i), body.String())
	}
	var ids []string
	r.db.Model(&domain.DocSection{}).Where("org_id = ?", r.org).Order("page_id, ordinal").Pluck("id", &ids)

	var queries atomic.Int64
	count := func(*gorm.DB) { queries.Add(1) }
	for _, err := range []error{
		r.db.Callback().Query().After("gorm:query").Register("count_query", count),
		r.db.Callback().Row().After("gorm:row").Register("count_row", count),
		r.db.Callback().Raw().After("gorm:raw").Register("count_raw", count),
	} {
		if err != nil {
			t.Fatal(err)
		}
	}
	open := func() int64 {
		r.links(task) // warms the section cache
		queries.Store(0)
		r.links(task)
		return queries.Load()
	}

	r.put(task, `{"rel":"satisfies","sectionId":"`+ids[0]+`"}`)
	one := open()
	for _, id := range ids[1:] {
		r.put(task, `{"rel":"satisfies","sectionId":"`+id+`"}`)
	}
	if many := open(); one == 0 || many != one {
		t.Errorf("queries: %d with one link, %d with 200", one, many)
	}

	code, out := r.call(http.MethodGet, "/api/v1/tasks/"+task.ID, r.member, "")
	var got struct {
		Data domain.TaskDetail `json:"data"`
	}
	if err := json.Unmarshal([]byte(out), &got); err != nil || code != http.StatusOK {
		t.Fatalf("get → %d: %v", code, err)
	}
	total, without := 0, 0
	for _, l := range got.Data.Links {
		n := len([]rune(l.Text))
		total += n
		if n == 0 {
			without++
		}
		if n > domain.RequirementTextMax {
			t.Errorf("%s: %d characters", l.Heading, n)
		}
	}
	if len(got.Data.Links) != 200 || total != domain.RequirementTextTotalMax {
		t.Errorf("%d links, %d characters", len(got.Data.Links), total)
	}
	if without == 0 || got.Data.RequirementsWithoutText != without {
		t.Errorf("%d without text, the answer says %d", without, got.Data.RequirementsWithoutText)
	}
}

func TestRequirementTextOnlyForTheTeam(t *testing.T) {
	r := newLinkRig(t)
	long := strings.Repeat("é", 2000)
	body := ""
	for i := range 6 {
		body += fmt.Sprintf("## Rule %d\n\nSecret rule %d. %s\n\n", i, i, long)
	}
	page := r.page("Requirements", body)
	task := r.task("Deliverable", nil)
	for i := range 6 {
		r.put(task, `{"rel":"satisfies","sectionId":"`+r.section(page, fmt.Sprintf("Rule %d", i))+`"}`)
	}
	r.put(task, `{"rel":"planned_in","pageId":"`+page.ID+`"}`)
	r.save(page, "Requirements", strings.Replace(body, "Secret rule 5.", "Secret rule five.", 1))

	links := r.links(task)
	total := 0
	for _, l := range links {
		n := len([]rune(l.Text))
		total += n
		switch {
		case l.Rel != domain.RelSatisfies:
			if l.Text != "" {
				t.Fatalf("a plan carries text: %+v", l)
			}
		case n > domain.RequirementTextMax || !l.TextTruncated:
			t.Fatalf("%s: %d characters, truncated %v", l.Heading, n, l.TextTruncated)
		case l.Heading == "Rule 5" && !strings.HasPrefix(l.Text, "Secret rule five."):
			t.Fatalf("the changed one goes first in the budget: %q", l.Text[:30])
		case l.Heading == "Rule 4" && l.Text != "":
			t.Fatal("the budget was already spent")
		}
	}
	if total != domain.RequirementTextTotalMax {
		t.Fatalf("total: %d", total)
	}

	// A client reads the task through the report facade: none of it shows.
	const key = "pk_client_link_test"
	project := &domain.ReportProject{OrgID: r.org, Name: "Acme", Slug: "acme", IsActive: true,
		IngestKeyHash: repository.HashIngestKey(key)}
	project.ID = uuid.NewString()
	r.create(project)
	r.db.Model(task).Updates(map[string]any{"project_id": project.ID, "visibility": domain.VisibilityPublic})
	req, _ := http.NewRequest(http.MethodGet, r.url+"/api/v1/reports/"+task.ID, nil)
	req.Header.Set("X-Ingest-Key", key)
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	out, _ := io.ReadAll(resp.Body)
	if resp.StatusCode != http.StatusOK {
		t.Fatalf("the client cannot read its own report: %d %s", resp.StatusCode, out)
	}
	if strings.Contains(string(out), "Secret rule") || strings.Contains(string(out), "Requirements") {
		t.Fatalf("leaked to the client: %s", out)
	}
}
