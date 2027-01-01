package http

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"slices"
	"sort"
	"strings"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Private groups (command-and-control-798), against the real router, the real
// middleware and a real Postgres with the schema the server boots with.

type groupWorld struct {
	t      *testing.T
	db     *gorm.DB
	r      *chi.Mux
	hub    *events.Hub
	tokens map[string]string
}

// Ana, Bea, Carla and Dani work in org-1. Eli is somewhere else. Root is a
// superadmin who also belongs to org-1, the closest anybody gets to a group
// without being in it.
func newGroupWorld(t *testing.T) *groupWorld {
	t.Helper()
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	t.Setenv("JWT_SECRET_ACCESS", "a-test")
	t.Setenv("JWT_SECRET_REFRESH", "r-test")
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
	const name = "cac_test_dm_group_routes"
	admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatal(err)
	}
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
		if a, _ := admin.DB(); a != nil {
			a.Close()
		}
	})
	if err := db.AutoMigrate(
		&domain.Organization{}, &domain.OrgMembership{}, &domain.User{}, &domain.Passkey{}, &domain.TaskSpace{},
		&domain.Notification{}, &domain.NotificationPrefs{}, &domain.UserEvent{}, &domain.UserEventHead{}, &domain.ChatMessage{}, &domain.ChatReaction{},
		&domain.DMConversation{}, &domain.DMMember{}, &domain.DMMessage{}, &domain.DMRead{}, &domain.DMAttachment{},
		&domain.Item{}, &domain.TaskList{}, &domain.TaskFolder{}, &domain.Note{}, &domain.Doc{}, &domain.DocTab{}, &domain.DocPage{},
		&domain.DocSection{}, &domain.Decision{}, &domain.Incident{}, &domain.RepoDoc{}, &domain.ItemComment{}, &domain.ReportProject{},
	); err != nil {
		t.Fatal(err)
	}
	w := &groupWorld{t: t, db: db, r: chi.NewRouter(), hub: events.NewHub(), tokens: map[string]string{}}
	for _, p := range []struct {
		id, org string
		super   bool
	}{
		{"ana", "org-1", false}, {"bea", "org-1", false}, {"carla", "org-1", false}, {"dani", "org-1", false},
		{"eli", "org-2", false}, {"root", "org-1", true},
	} {
		u := &domain.User{Username: p.id, Name: strings.ToUpper(p.id[:1]) + p.id[1:], Email: p.id + "@example.com", Password: "x", IsSuperadmin: p.super}
		u.ID = p.id
		w.must(db.Create(u).Error)
		w.must(db.Create(&domain.OrgMembership{OrgID: p.org, UserID: p.id, Role: domain.OrgRoleMember}).Error)
		pair, err := repository.GenerateTokens(p.id, p.id, p.super, []domain.OrgMembershipClaim{{OrgID: p.org, Role: domain.OrgRoleMember}})
		w.must(err)
		w.tokens[p.id] = pair.AccessToken
	}
	InitTaskRoutes(db, w.r, w.hub, nil, nil)
	InitNotificationRoutes(db, w.r, w.hub, nil)
	InitOrganizationRoutes(db, w.r, w.hub, nil)
	return w
}

func (w *groupWorld) must(err error) {
	w.t.Helper()
	if err != nil {
		w.t.Fatal(err)
	}
}

func (w *groupWorld) do(who, method, path, body string) (int, string) {
	w.t.Helper()
	var rd io.Reader
	if body != "" {
		rd = strings.NewReader(body)
	}
	req := httptest.NewRequest(method, path, rd)
	req.Header.Set("Authorization", "Bearer "+w.tokens[who])
	rec := httptest.NewRecorder()
	w.r.ServeHTTP(rec, req)
	return rec.Code, rec.Body.String()
}

// ok makes the call, requires a 2xx and reads `data` into out.
func (w *groupWorld) ok(who, method, path, body string, out any) {
	w.t.Helper()
	code, raw := w.do(who, method, path, body)
	if code/100 != 2 {
		w.t.Fatalf("%s %s %s → %d %s", who, method, path, code, raw)
	}
	if out != nil {
		w.must(json.Unmarshal([]byte(raw), &struct{ Data any }{out}))
	}
}

func (w *groupWorld) refused(who, method, path, body string, code int, tag string) {
	w.t.Helper()
	got, raw := w.do(who, method, path, body)
	var res struct{ Error string }
	_ = json.Unmarshal([]byte(raw), &res)
	if got != code || res.Error != tag {
		w.t.Errorf("%s %s %s → %d %s, want %d %s", who, method, path, got, raw, code, tag)
	}
}

func (w *groupWorld) group(who, name string, others ...string) domain.DMGroupInfo {
	w.t.Helper()
	ids, _ := json.Marshal(others)
	var g domain.DMGroupInfo
	w.ok(who, "POST", "/api/v1/dm/groups", fmt.Sprintf(`{"orgId":"org-1","name":%q,"userIds":%s}`, name, ids), &g)
	return g
}

func (w *groupWorld) say(who, conv, body, replyTo string) domain.DMMessage {
	w.t.Helper()
	var m domain.DMMessage
	w.ok(who, "POST", "/api/v1/dm/"+conv+"/messages", fmt.Sprintf(`{"body":%q,"replyToId":%q}`, body, replyTo), &m)
	return m
}

// read is how an app that knows the groups reads; `query` starts with &.
func (w *groupWorld) read(who, conv, query string) []domain.DMMessageResponse {
	w.t.Helper()
	var out []domain.DMMessageResponse
	w.ok(who, "GET", "/api/v1/dm/"+conv+"/messages?groups=1"+query, "", &out)
	return out
}

func (w *groupWorld) list(who, query string) map[string]domain.DMSummary {
	w.t.Helper()
	var rows []domain.DMSummary
	w.ok(who, "GET", "/api/v1/dm/"+query, "", &rows)
	out := map[string]domain.DMSummary{}
	for _, r := range rows {
		out[r.ConversationID] = r
	}
	return out
}

func (w *groupWorld) attach(conv, id, by string) string {
	w.t.Helper()
	a := &domain.DMAttachment{ConversationID: conv, Path: "k.zip", FileName: "a.zip", UploadedBy: by}
	a.ID = id
	w.must(w.db.Create(a).Error)
	return "/api/v1/dm/" + conv + "/attachments/" + id
}

// The store is off in the tests: 503 means the file was allowed and looked for.
func (w *groupWorld) opensFile(who, base string) bool {
	w.t.Helper()
	allowed := 0
	paths := []string{"/raw", "/zip", "/zip/entry?index=0"}
	for _, p := range paths {
		code, raw := w.do(who, "GET", base+p, "")
		switch code {
		case http.StatusServiceUnavailable:
			allowed++
		case http.StatusNotFound:
		default:
			w.t.Errorf("%s %s%s → %d %s", who, base, p, code, raw)
		}
	}
	if allowed != 0 && allowed != len(paths) {
		w.t.Errorf("%s: %d of %d ways into %s are open", who, allowed, len(paths), base)
	}
	return allowed > 0
}

func (w *groupWorld) finds(who, text, query string) []string {
	w.t.Helper()
	ids := []string{}
	for _, org := range []string{"", "&orgId=org-1"} {
		var res domain.SearchResults
		w.ok(who, "GET", "/api/v1/search/?q="+text+query+org, "", &res)
		for _, h := range res.DMs {
			ids = append(ids, h.ID)
		}
	}
	return ids
}

// hears collects what each person's stream receives while `act` runs.
func (w *groupWorld) hears(act func()) map[string][]events.Event {
	w.t.Helper()
	out := map[string][]events.Event{}
	chans := map[string]<-chan events.Event{}
	for who := range w.tokens {
		org := "org-1"
		if who == "eli" {
			org = "org-2"
		}
		ch, stop := w.hub.Subscribe(who, []string{org})
		if who == "root" {
			stop()
			ch, stop = w.hub.SubscribeAll(who)
		}
		defer stop()
		chans[who] = ch
	}
	act()
	// Publishing is synchronous, so what was sent is already in the channels.
	for who, ch := range chans {
		for len(ch) > 0 {
			out[who] = append(out[who], <-ch)
		}
	}
	return out
}

// toldTheyAreOut: `gone` hears that the group is not theirs, with its id and
// nothing else; `rest` that it changed; nobody else hears anything.
func (w *groupWorld) toldTheyAreOut(heard map[string][]events.Event, conv, gone string, rest ...string) {
	w.t.Helper()
	if got := who(heard); !slices.Equal(got, slices.Sorted(slices.Values(append(rest, gone)))) {
		w.t.Errorf("who hears that %s is out: %v", gone, got)
	}
	if e := heard[gone]; len(e) != 1 || e[0].Type != "dm-group:removed" || e[0].OrgID != "" ||
		fmt.Sprint(e[0].Data) != fmt.Sprint(map[string]any{"conversationId": conv}) {
		w.t.Errorf("%s, who is out, hears %+v", gone, e)
	}
	for _, p := range rest {
		if e := heard[p]; len(e) != 1 || e[0].Type != "dm-group:changed" {
			w.t.Errorf("%s, who stays, hears %+v", p, e)
		}
	}
}

func who[T any](m map[string][]T) []string {
	out := []string{}
	for k, v := range m {
		if len(v) > 0 {
			out = append(out, k)
		}
	}
	sort.Strings(out)
	return out
}

func (w *groupWorld) bell() map[string][]domain.Notification {
	w.t.Helper()
	var rows []domain.Notification
	w.must(w.db.Order("created_at").Find(&rows).Error)
	out := map[string][]domain.Notification{}
	for _, n := range rows {
		out[n.UserID] = append(out[n.UserID], n)
	}
	w.must(w.db.Exec("DELETE FROM notifications").Error)
	return out
}

// Every route under a conversation answers 404 to somebody who is not in the
// group: a colleague, somebody from another organization and a superadmin. The
// routes are walked from the router, so one added later without an entry here
// fails. A member gets something else from each, or the 404 would prove
// nothing.
func TestAGroupDoesNotExistForAnybodyOutside(t *testing.T) {
	w := newGroupWorld(t)
	bodies := map[string]string{
		"GET /messages": "", "POST /messages": `{"body":"hi"}`,
		"PATCH /messages/{messageId}": `{"body":"changed"}`, "DELETE /messages/{messageId}": "",
		"POST /messages/{messageId}/reactions": `{"emoji":"👍","on":true}`,
		"POST /read":                           "", "POST /attachments": "",
		"PATCH ": `{"name":"Other"}`, "GET /members": "", "POST /members": `{"userIds":["dani"]}`,
		"DELETE /members/{userId}": "", "POST /leave": "",
		"GET /attachments/{attachmentId}/raw": "", "GET /attachments/{attachmentId}/zip": "",
		"GET /attachments/{attachmentId}/zip/entry": "",
	}
	walked := 0
	w.must(chi.Walk(w.r, func(method, route string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		rest, under := strings.CutPrefix(route, "/api/v1/dm/{id}")
		if !under {
			return nil
		}
		rest = strings.TrimSuffix(rest, "/")
		body, known := bodies[method+" "+rest]
		if !known {
			t.Errorf("%s %s has no case here: say what it answers to somebody outside", method, route)
			return nil
		}
		walked++
		g := w.group("ana", "Plan", "bea")
		m := w.say("ana", g.ConversationID, "hello", "")
		w.attach(g.ConversationID, "att-"+g.ConversationID[:8], "ana")
		path := "/api/v1/dm/" + g.ConversationID + strings.NewReplacer(
			"{messageId}", m.ID, "{userId}", "bea", "{attachmentId}", "att-"+g.ConversationID[:8]).Replace(rest)
		for _, outsider := range []string{"carla", "eli", "root"} {
			w.refused(outsider, method, path, body, http.StatusNotFound, "not-found")
		}
		if code, raw := w.do("ana", method, path, body); code == http.StatusNotFound {
			t.Errorf("a member gets 404 from %s %s: %s", method, route, raw)
		}
		return nil
	}))
	if walked != len(bodies) {
		t.Errorf("walked %d routes of %d", walked, len(bodies))
	}

	g := w.group("ana", "Secret", "bea")
	w.say("ana", g.ConversationID, "pineapple", "")
	for _, outsider := range []string{"carla", "eli", "root"} {
		if rows := w.list(outsider, "?groups=1"); len(rows) != 0 {
			t.Errorf("%s lists groups they are not in: %v", outsider, rows)
		}
		if hits := w.finds(outsider, "pineapple", "&groups=1"); len(hits) != 0 {
			t.Errorf("%s finds what was said in it: %v", outsider, hits)
		}
	}
	if len(w.finds("bea", "pineapple", "&groups=1")) != 2 {
		t.Error("a member does not find it, so the search above proves nothing")
	}
}

// Somebody added later reads nothing from before, whichever way they ask.
func TestANewcomerSeesNothingFromBefore(t *testing.T) {
	w := newGroupWorld(t)
	g := w.group("ana", "Plan", "bea")
	conv := g.ConversationID
	before := w.say("ana", conv, "pineapple before", "")
	w.ok("bea", "POST", "/api/v1/dm/"+conv+"/messages/"+before.ID+"/reactions", `{"emoji":"👍","on":true}`, nil)
	oldFile := w.attach(conv, "att-old", "ana")
	withdrawn := w.say("ana", conv, "pineapple withdrawn", "")
	w.ok("ana", "DELETE", "/api/v1/dm/"+conv+"/messages/"+withdrawn.ID, "", nil)

	w.ok("bea", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["carla"]}`, nil)

	// The list: the row is there, with nothing of before in it.
	row, in := w.list("carla", "?groups=1")[conv]
	if !in || row.Unread != 0 || row.LastBody != "" || row.LastAuthorID != "" || row.LastAuthorName != "" {
		t.Errorf("the row of a newcomer carries the past: %+v", row)
	}
	if row.LastMessageAt == nil || row.LastMessageAt.Before(before.CreatedAt) {
		t.Errorf("last message at %v", row.LastMessageAt)
	}

	// The thread: only the line that says they joined, in every reading.
	future := time.Now().Add(time.Hour).UTC().Format(time.RFC3339Nano)
	for _, q := range []string{"", "&withTombstones=1", "&limit=200&before=" + future,
		"&before=" + before.CreatedAt.Add(time.Millisecond).UTC().Format(time.RFC3339Nano)} {
		for _, m := range w.read("carla", conv, q) {
			if m.Kind != domain.DMLineSystem || m.Event == nil || m.Event.Action != domain.DMGroupAdded {
				t.Errorf("with %q a newcomer reads %+v", q, m)
			}
		}
	}
	if got := w.read("carla", conv, ""); len(got) != 1 || got[0].Event.People[0] != (domain.DMGroupPerson{ID: "carla", Name: "Carla"}) || got[0].AuthorName != "Bea" {
		t.Errorf("the line that says who added whom: %+v", got)
	}

	if hits := w.finds("carla", "pineapple", "&groups=1"); len(hits) != 0 {
		t.Errorf("search reaches the past: %v", hits)
	}
	if w.opensFile("carla", oldFile) {
		t.Error("a file from before opens")
	}
	if !w.opensFile("ana", oldFile) {
		t.Error("the file does not open for anybody, so the line above proves nothing")
	}

	// Touching an old line by its id.
	w.refused("carla", "POST", "/api/v1/dm/"+conv+"/messages/"+before.ID+"/reactions", `{"emoji":"👍","on":true}`, 404, "not-found")
	w.refused("carla", "PATCH", "/api/v1/dm/"+conv+"/messages/"+before.ID, `{"body":"x"}`, 404, "not-found")
	w.refused("carla", "DELETE", "/api/v1/dm/"+conv+"/messages/"+before.ID, "", 404, "not-found")
	w.refused("carla", "POST", "/api/v1/dm/"+conv+"/messages", `{"body":"x","replyToId":"`+before.ID+`"}`, 400, "reply-elsewhere")

	// The quote of an old line: gone, with neither text nor author. Bea, who was
	// there, reads it.
	answer := w.say("bea", conv, "answering", before.ID)
	quote := func(who string) *domain.MessageQuote {
		for _, m := range w.read(who, conv, "") {
			if m.ID == answer.ID {
				return m.ReplyTo
			}
		}
		t.Fatalf("%s does not read the answer", who)
		return nil
	}
	if q := quote("carla"); q == nil || !q.Gone || q.Body != "" || q.AuthorName != "" || q.Agent != nil {
		t.Errorf("the quote shows a newcomer the past: %+v", q)
	}
	if q := quote("bea"); q == nil || q.Gone || q.Body != "pineapple before" || q.AuthorName != "Ana" {
		t.Errorf("the quote for somebody who was there: %+v", q)
	}

	// What is said from now on, they have: text, unread, search, file.
	after := w.say("ana", conv, "pineapple after", "")
	row = w.list("carla", "?groups=1")[conv]
	if row.Unread != 2 || row.LastBody != "pineapple after" || row.LastAuthorName != "Ana" || row.Name != "Plan" || row.MemberCount != 3 {
		t.Errorf("the row after two new lines: %+v", row)
	}
	if hits := w.finds("carla", "pineapple", "&groups=1"); !slices.Equal(hits, []string{after.ID, after.ID}) {
		t.Errorf("search after joining: %v", hits)
	}
	if !w.opensFile("carla", w.attach(conv, "att-new", "ana")) {
		t.Error("a file from after does not open")
	}

	// An event about an old line does not reach them either.
	heard := w.hears(func() {
		w.ok("ana", "PATCH", "/api/v1/dm/"+conv+"/messages/"+before.ID, `{"body":"pineapple edited"}`, nil)
		w.ok("ana", "POST", "/api/v1/dm/"+conv+"/messages/"+before.ID+"/reactions", `{"emoji":"🎉","on":true}`, nil)
		w.ok("ana", "DELETE", "/api/v1/dm/"+conv+"/messages/"+before.ID, "", nil)
	})
	if got := who(heard); !slices.Equal(got, []string{"bea"}) || len(heard["bea"]) != 3 {
		t.Errorf("who hears about an old line: %v", heard)
	}
	for _, n := range w.bell()["carla"] {
		if n.Kind == domain.MessageEditedDM {
			t.Errorf("a newcomer is told about an edit of an old line: %+v", n)
		}
	}
}

// A replica with its clock ahead dates a line in the future of the others.
// Joining right after it still does not show it.
func TestALineDatedAheadStaysBeforeTheJoin(t *testing.T) {
	w := newGroupWorld(t)
	conv := w.group("ana", "Plan", "bea").ConversationID
	m := w.say("ana", conv, "from the other replica", "")
	w.must(w.db.Exec(`UPDATE dm_messages SET created_at = now() + interval '3 seconds' WHERE id = ?`, m.ID).Error)
	w.ok("ana", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["carla"]}`, nil)
	if got := w.read("carla", conv, ""); len(got) != 1 || got[0].Kind != domain.DMLineSystem {
		t.Errorf("a newcomer reads %+v", got)
	}
	file := w.attach(conv, "att-ahead", "ana")
	w.must(w.db.Exec(`UPDATE dm_attachments SET created_at = now() + interval '9 seconds' WHERE id = 'att-ahead'`).Error)
	w.ok("ana", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["dani"]}`, nil)
	if w.opensFile("dani", file) {
		t.Error("a file from before opens")
	}

	// The same the other way: what is said after a join dated ahead is after it,
	// so the newcomer reads it, and it does not look edited.
	said := w.say("ana", conv, "after the join", "")
	got := w.read("dani", conv, "")
	if len(got) != 2 || got[1].ID != said.ID || !got[1].UpdatedAt.Equal(got[1].CreatedAt) {
		t.Errorf("a line written after the join: %+v", got)
	}
	att := &domain.DMAttachment{Path: "k.zip", FileName: "a.zip"}
	att.ID = "att-after"
	w.must(service.NewDMService(repository.NewDMRepository(w.db), nil).AddAttachment(conv, "ana", att))
	if !w.opensFile("dani", "/api/v1/dm/"+conv+"/attachments/att-after") {
		t.Error("a file uploaded after the join does not open")
	}
}

// Whoever leaves or is removed stops reading and stops being told at once, and
// coming back does not bring back what was said meanwhile or before.
func TestWhoeverLeftStopsReadingAndHearing(t *testing.T) {
	w := newGroupWorld(t)
	conv := w.group("ana", "Plan", "bea", "carla", "dani").ConversationID
	mine := w.say("bea", conv, "pineapple from bea", "")
	w.say("ana", conv, "pineapple from ana", "")
	file := w.attach(conv, "att-1", "ana")
	w.bell()

	w.ok("ana", "PATCH", "/api/v1/dm/"+conv, `{"name":"Plan A"}`, nil)
	left := w.hears(func() { w.ok("bea", "POST", "/api/v1/dm/"+conv+"/leave", "", nil) })
	w.toldTheyAreOut(left, conv, "bea", "ana", "carla", "dani")
	left = w.hears(func() { w.ok("ana", "DELETE", "/api/v1/dm/"+conv+"/members/carla", "", nil) })
	w.toldTheyAreOut(left, conv, "carla", "dani")

	for _, gone := range []string{"bea", "carla"} {
		w.refused(gone, "GET", "/api/v1/dm/"+conv+"/messages", "", 404, "not-found")
		w.refused(gone, "GET", "/api/v1/dm/"+conv+"/members", "", 404, "not-found")
		w.refused(gone, "POST", "/api/v1/dm/"+conv+"/messages", `{"body":"x"}`, 404, "not-found")
		if len(w.list(gone, "?groups=1")) != 0 || len(w.finds(gone, "pineapple", "&groups=1")) != 0 || w.opensFile(gone, file) {
			t.Errorf("%s left and still reaches the group", gone)
		}
	}
	w.refused("bea", "DELETE", "/api/v1/dm/"+conv+"/messages/"+mine.ID, "", 404, "not-found")

	heard := w.hears(func() {
		m := w.say("ana", conv, "without them", "")
		w.ok("ana", "PATCH", "/api/v1/dm/"+conv+"/messages/"+m.ID, `{"body":"still without them"}`, nil)
		w.ok("ana", "POST", "/api/v1/dm/"+conv+"/messages/"+m.ID+"/reactions", `{"emoji":"👍","on":true}`, nil)
		w.ok("ana", "POST", "/api/v1/dm/"+conv+"/read", "", nil)
		w.ok("ana", "PATCH", "/api/v1/dm/"+conv, `{"name":"Plan B"}`, nil)
	})
	if got := who(heard); !slices.Equal(got, []string{"dani"}) {
		t.Errorf("who hears after they left: %v", got)
	}
	if got := who(w.bell()); !slices.Equal(got, []string{"dani"}) {
		t.Errorf("whose bell rings after they left: %v", got)
	}

	// Back in: a new date, so neither the past nor their own line.
	w.ok("dani", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["bea"]}`, nil)
	if got := w.read("bea", conv, ""); len(got) != 1 || got[0].Kind != domain.DMLineSystem {
		t.Errorf("coming back brings the past: %+v", got)
	}
}

// Leaving the organization leaves its groups at once, even with an access
// token that still names it, and coming back to it does not put anybody back.
// The same for an account that is deleted.
func TestLeavingTheOrganizationLeavesItsGroups(t *testing.T) {
	w := newGroupWorld(t)
	conv := w.group("ana", "Plan", "bea", "carla").ConversationID
	w.say("bea", conv, "pineapple", "")

	// By any road, also one that does not know about groups.
	w.must(w.db.Exec(`DELETE FROM org_memberships WHERE user_id = 'carla'`).Error)
	defer func() {
		w.must(w.db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: "carla", Role: domain.OrgRoleMember}).Error)
		w.refused("carla", "GET", "/api/v1/dm/"+conv+"/messages", "", 404, "not-found")
	}()
	w.refused("carla", "GET", "/api/v1/dm/"+conv+"/messages", "", 404, "not-found")
	if len(w.list("carla", "?groups=1")) != 0 || len(w.finds("carla", "pineapple", "&groups=1")) != 0 {
		t.Error("outside the organization and still listing or finding")
	}
	heard := w.hears(func() { w.say("ana", conv, "hello", "") })
	if got := who(heard); !slices.Equal(got, []string{"bea"}) {
		t.Errorf("who hears: %v", got)
	}
	if n := w.list("bea", "?groups=1")[conv].MemberCount; n != 2 {
		t.Errorf("%d members counted", n)
	}

	// The creator leaves through the real route: the oldest member inherits.
	w.must(w.db.Exec(`UPDATE org_memberships SET role = 'admin' WHERE user_id = 'dani'`).Error)
	heard = w.hears(func() { w.ok("ana", "DELETE", "/api/v1/organizations/org-1/members/ana", "", nil) })
	heard["ana"] = slices.DeleteFunc(heard["ana"], func(e events.Event) bool { return e.Type == "org:membership" })
	w.toldTheyAreOut(heard, conv, "ana", "bea")
	w.refused("ana", "GET", "/api/v1/dm/"+conv+"/messages", "", 404, "not-found")
	w.must(w.db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: "ana", Role: domain.OrgRoleMember}).Error)
	w.refused("ana", "GET", "/api/v1/dm/"+conv+"/messages", "", 404, "not-found")
	var g domain.DMGroupInfo
	w.ok("bea", "GET", "/api/v1/dm/"+conv+"/members", "", &g)
	if len(g.Members) != 1 || g.Members[0].UserID != "bea" || !g.Members[0].Owner {
		t.Errorf("who is left: %+v", g.Members)
	}
	last := w.read("bea", conv, "")
	if ev := last[len(last)-1]; ev.Event == nil || ev.Event.Action != domain.DMGroupLeft || ev.AuthorUserID != "ana" {
		t.Errorf("no line says ana left: %+v", ev)
	}

	// Nobody left: the group stays, without readers.
	auth := service.NewAuthService(repository.NewAuthRepository(w.db)).WithHub(w.hub)
	w.toldTheyAreOut(w.hears(func() { w.must(auth.DeleteUser("bea")) }), conv, "bea")
	var members, lines int64
	w.db.Model(&domain.DMMember{}).Where("conversation_id = ?", conv).Count(&members)
	w.db.Model(&domain.DMMessage{}).Where("conversation_id = ?", conv).Count(&lines)
	if members != 0 || lines == 0 {
		t.Errorf("%d members and %d lines after the last one left", members, lines)
	}
}

// Any member adds and renames; only the owner removes somebody else. The owner
// is who created it and then the oldest one. Everybody has to be a colleague.
func TestWhoMayChangeAGroup(t *testing.T) {
	w := newGroupWorld(t)
	create := func(body string, code int, tag string) {
		t.Helper()
		w.refused("ana", "POST", "/api/v1/dm/groups", body, code, tag)
	}
	create(`{"orgId":"org-1","name":"x","userIds":["bea","eli"]}`, 403, "not-colleagues")
	create(`{"orgId":"org-2","name":"x","userIds":["eli"]}`, 403, "not-colleagues")
	create(`{"orgId":"org-1","name":"x","userIds":["ana"]}`, 400, "group-needs-people")
	create(`{"orgId":"org-1","name":"  ","userIds":["bea"]}`, 400, "group-needs-a-name")
	w.refused("root", "POST", "/api/v1/dm/groups", `{"orgId":"org-2","name":"x","userIds":["eli"]}`, 403, "not-colleagues")
	var n int64
	w.db.Model(&domain.DMConversation{}).Count(&n)
	if n != 0 {
		t.Fatalf("%d groups written by refused calls", n)
	}

	g := w.group("carla", " Plan ", "bea", "bea", "carla")
	base := "/api/v1/dm/" + g.ConversationID
	if g.Name != "Plan" || g.Kind != "group" || len(g.Members) != 2 || g.Members[0].UserID != "carla" || !g.Members[0].Owner || g.Members[1].Owner {
		t.Fatalf("as created: %+v", g)
	}
	w.ok("bea", "POST", base+"/members", `{"userIds":["ana","carla"]}`, &g)
	w.refused("bea", "POST", base+"/members", `{"userIds":["eli"]}`, 403, "not-colleagues")
	w.ok("bea", "PATCH", base, `{"name":"Plan B"}`, &g)
	w.ok("bea", "PATCH", base, `{"name":"Plan B"}`, nil)
	w.ok("bea", "POST", base+"/members", `{"userIds":["ana"]}`, nil)
	w.refused("bea", "PATCH", base, `{"name":" "}`, 400, "group-needs-a-name")
	if code, _ := w.do("carla", "PATCH", base, `{"name":"`+strings.Repeat("x", 81)+`"}`); code != 400 {
		t.Errorf("a name of 81 letters → %d", code)
	}
	w.refused("bea", "DELETE", base+"/members/ana", "", 403, "not-the-group-owner")
	w.refused("carla", "DELETE", base+"/members/dani", "", 404, "member-not-found")
	w.ok("carla", "POST", base+"/leave", "", nil)
	w.refused("ana", "DELETE", base+"/members/bea", "", 403, "not-the-group-owner")
	w.ok("bea", "DELETE", base+"/members/ana", "", &g)
	if len(g.Members) != 1 || !g.Members[0].Owner {
		t.Errorf("in the end: %+v", g.Members)
	}

	var said []string
	for _, m := range w.read("bea", g.ConversationID, "") {
		if m.Kind != "system" || m.Body != "" || m.Event == nil {
			t.Fatalf("not a system line: %+v", m)
		}
		names := []string{}
		for _, p := range m.Event.People {
			names = append(names, p.Name)
		}
		said = append(said, fmt.Sprintf("%s %s %s %s<%s", m.AuthorName, m.Event.Action, strings.Join(names, ","), m.Event.Name, m.Event.PreviousName))
	}
	want := []string{"Carla created Bea Plan<", "Bea added Ana <", "Bea renamed  Plan B<Plan", "Carla left  <", "Bea removed Ana <"}
	if !slices.Equal(said, want) {
		t.Errorf("the lines say %q, want %q", said, want)
	}

	// Nobody rewrites what cac wrote, and nobody quotes it.
	line := w.read("bea", g.ConversationID, "")[4].ID
	w.refused("bea", "PATCH", base+"/messages/"+line, `{"body":"x"}`, 403, "not-a-user-message")
	w.refused("bea", "DELETE", base+"/messages/"+line, "", 403, "not-a-user-message")
	w.refused("bea", "POST", base+"/messages", `{"body":"x","replyToId":"`+line+`"}`, 400, "reply-elsewhere")
}

// One event and one notice per member, addressed, never to whoever caused it
// and never with the text.
func TestAGroupTellsEachMemberOnce(t *testing.T) {
	w := newGroupWorld(t)
	var conv string
	heard := w.hears(func() { conv = w.group("ana", "Plan", "bea", "carla").ConversationID })
	if got := who(heard); !slices.Equal(got, []string{"bea", "carla"}) || heard["bea"][0].Type != "dm-group:changed" {
		t.Errorf("creating tells %v", heard)
	}
	var m domain.DMMessage
	heard = w.hears(func() { m = w.say("ana", conv, "pineapple", "") })
	heard2 := w.hears(func() {
		w.ok("bea", "POST", "/api/v1/dm/"+conv+"/messages/"+m.ID+"/reactions", `{"emoji":"👍","on":true}`, nil)
		w.ok("bea", "POST", "/api/v1/dm/"+conv+"/read", "", nil)
		w.ok("bea", "PATCH", "/api/v1/dm/"+conv, `{"name":"Plan B"}`, nil)
	})
	// Writing also marks as read, as in a pair: that is the second event.
	for _, p := range []string{"bea", "carla"} {
		if len(heard[p]) != 2 || heard[p][0].Type != "dm-group:message" || heard[p][1].Type != "dm-group:read" {
			t.Fatalf("%s hears %+v", p, heard[p])
		}
		data := heard[p][0].Data.(map[string]any)
		if data["conversationId"] != conv || data["messageId"] != m.ID || data["authorName"] != "Ana" || data["groupName"] != "Plan" || data["edited"] != false {
			t.Errorf("the event says %v", data)
		}
	}
	if got := who(heard); !slices.Equal(got, []string{"bea", "carla"}) {
		t.Errorf("who hears a message: %v", got)
	}
	var types []string
	for _, e := range heard2["carla"] {
		types = append(types, e.Type)
	}
	if got := who(heard2); !slices.Equal(got, []string{"ana", "carla"}) || !slices.Equal(types, []string{"dm-group:reaction", "dm-group:read", "dm-group:changed"}) {
		t.Errorf("who hears what bea did: %v, %v", got, types)
	}
	for _, all := range []map[string][]events.Event{heard, heard2} {
		raw, _ := json.Marshal(all)
		if strings.Contains(string(raw), "pineapple") {
			t.Errorf("the text travels in an event: %s", raw)
		}
	}
	bell := w.bell()
	if got := who(bell); !slices.Equal(got, []string{"bea", "carla"}) || len(bell["bea"]) != 1 {
		t.Fatalf("the bell: %+v", bell)
	}
	if n := bell["bea"][0]; n.Title != "Ana in Plan" || n.Body != "" || n.Link != "/dm?c="+conv || n.GroupLabel != "Plan" || n.GroupKey != "dm:"+conv {
		t.Errorf("the notice: %+v", n)
	}
}

// A client that does not say groups=1 never gets one: not in the list, not in
// its counts, not in the search, and no event of the family it knows.
func TestAnOldClientGetsNoGroups(t *testing.T) {
	w := newGroupWorld(t)
	var pair struct{ ID string }
	w.ok("ana", "POST", "/api/v1/dm/open", `{"orgId":"org-1","userId":"bea"}`, &pair)
	w.say("ana", pair.ID, "pineapple in the pair", "")
	var conv string
	heard := w.hears(func() {
		conv = w.group("ana", "Plan", "bea").ConversationID
		m := w.say("ana", conv, "pineapple in the group", "")
		w.ok("ana", "PATCH", "/api/v1/dm/"+conv+"/messages/"+m.ID, `{"body":"pineapple again"}`, nil)
		w.ok("ana", "POST", "/api/v1/dm/"+conv+"/messages/"+m.ID+"/reactions", `{"emoji":"👍","on":true}`, nil)
	})
	for _, e := range heard["bea"] {
		if strings.HasPrefix(e.Type, "dm:") || strings.HasPrefix(e.Type, "chat:") {
			t.Errorf("an installed app would take %s for a direct", e.Type)
		}
	}
	old := w.list("bea", "")
	if _, in := old[pair.ID]; len(old) != 1 || !in || old[pair.ID].Unread != 1 {
		t.Errorf("the list of an old client: %+v", old)
	}
	if got := w.list("bea", "?groups=1"); len(got) != 2 || got[conv].Unread != 1 {
		t.Errorf("the list of a new one: %+v", got)
	}
	// Opening a group from the bell: only what people wrote, also when the last
	// line is cac's and only one is asked for.
	w.ok("ana", "PATCH", "/api/v1/dm/"+conv, `{"name":"Plan B"}`, nil)
	for _, q := range []string{"?limit=1", "?limit=1&withTombstones=1"} {
		var lines []domain.DMMessageResponse
		w.ok("bea", "GET", "/api/v1/dm/"+conv+"/messages"+q, "", &lines)
		if len(lines) != 1 || lines[0].Kind != "" || lines[0].Body != "pineapple again" {
			t.Errorf("an old client reads %+v with %s", lines, q)
		}
	}
	if got := w.read("bea", conv, "&limit=1"); len(got) != 1 || got[0].Kind != domain.DMLineSystem {
		t.Errorf("a new one reads %+v", got)
	}
	if got := len(w.finds("bea", "pineapple", "")); got != 2 {
		t.Errorf("an old client finds %d, want the line of the pair in each of two searches", got)
	}
	if got := len(w.finds("bea", "pineapple", "&groups=1")); got != 4 {
		t.Errorf("a new one finds %d, want 4", got)
	}
}

// A pair keeps its exact shape: the same keys on the wire, the same events to
// the same people, no members.
func TestAPairStaysTheSame(t *testing.T) {
	w := newGroupWorld(t)
	keys := func(raw json.RawMessage) string {
		var m map[string]any
		w.must(json.Unmarshal(raw, &m))
		out := []string{}
		for k := range m {
			out = append(out, k)
		}
		sort.Strings(out)
		return strings.Join(out, " ")
	}
	var opened json.RawMessage
	w.ok("ana", "POST", "/api/v1/dm/open", `{"orgId":"org-1","userId":"bea"}`, &opened)
	if got := keys(opened); got != "createdAt id orgId updatedAt" {
		t.Errorf("open answers %s", got)
	}
	var c struct{ ID string }
	w.must(json.Unmarshal(opened, &c))
	base := "/api/v1/dm/" + c.ID
	var m domain.DMMessage
	heard := w.hears(func() {
		m = w.say("ana", c.ID, "hello", "")
		w.ok("ana", "POST", base+"/messages/"+m.ID+"/reactions", `{"emoji":"👍","on":true}`, nil)
	})
	var got []string
	for _, p := range who(heard) {
		for _, e := range heard[p] {
			got = append(got, p+" "+e.Type)
		}
	}
	if want := []string{"ana dm:reaction", "bea dm:message", "bea dm:read", "bea dm:reaction"}; !slices.Equal(got, want) {
		t.Errorf("events %v, want %v", got, want)
	}
	raw, _ := json.Marshal(heard["bea"][0].Data)
	if got := keys(raw); got != "actorId agentName authorName conversationId edited messageId" {
		t.Errorf("dm:message carries %s", got)
	}
	if n := w.bell()["bea"]; len(n) != 1 || n[0].Title != "Ana wrote to you" || n[0].GroupLabel != "Ana" {
		t.Errorf("the notice of a pair: %+v", n)
	}
	for _, q := range []string{"", "?groups=1"} {
		var rows []json.RawMessage
		w.ok("bea", "GET", "/api/v1/dm/"+q, "", &rows)
		if len(rows) != 1 || keys(rows[0]) != "conversationId lastAuthorId lastBody lastMessageAt name orgId otherReadAt unread userId username" {
			t.Errorf("the row of a pair: %s", rows)
		}
	}
	var lines []json.RawMessage
	w.ok("bea", "GET", base+"/messages", "", &lines)
	if len(lines) != 1 || keys(lines[0]) != "authorName authorUserId body conversationId createdAt id reactions updatedAt" {
		t.Errorf("a line of a pair: %s", lines)
	}
	for _, call := range [][3]string{
		{"PATCH", "", `{"name":"x"}`}, {"GET", "/members", ""}, {"POST", "/members", `{"userIds":["carla"]}`},
		{"DELETE", "/members/bea", ""}, {"POST", "/leave", ""},
	} {
		w.refused("ana", call[0], base+call[1], call[2], 400, "not-a-group")
	}
	var members int64
	w.db.Model(&domain.DMMember{}).Count(&members)
	if members != 0 {
		t.Errorf("a pair has %d rows in dm_members", members)
	}
}

// A personal token with chat:write writes in a group its person belongs to,
// and cannot make one or change who is in it.
func TestATokenWritesInAGroupButDoesNotChangeIt(t *testing.T) {
	w := newGroupWorld(t)
	conv := w.group("ana", "Plan", "bea").ConversationID
	foreign := w.group("bea", "Theirs", "carla").ConversationID
	middleware.UsePATAuthenticator(func(string) (*domain.ClaimsJWT, error) {
		return &domain.ClaimsJWT{UserID: "ana", Superadmin: true,
			Orgs:   []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}},
			Scopes: []string{domain.ScopeChatWrite, domain.ScopeChatManage, domain.ScopeTasksManage}}, nil
	})
	t.Cleanup(func() { middleware.UsePATAuthenticator(nil) })
	w.tokens["token"] = repository.PATPrefix + "x"
	defer delete(w.tokens, "token")

	w.ok("token", "POST", "/api/v1/dm/"+conv+"/messages", `{"body":"from an agent"}`, nil)
	w.refused("token", "POST", "/api/v1/dm/"+foreign+"/messages", `{"body":"x"}`, 404, "not-found")
	for _, call := range [][3]string{
		{"POST", "groups", `{"orgId":"org-1","name":"x","userIds":["bea"]}`}, {"PATCH", conv, `{"name":"x"}`},
		{"POST", conv + "/members", `{"userIds":["carla"]}`}, {"DELETE", conv + "/members/bea", ""}, {"POST", conv + "/leave", ""},
	} {
		w.refused("token", call[0], "/api/v1/dm/"+call[1], call[2], 403, "endpoint-not-scoped")
	}
}
