package service

import (
	"encoding/base64"
	"encoding/json"
	"errors"
	"strconv"
	"strings"
	"testing"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

const cerebroTestSecret = "invented-secret-for-tests-0123456789abcdef"

type cerebroFixture struct {
	db      *gorm.DB
	svc     *CerebroNoticeService
	now     time.Time
	source  string
	journal *EventJournal
}

func newCerebroFixture(t *testing.T) *cerebroFixture {
	t.Helper()
	t.Setenv("REPORTS_KEK", base64.StdEncoding.EncodeToString([]byte("0123456789abcdef0123456789abcdef")))
	db := sourcesDB(t)
	if err := db.AutoMigrate(&domain.Organization{}, &domain.OrgMembership{}, &domain.SpaceMute{}, &domain.UserEvent{},
		&domain.UserEventHead{}, &domain.CerebroHook{}); err != nil {
		t.Fatal(err)
	}
	f := &cerebroFixture{db: db, now: time.Date(2026, 12, 9, 10, 0, 0, 0, time.UTC), source: "src-cerebro"}
	for _, u := range []string{"u-ana", "u-bea", "u-cris"} {
		mustCreate(t, db, &domain.OrgMembership{OrgID: "org-1", UserID: u, Role: domain.OrgRoleMember})
	}
	mustCreate(t, db, &domain.OrgMembership{OrgID: "org-2", UserID: "u-other", Role: domain.OrgRoleMember})
	// Cris muted the space: the exception list, not a follower table.
	mustCreate(t, db, &domain.SpaceMute{SpaceID: "sp-1", UserID: "u-cris"})
	mustCreate(t, db, &domain.SpaceSource{ID: f.source, OrgID: "org-1", SpaceID: "sp-1", Role: domain.SourceKnowledge,
		System: domain.SystemCerebro, Ref: "acme-test"})
	f.journal = NewEventJournal(repository.NewUserEventRepository(db), nil)
	f.svc = NewCerebroNoticeService(repository.NewCerebroRepository(db), f.journal)
	f.svc.now = func() time.Time { return f.now }
	if err := f.svc.SetSecret(f.source, cerebroTestSecret); err != nil {
		t.Fatal(err)
	}
	return f
}

func (f *cerebroFixture) send(secret string, n domain.CerebroNotice) error {
	body, _ := json.Marshal(n)
	ts := strconv.FormatInt(f.now.Unix(), 10)
	return f.svc.HandleNotice(f.source, ts, domain.SignCerebroNotice(secret, ts, body), body)
}

func (f *cerebroFixture) events(t *testing.T, user string) []domain.EventEnvelope {
	t.Helper()
	var rows []domain.UserEvent
	if err := f.db.Where("user_id = ?", user).Order("seq").Find(&rows).Error; err != nil {
		t.Fatal(err)
	}
	out := make([]domain.EventEnvelope, 0, len(rows))
	for _, r := range rows {
		out = append(out, r.Envelope())
	}
	return out
}

func okNotice() domain.CerebroNotice {
	return domain.CerebroNotice{V: 1, Tenant: "acme-test", FromCursor: 101, ToCursor: 120,
		Counts: map[string]int{"document": 12, "proposal": 2}, SentAt: time.Date(2026, 12, 9, 10, 0, 0, 0, time.UTC)}
}

// A signed notice leaves ONE cerebro:changed in the journal of each person who
// follows the space (members of the org that did not mute it), whatever the
// number of documents it counts, and only counts: no text of the knowledge base.
//
// Breakages it catches: one event per document instead of per delivery; writing
// to the journal of a member who muted the space or of another organization;
// letting content-bearing fields into the event; losing the counts or the cursor.
func TestASignedNoticeLeavesOneChangedEventForEachFollower(t *testing.T) {
	f := newCerebroFixture(t)
	n := okNotice()
	n.Counts = map[string]int{"document": 1000}
	n.ToCursor = 1100
	if err := f.send(cerebroTestSecret, n); err != nil {
		t.Fatal(err)
	}
	for _, u := range []string{"u-ana", "u-bea"} {
		evs := f.events(t, u)
		if len(evs) != 1 || evs[0].Type != domain.UserEventCerebroChanged {
			t.Fatalf("%s: %+v", u, evs)
		}
		var data map[string]any
		_ = json.Unmarshal(evs[0].Data, &data)
		if data["tenant"] != "acme-test" || data["toCursor"].(float64) != 1100 || data["fromCursor"].(float64) != 101 ||
			data["spaceId"] != "sp-1" || data["sourceId"] != f.source || data["counts"].(map[string]any)["document"].(float64) != 1000 {
			t.Fatalf("data: %s", evs[0].Data)
		}
		if evs[0].OrgID != "org-1" || evs[0].Mine || evs[0].Key != "cerebro:src-cerebro:1100" {
			t.Fatalf("envelope: %+v", evs[0])
		}
	}
	for _, u := range []string{"u-cris", "u-other"} {
		if evs := f.events(t, u); len(evs) != 0 {
			t.Fatalf("%s should have nothing: %+v", u, evs)
		}
	}
}

// The same notice delivered again (a retry after a lost answer) writes nothing
// new; a later notice (another toCursor) does.
//
// Breakage it catches: a key that does not include toCursor, or no key at all.
func TestARepeatedNoticeWritesNothingNew(t *testing.T) {
	f := newCerebroFixture(t)
	for i := 0; i < 3; i++ {
		if err := f.send(cerebroTestSecret, okNotice()); err != nil {
			t.Fatal(err)
		}
	}
	if n := len(f.events(t, "u-ana")); n != 1 {
		t.Fatalf("after three deliveries of one notice: %d events", n)
	}
	next := okNotice()
	next.FromCursor, next.ToCursor = 121, 130
	if err := f.send(cerebroTestSecret, next); err != nil {
		t.Fatal(err)
	}
	if n := len(f.events(t, "u-ana")); n != 2 {
		t.Fatalf("a later notice: %d events", n)
	}
}

// Approved specs leave one cerebro:spec-approved each, once per id and version.
//
// Breakage it catches: no event for specs; one for the whole list; the version
// left out of the key (a new version of the same spec would be dropped).
func TestEachApprovedSpecLeavesItsOwnEventOncePerVersion(t *testing.T) {
	f := newCerebroFixture(t)
	n := okNotice()
	n.Counts = nil
	n.SpecsApproved = []domain.CerebroSpecRef{{ID: "SPEC-XX-0001", Version: 1}, {ID: "SPEC-XX-0002", Version: 1}}
	for i := 0; i < 2; i++ {
		if err := f.send(cerebroTestSecret, n); err != nil {
			t.Fatal(err)
		}
	}
	var specs int
	for _, e := range f.events(t, "u-ana") {
		if e.Type == domain.UserEventCerebroSpecApproved {
			specs++
		}
	}
	if specs != 2 {
		t.Fatalf("two specs delivered twice: %d spec events", specs)
	}
	n.ToCursor = 125
	n.SpecsApproved = []domain.CerebroSpecRef{{ID: "SPEC-XX-0001", Version: 2}}
	if err := f.send(cerebroTestSecret, n); err != nil {
		t.Fatal(err)
	}
	specs = 0
	for _, e := range f.events(t, "u-ana") {
		if e.Type == domain.UserEventCerebroSpecApproved {
			specs++
		}
	}
	if specs != 3 {
		t.Fatalf("a new version of an approved spec: %d spec events", specs)
	}
}

// A notice with a bad signature, an old or future timestamp, another tenant, or
// an unknown or secretless source is rejected and writes nothing.
//
// Breakages it catches: not checking the signature; checking it over the body
// without the timestamp (a replay with a new timestamp passes); a replay window
// that accepts old timestamps or only rejects old ones and not future ones;
// taking the tenant from the body without comparing it with the source.
func TestABadNoticeIsRejectedAndWritesNothing(t *testing.T) {
	f := newCerebroFixture(t)
	body, _ := json.Marshal(okNotice())
	ts := strconv.FormatInt(f.now.Unix(), 10)
	good := domain.SignCerebroNotice(cerebroTestSecret, ts, body)

	cases := []struct {
		name string
		src  string
		ts   string
		sig  string
		body []byte
		want error
	}{
		{"wrong secret", f.source, ts, domain.SignCerebroNotice("another-secret-0123456789abcdef0123", ts, body), body, domain.ErrCerebroSignature},
		{"empty signature", f.source, ts, "", body, domain.ErrCerebroSignature},
		{"signature without the timestamp", f.source, strconv.FormatInt(f.now.Unix()+1, 10), good, body, domain.ErrCerebroSignature},
		{"body changed", f.source, ts, good, append([]byte(" "), body...), domain.ErrCerebroSignature},
		{"six minutes old", f.source, strconv.FormatInt(f.now.Add(-6*time.Minute).Unix(), 10),
			domain.SignCerebroNotice(cerebroTestSecret, strconv.FormatInt(f.now.Add(-6*time.Minute).Unix(), 10), body), body, domain.ErrCerebroStale},
		{"six minutes ahead", f.source, strconv.FormatInt(f.now.Add(6*time.Minute).Unix(), 10),
			domain.SignCerebroNotice(cerebroTestSecret, strconv.FormatInt(f.now.Add(6*time.Minute).Unix(), 10), body), body, domain.ErrCerebroStale},
		{"timestamp not a number", f.source, "yesterday", good, body, domain.ErrCerebroStale},
		{"unknown source", "nope", ts, good, body, domain.ErrCerebroNoSource},
	}
	for _, c := range cases {
		if err := f.svc.HandleNotice(c.src, c.ts, c.sig, c.body); !errors.Is(err, c.want) {
			t.Errorf("%s: got %v, want %v", c.name, err, c.want)
		}
	}
	other := okNotice()
	other.Tenant = "another-tenant"
	if err := f.send(cerebroTestSecret, other); !errors.Is(err, domain.ErrCerebroBody) {
		t.Errorf("another tenant: %v", err)
	}
	// Well signed but not a valid notice.
	for name, n := range map[string]domain.CerebroNotice{
		"cursors backwards": {V: 1, Tenant: "acme-test", FromCursor: 9, ToCursor: 3},
		"unknown kind":      {V: 1, Tenant: "acme-test", FromCursor: 1, ToCursor: 2, Counts: map[string]int{"note": 1}},
		"version 2":         {V: 2, Tenant: "acme-test", FromCursor: 1, ToCursor: 2},
	} {
		if err := f.send(cerebroTestSecret, n); !errors.Is(err, domain.ErrCerebroBody) {
			t.Errorf("%s: %v", name, err)
		}
	}
	// A source without a secret answers as an unknown one.
	f.db.Exec("DELETE FROM cerebro_hooks")
	if err := f.send(cerebroTestSecret, okNotice()); !errors.Is(err, domain.ErrCerebroNoSource) {
		t.Errorf("source without secret: %v", err)
	}
	if n := len(f.events(t, "u-ana")); n != 0 {
		t.Fatalf("rejected notices wrote %d events", n)
	}
}

// Rotating the secret: the new one works at once, the old one keeps working
// until a notice verifies with the new one, and the stored secret is sealed.
//
// Breakages it catches: storing the secret in clear; rotation that cuts the
// old secret before the sender has the new one; an old secret that survives
// after the new one has been seen.
func TestRotatingTheSecretKeepsTheOldOneUntilTheNewOneIsSeen(t *testing.T) {
	f := newCerebroFixture(t)
	var raw []byte
	f.db.Raw("SELECT secret FROM cerebro_hooks WHERE source_id = ?", f.source).Scan(&raw)
	if len(raw) == 0 || string(raw) == cerebroTestSecret || contains(raw, cerebroTestSecret) {
		t.Fatal("the secret is not sealed at rest")
	}
	const fresh = "the-new-invented-secret-0123456789abcdef"
	if err := f.svc.SetSecret(f.source, fresh); err != nil {
		t.Fatal(err)
	}
	if err := f.send(cerebroTestSecret, okNotice()); err != nil {
		t.Fatalf("old secret right after rotating: %v", err)
	}
	n := okNotice()
	n.ToCursor = 121
	if err := f.send(fresh, n); err != nil {
		t.Fatalf("new secret: %v", err)
	}
	n.ToCursor = 122
	if err := f.send(cerebroTestSecret, n); !errors.Is(err, domain.ErrCerebroSignature) {
		t.Fatalf("old secret after the new one was seen: %v", err)
	}
	if err := f.svc.SetSecret(f.source, "short"); !errors.Is(err, domain.ErrCerebroSecret) {
		t.Fatalf("a short secret: %v", err)
	}
}

// The old secret also stops working 24 hours after the rotation.
func TestTheOldSecretExpiresAfterADay(t *testing.T) {
	f := newCerebroFixture(t)
	if err := f.svc.SetSecret(f.source, "the-new-invented-secret-0123456789abcdef"); err != nil {
		t.Fatal(err)
	}
	f.now = f.now.Add(25 * time.Hour)
	if err := f.send(cerebroTestSecret, okNotice()); !errors.Is(err, domain.ErrCerebroSignature) {
		t.Fatalf("old secret after 25 h: %v", err)
	}
}

// More than 60 notices a minute for one source answers too-many; another source
// is not affected and the window moves on.
func TestANoisySourceIsRateLimited(t *testing.T) {
	f := newCerebroFixture(t)
	var limited int
	for i := 0; i < 70; i++ {
		n := okNotice()
		n.FromCursor, n.ToCursor = int64(i+1), int64(i+1)
		if err := f.send(cerebroTestSecret, n); errors.Is(err, ErrCerebroRateLimited) {
			limited++
		} else if err != nil {
			t.Fatal(err)
		}
	}
	if limited != 10 {
		t.Fatalf("70 notices in a minute: %d limited, want 10", limited)
	}
	f.now = f.now.Add(61 * time.Second)
	n := okNotice()
	n.FromCursor, n.ToCursor = 500, 500
	if err := f.send(cerebroTestSecret, n); err != nil {
		t.Fatalf("after the window: %v", err)
	}
}

// A knowledge source is system cerebro and the other way round.
func TestKnowledgeAndCerebroGoTogether(t *testing.T) {
	for _, in := range []domain.SpaceSourceInput{
		{Role: domain.SourceKnowledge, System: domain.SystemJira, Ref: "acme-test"},
		{Role: domain.SourceTracker, System: domain.SystemCerebro, Ref: "acme-test"},
	} {
		if _, err := in.Normalize(); !errors.Is(err, domain.ErrSourceKnowledge) {
			t.Errorf("%+v: %v", in, err)
		}
	}
	if _, err := (domain.SpaceSourceInput{Role: domain.SourceKnowledge, System: domain.SystemCerebro, Ref: "acme-test"}).Normalize(); err != nil {
		t.Fatal(err)
	}
}

func contains(b []byte, s string) bool { return len(s) > 0 && strings.Contains(string(b), s) }

// Taking the source off the space takes its secret with it, and keeping it
// (sending the list again) keeps the secret.
//
// Breakage it catches: leaving a sealed secret behind for a source that no
// longer exists; deleting the secret of a source that stays.
func TestRemovingASourceRemovesItsSecret(t *testing.T) {
	f := newCerebroFixture(t)
	svc := NewSpaceSourceService(repository.NewSpaceSourceRepository(f.db))
	sp := &domain.TaskSpace{OrgID: "org-1"}
	sp.ID = "sp-1"
	keep := domain.SpaceSourcesRequest{Sources: []domain.SpaceSourceInput{{Role: domain.SourceKnowledge, System: domain.SystemCerebro, Ref: "acme-test"}}}
	if _, err := svc.Replace(sp, keep); err != nil {
		t.Fatal(err)
	}
	count := func() (n int64) { f.db.Model(&domain.CerebroHook{}).Count(&n); return }
	if count() != 1 {
		t.Fatal("sending the same list again lost the secret")
	}
	if _, err := svc.Replace(sp, domain.SpaceSourcesRequest{}); err != nil {
		t.Fatal(err)
	}
	if count() != 0 {
		t.Fatal("the secret of a removed source is still stored")
	}
}
