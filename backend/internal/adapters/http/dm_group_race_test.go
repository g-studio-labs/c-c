package http

import (
	"errors"
	"fmt"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Two things at once in a private group (command-and-control-798). No test here
// waits for a while or tries many times: the first transaction is stopped at a
// known statement, and the second one goes on only once Postgres says it waits
// for a lock, or it finished.

type reply struct {
	code int
	body string
}

func (w *groupWorld) call(who, method, path, body string) func() reply {
	return func() reply {
		code, raw := w.do(who, method, path, body)
		return reply{code, raw}
	}
}

// before runs `hook` once, right before the first `op` on `table`.
func (w *groupWorld) before(op, table string, hook func(tx *gorm.DB)) {
	w.t.Helper()
	var fired atomic.Bool
	cb := func(tx *gorm.DB) {
		if tx.Statement.Table == table && fired.CompareAndSwap(false, true) {
			hook(tx.Session(&gorm.Session{NewDB: true}))
		}
	}
	name := "test:before:" + w.nextHook()
	switch op {
	case "create":
		w.must(w.db.Callback().Create().Before("gorm:create").Register(name, cb))
	case "update":
		w.must(w.db.Callback().Update().Before("gorm:update").Register(name, cb))
	case "delete":
		w.must(w.db.Callback().Delete().Before("gorm:delete").Register(name, cb))
	default:
		w.t.Fatalf("no such operation: %s", op)
	}
}

var hooks atomic.Int64

func (w *groupWorld) nextHook() string { return fmt.Sprint(hooks.Add(1)) }

// during stops `first` right before its `op` on `table`, with its transaction
// open, starts `second`, and requires it to wait. Then it lets both finish.
func (w *groupWorld) during(op, table string, first, second func() reply) (reply, reply) {
	w.t.Helper()
	reached, release := make(chan struct{}), make(chan struct{})
	w.before(op, table, func(*gorm.DB) { close(reached); <-release })
	let := sync.OnceFunc(func() { close(release) })
	defer let()
	one := start(first)
	select {
	case <-reached:
	case a := <-one:
		w.t.Fatalf("the first never reached its %s on %s: %+v", op, table, a)
	}
	two := start(second)
	w.waits(two)
	let()
	return <-one, <-two
}

func start(f func() reply) chan reply {
	out := make(chan reply, 1)
	go func() { out <- f() }()
	return out
}

// waits requires a call in course to stop at a lock instead of finishing.
func (w *groupWorld) waits(call chan reply) {
	w.t.Helper()
	for waiting := int64(0); waiting == 0; {
		select {
		case r := <-call:
			w.t.Errorf("it did not wait: %+v", r)
			call <- r
			return
		default:
		}
		w.must(w.db.Raw(`SELECT COUNT(*) FROM pg_stat_activity
			WHERE datname = current_database() AND wait_event_type = 'Lock'`).Scan(&waiting).Error)
	}
}

// groupWrites is every way to write in a group, by bea, and the statement each
// one writes with. `m` is a message of hers.
func groupWrites(w *groupWorld, conv, m string) map[string]struct {
	op, table string
	run       func() reply
} {
	path := "/api/v1/dm/" + conv + "/messages"
	type write = struct {
		op, table string
		run       func() reply
	}
	return map[string]write{
		"send":     {"create", "dm_messages", w.call("bea", "POST", path, `{"body":"late"}`)},
		"edit":     {"update", "dm_messages", w.call("bea", "PATCH", path+"/"+m, `{"body":"late"}`)},
		"withdraw": {"delete", "dm_messages", w.call("bea", "DELETE", path+"/"+m, "")},
		"react":    {"create", "chat_reactions", w.call("bea", "POST", path+"/"+m+"/reactions", `{"emoji":"👍","on":true}`)},
		"attach": {"create", "dm_attachments", func() reply {
			a := &domain.DMAttachment{Path: "k.zip", FileName: "a.zip"}
			a.ID = "att-" + conv[:8]
			err := service.NewDMService(repository.NewDMRepository(w.db), w.hub).AddAttachment(conv, "bea", a)
			if errors.Is(err, repository.ErrConversationNotFound) {
				return reply{404, "not-found"}
			}
			if err != nil {
				return reply{500, err.Error()}
			}
			return reply{201, ""}
		}},
	}
}

// written is everything bea can have left in a group.
func (w *groupWorld) written(conv string) string {
	w.t.Helper()
	var out string
	w.must(w.db.Raw(`SELECT concat_ws(' / ',
		(SELECT string_agg(body || CASE WHEN deleted_at IS NULL THEN '' ELSE ' (withdrawn)' END, ',' ORDER BY created_at)
		   FROM dm_messages WHERE conversation_id = @c AND author_user_id = 'bea' AND kind = ''),
		(SELECT COUNT(*) FROM chat_reactions r JOIN dm_messages m ON m.id = r.message_id WHERE m.conversation_id = @c),
		(SELECT COUNT(*) FROM dm_attachments WHERE conversation_id = @c))`, map[string]any{"c": conv}).Scan(&out).Error)
	return out
}

// Whoever is being taken out while they write leaves nothing, by either road
// out and in every way of writing: the write waits, and then the group is not
// theirs.
func TestAWriteDuringARemovalLeavesNothing(t *testing.T) {
	w := newGroupWorld(t)
	for _, road := range []string{"group", "organization"} {
		for _, way := range []string{"send", "edit", "withdraw", "react", "attach"} {
			t.Run(road+" "+way, func(t *testing.T) {
				conv := w.group("ana", "Plan", "bea", "carla").ConversationID
				m := w.say("bea", conv, "hello", "")
				w.bell()
				before := w.written(conv)
				out := w.call("ana", "DELETE", "/api/v1/dm/"+conv+"/members/bea", "")
				if road == "organization" {
					out = w.call("bea", "DELETE", "/api/v1/organizations/org-1/members/bea", "")
				}
				var removal, write reply
				heard := w.hears(func() {
					// The line «bea is out»: her row is already deleted, not committed.
					removal, write = w.during("create", "dm_messages", out, groupWrites(w, conv, m.ID)[way].run)
				})
				if removal.code != 200 || write.code != 404 || !strings.Contains(write.body, "not-found") {
					t.Errorf("the removal answers %+v and the write %+v", removal, write)
				}
				if after := w.written(conv); after != before {
					t.Errorf("she left %q, there was %q", after, before)
				}
				for _, e := range heard["carla"] {
					if e.Type != "dm-group:changed" {
						t.Errorf("the others hear %s", e.Type)
					}
				}
				if rows := w.bell(); len(rows) != 0 {
					t.Errorf("the bell rings: %+v", rows)
				}
				if road == "organization" {
					w.must(w.db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: "bea", Role: domain.OrgRoleMember}).Error)
				}
			})
		}
	}
}

// The other order: what was already being written stays, and the removal comes
// after it.
func TestARemovalWaitsForTheWriteInCourse(t *testing.T) {
	w := newGroupWorld(t)
	for _, way := range []string{"send", "edit", "withdraw", "react", "attach"} {
		t.Run(way, func(t *testing.T) {
			conv := w.group("ana", "Plan", "bea", "carla").ConversationID
			m := w.say("bea", conv, "hello", "")
			before := w.written(conv)
			wr := groupWrites(w, conv, m.ID)[way]
			// It writes from the transaction that holds the group, not beside it.
			w.before(wr.op, wr.table, func(tx *gorm.DB) {
				var held int64
				if err := tx.Raw(`SELECT COUNT(*) FROM pg_locks WHERE pid = pg_backend_pid()
					AND relation = 'dm_conversations'::regclass AND mode = 'RowShareLock'`).Scan(&held).Error; err != nil || held == 0 {
					t.Errorf("the write is outside the transaction of its check (%v)", err)
				}
			})
			write, removal := w.during(wr.op, wr.table, wr.run, w.call("ana", "DELETE", "/api/v1/dm/"+conv+"/members/bea", ""))
			if write.code/100 != 2 || removal.code != 200 {
				t.Errorf("the write answers %+v and the removal %+v", write, removal)
			}
			if w.written(conv) == before {
				t.Error("the write left nothing")
			}
			lines := w.read("ana", conv, "")
			if last := lines[len(lines)-1]; last.Event == nil || last.Event.Action != domain.DMGroupRemoved {
				t.Errorf("the last line is %+v, not the removal", last)
			}
		})
	}
}

// Two changes at once do not decide on the same list of members.
func TestTwoChangesOfAGroupGoOneAfterTheOther(t *testing.T) {
	w := newGroupWorld(t)
	conv := w.group("ana", "Plan", "bea").ConversationID
	add := func(who string) func() reply {
		return w.call(who, "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["carla"]}`)
	}
	a, b := w.during("create", "dm_members", add("ana"), add("bea"))
	if a.code != 200 || b.code != 200 {
		t.Errorf("they answer %+v and %+v", a, b)
	}
	added := 0
	for _, m := range w.read("ana", conv, "") {
		if m.Event != nil && m.Event.Action == domain.DMGroupAdded {
			added++
		}
	}
	if added != 1 {
		t.Errorf("%d lines say carla came in", added)
	}
}

// Somebody put in a group while they leave the organization does not find it
// when they come back, whichever goes first.
func TestEnteringAGroupWhileLeavingTheOrganization(t *testing.T) {
	w := newGroupWorld(t)
	leave := w.call("dani", "DELETE", "/api/v1/organizations/org-1/members/dani", "")
	check := func(t *testing.T) {
		t.Helper()
		var rows int64
		w.must(w.db.Model(&domain.DMMember{}).Where("user_id = 'dani'").Count(&rows).Error)
		w.must(w.db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: "dani", Role: domain.OrgRoleMember}).Error)
		if back := w.list("dani", "?groups=1"); rows != 0 || len(back) != 0 {
			t.Errorf("%d memberships kept, and back in the organization they list %+v", rows, back)
		}
	}
	for _, way := range []string{"add", "create"} {
		conv := w.group("ana", "Plan", "bea").ConversationID
		enter := w.call("ana", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["dani"]}`)
		ok := 200
		if way == "create" {
			enter, ok = w.call("ana", "POST", "/api/v1/dm/groups", `{"orgId":"org-1","name":"New","userIds":["dani","bea"]}`), 201
		}
		t.Run(way+" after", func(t *testing.T) {
			left, entered := w.during("delete", "org_memberships", leave, enter)
			if left.code != 200 || entered.code != 403 || !strings.Contains(entered.body, "not-colleagues") {
				t.Errorf("leaving answers %+v and entering %+v", left, entered)
			}
			check(t)
		})
		t.Run(way+" before", func(t *testing.T) {
			entered, left := w.during("create", "dm_members", enter, leave)
			if left.code != 200 || entered.code != ok {
				t.Errorf("entering answers %+v and leaving %+v", entered, left)
			}
			var last domain.DMMessage
			w.must(w.db.Where("author_user_id = 'dani'").Order("created_at DESC").First(&last).Error)
			if last.Event == nil || last.Event.Action != domain.DMGroupLeft {
				t.Errorf("no line says they left: %+v", last)
			}
			check(t)
			w.must(w.db.Exec("DELETE FROM dm_messages WHERE author_user_id = 'dani'").Error)
		})
	}
}

// Leaving the organization locks the membership and then the groups. Adding
// somebody takes them in the same order, or each could wait for the other.
func TestAddingSomebodyDoesNotHoldTheGroupWhileItWaits(t *testing.T) {
	w := newGroupWorld(t)
	conv := w.group("ana", "Plan", "bea").ConversationID
	tx := w.db.Begin()
	defer tx.Rollback()
	w.must(tx.Exec(`SELECT 1 FROM org_memberships WHERE user_id = 'dani' FOR UPDATE`).Error)
	add := start(w.call("ana", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["dani"]}`))
	w.waits(add)
	if err := tx.Exec(`SELECT 1 FROM dm_conversations WHERE id = ? FOR UPDATE NOWAIT`, conv).Error; err != nil {
		t.Errorf("the group is held meanwhile: %v", err)
	}
	w.must(tx.Rollback().Error)
	if r := <-add; r.code != 200 {
		t.Errorf("it answers %+v", r)
	}
}

// Somebody who joins the organization while adding them waits for the group is
// refused: locking them with the group held would invert the order above.
func TestAddingSomebodyWhoJustJoinedIsRefusedWithoutANewLock(t *testing.T) {
	w := newGroupWorld(t)
	conv := w.group("ana", "Plan", "bea").ConversationID
	tx := w.db.Begin()
	defer tx.Rollback()
	w.must(tx.Exec(`SELECT 1 FROM dm_conversations WHERE id = ? FOR UPDATE`, conv).Error)
	add := start(w.call("ana", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["eli"]}`))
	w.waits(add)
	w.must(w.db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: "eli", Role: domain.OrgRoleMember}).Error)
	w.must(tx.Rollback().Error)
	if r := <-add; r.code != 403 || !strings.Contains(r.body, "not-colleagues") {
		t.Errorf("it answers %+v", r)
	}
	if again := w.call("ana", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["eli"]}`)(); again.code != 200 {
		t.Errorf("asking again answers %+v", again)
	}
}

// Taken out of the group while leaving the organization: they go once.
func TestLeavingAGroupTwiceAtOnceLeavesOneLine(t *testing.T) {
	w := newGroupWorld(t)
	conv := w.group("ana", "Plan", "bea", "dani").ConversationID
	removed, left := w.during("create", "dm_messages",
		w.call("ana", "DELETE", "/api/v1/dm/"+conv+"/members/dani", ""),
		w.call("dani", "DELETE", "/api/v1/organizations/org-1/members/dani", ""))
	if removed.code != 200 || left.code != 200 {
		t.Errorf("they answer %+v and %+v", removed, left)
	}
	if lines := w.read("ana", conv, ""); len(lines) != 2 || lines[1].Event.Action != domain.DMGroupRemoved {
		t.Errorf("the group says %+v", lines)
	}
}

// Somebody taken out once the write is stored and before the others are told
// is not told.
func TestWhoIsTakenOutBeforeTheNoticeIsNotTold(t *testing.T) {
	w := newGroupWorld(t)
	for _, c := range []struct{ name, table, method, path, body string }{
		{"send", "dm_messages", "POST", "/messages", `{"body":"late"}`},
		{"edit", "dm_messages", "PATCH", "/messages/{m}", `{"body":"late"}`},
		{"withdraw", "dm_messages", "DELETE", "/messages/{m}", ""},
		{"react", "chat_reactions", "POST", "/messages/{m}/reactions", `{"emoji":"👍","on":true}`},
		{"read", "dm_reads", "POST", "/read", ""},
	} {
		t.Run(c.name, func(t *testing.T) {
			conv := w.group("ana", "Plan", "bea", "carla").ConversationID
			m := w.say("bea", conv, "hello", "")
			w.bell()
			// The first query after the write is stored: nobody has been told.
			w.onceStored(c.table, func() {
				w.ok("ana", "DELETE", "/api/v1/dm/"+conv+"/members/carla", "", nil)
			})
			heard := w.hears(func() {
				w.ok("bea", c.method, "/api/v1/dm/"+conv+strings.Replace(c.path, "{m}", m.ID, 1), c.body, nil)
			})
			if e := heard["carla"]; len(e) != 1 || e[0].Type != "dm-group:removed" {
				t.Errorf("who was taken out hears %+v", e)
			}
			if !slices.ContainsFunc(heard["ana"], func(e events.Event) bool { return e.Type != "dm-group:changed" }) {
				t.Error("nobody is told, so the line above proves nothing")
			}
			if rows := w.bell()["carla"]; len(rows) != 0 {
				t.Errorf("the bell of who was taken out: %+v", rows)
			}
		})
	}
}

// onceStored runs `then` once, at the first query that follows a write on
// `table`.
func (w *groupWorld) onceStored(table string, then func()) {
	w.t.Helper()
	const idle, stored, done = 0, 1, 2
	var state atomic.Int32
	after := func(tx *gorm.DB) {
		if strings.Contains(tx.Statement.SQL.String(), table) {
			state.CompareAndSwap(idle, stored)
		}
	}
	next := func(*gorm.DB) {
		if state.CompareAndSwap(stored, done) {
			then()
		}
	}
	name := "test:stored:" + w.nextHook()
	cb := w.db.Callback()
	w.must(cb.Create().After("gorm:commit_or_rollback_transaction").Register(name, after))
	w.must(cb.Update().After("gorm:commit_or_rollback_transaction").Register(name, after))
	w.must(cb.Delete().After("gorm:commit_or_rollback_transaction").Register(name, after))
	w.must(cb.Raw().After("gorm:raw").Register(name, after))
	w.must(cb.Query().Before("gorm:query").Register(name, next))
	w.must(cb.Row().Before("gorm:row").Register(name, next))
}

// What the journal and the bell kept of a group goes with the membership, and
// coming back does not bring it. The numbers stay one after the other.
func TestTheJournalForgetsAGroupWhoeverLeft(t *testing.T) {
	w := newGroupWorld(t)
	journal := service.NewEventJournal(repository.NewUserEventRepository(w.db), nil)
	service.SetEventJournal(journal)
	t.Cleanup(func() { service.SetEventJournal(nil) })
	// What each event says to carla: its text, or "-" for a skipped one.
	reads := func(after int64) string {
		t.Helper()
		page, err := journal.Read("carla", after, 100, map[string]bool{"org-1": true}, "")
		w.must(err)
		if page.Gap {
			t.Error("whoever listens is told something was lost")
		}
		out := []string{}
		for i, e := range page.Events {
			if e.Seq != after+int64(i)+1 {
				t.Errorf("event %d has the number %d", i, e.Seq)
			}
			if e.Type == domain.UserEventSkipped {
				if string(e.Data) != "null" || e.OrgID != "" {
					t.Errorf("a skipped event says %+v", e)
				}
				out = append(out, "-")
				continue
			}
			for _, word := range []string{"pair", "first", "edited", "second", "third"} {
				if strings.Contains(string(e.Data), "pineapple "+word) {
					out = append(out, word)
				}
			}
		}
		return strings.Join(out, " ")
	}
	var pair struct{ ID string }
	w.ok("ana", "POST", "/api/v1/dm/open", `{"orgId":"org-1","userId":"carla"}`, &pair)
	w.say("ana", pair.ID, "pineapple pair", "")
	conv := w.group("ana", "Plan", "bea", "carla").ConversationID
	m := w.say("ana", conv, "pineapple first", "")
	w.ok("ana", "PATCH", "/api/v1/dm/"+conv+"/messages/"+m.ID, `{"body":"pineapple edited"}`, nil)
	if got := reads(0); got != "pair first edited" {
		t.Fatalf("while in the group carla reads %q", got)
	}

	w.ok("ana", "DELETE", "/api/v1/dm/"+conv+"/members/carla", "", nil)
	w.say("ana", conv, "pineapple second", "")
	if got := reads(0); got != "pair - -" {
		t.Errorf("out of the group carla reads %q", got)
	}
	if got := reads(2); got != "-" {
		t.Errorf("from a cursor in the middle carla reads %q", got)
	}
	var kept []string
	w.must(w.db.Model(&domain.Notification{}).Where("user_id = 'carla'").Pluck("group_key", &kept).Error)
	if !slices.Equal(kept, []string{"dm:" + pair.ID}) {
		t.Errorf("the bell of carla keeps %v", kept)
	}
	var others int64
	w.must(w.db.Model(&domain.Notification{}).Where("user_id = 'bea'").Count(&others).Error)
	if others != 3 {
		t.Errorf("the bell of bea keeps %d rows, want 3", others)
	}

	w.ok("ana", "POST", "/api/v1/dm/"+conv+"/members", `{"userIds":["carla"]}`, nil)
	w.say("ana", conv, "pineapple third", "")
	if got := reads(0); got != "pair - - third" {
		t.Errorf("back in the group carla reads %q", got)
	}
}

// A pair pays for no lock and no transaction of its own: writing in one goes on
// while somebody holds its row.
func TestAPairWritesWithoutALock(t *testing.T) {
	w := newGroupWorld(t)
	var pair struct{ ID string }
	w.ok("ana", "POST", "/api/v1/dm/open", `{"orgId":"org-1","userId":"bea"}`, &pair)
	tx := w.db.Begin()
	defer tx.Rollback()
	w.must(tx.Exec(`SELECT 1 FROM dm_conversations WHERE id = ? FOR UPDATE`, pair.ID).Error)
	w.must(w.db.Exec(`ALTER DATABASE cac_test_dm_group_routes SET lock_timeout = '1ms'`).Error)
	inner, err := w.db.DB()
	w.must(err)
	inner.SetConnMaxLifetime(time.Nanosecond)
	m := w.say("ana", pair.ID, "hello", "")
	path := "/api/v1/dm/" + pair.ID + "/messages/" + m.ID
	w.ok("bea", "POST", path+"/reactions", `{"emoji":"👍","on":true}`, nil)
	w.ok("ana", "PATCH", path, `{"body":"hello again"}`, nil)
	w.ok("ana", "DELETE", path, "", nil)
}
