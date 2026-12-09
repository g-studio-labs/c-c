package service

import (
	"encoding/json"
	"errors"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"gorm.io/gorm"
)

// A channel can seat agent identities, and what people say in it reaches the
// owner's journal as `agent:message`.

type agentMessageData struct {
	SpaceID   string `json:"spaceId"`
	SpaceName string `json:"spaceName"`
	MessageID string `json:"messageId"`
	Body      string `json:"body"`
	Author    struct {
		ID        string `json:"id"`
		Name      string `json:"name"`
		AgentName string `json:"agentName"`
	} `json:"author"`
	Agent struct {
		TokenID string `json:"tokenId"`
		Name    string `json:"name"`
	} `json:"agent"`
	RepliedTo *struct {
		MessageID string `json:"messageId"`
		AuthorID  string `json:"authorId"`
	} `json:"repliedTo"`
	Link string `json:"link"`
}

type agentMessageRig struct {
	db      *gorm.DB
	chat    *ChatService
	tokens  *TokenService
	events  func() []domain.UserEvent
	anaBot  string
	beaBot  string
	olgaBot string
	plain   string
}

func newAgentMessageRig(t *testing.T) *agentMessageRig {
	t.Helper()
	db, cleanup := agentIdentityDB(t)
	t.Cleanup(cleanup)
	if err := db.AutoMigrate(&domain.ChatMessage{}, &domain.SpaceAgent{}, &domain.SpaceMute{}, &domain.ChatRead{}); err != nil {
		t.Fatal(err)
	}
	SetEventJournal(NewEventJournal(repository.NewUserEventRepository(db), nil))
	t.Cleanup(func() { SetEventJournal(nil) })

	tokens := NewTokenService(repository.NewTokenRepository(db), repository.NewAuthRepository(db))
	mint := func(owner, agent string) string {
		t.Helper()
		var a *domain.TokenAgent
		if agent != "" {
			a = &domain.TokenAgent{Name: agent}
		}
		r, err := tokens.Mint(owner, domain.CreateTokenRequest{Name: "t", Agent: a})
		if err != nil {
			t.Fatal(err)
		}
		return r.Token.ID
	}
	return &agentMessageRig{
		db:     db,
		chat:   NewChatService(repository.NewChatRepository(db), nil),
		tokens: tokens,
		events: func() []domain.UserEvent {
			var out []domain.UserEvent
			db.Where("type = ?", domain.UserEventAgentMessage).Order("user_id, seq").Find(&out)
			return out
		},
		anaBot: mint(idAna, "foundry-ana"), beaBot: mint(idBea, "foundry-bea"),
		olgaBot: mint(idOlga, "foundry-olga"), plain: mint(idAna, ""),
	}
}

func (r *agentMessageRig) say(t *testing.T, as string, agent *domain.AgentStamp, body string) *domain.ChatMessage {
	t.Helper()
	via := domain.ViaApp
	if agent != nil {
		via = domain.ViaMCP
	}
	m, err := r.chat.ReplyAs(via, agent, "esp-1", "org-1", as, body, "")
	if err != nil {
		t.Fatal(err)
	}
	return m
}

func decode(t *testing.T, e domain.UserEvent) agentMessageData {
	t.Helper()
	var d agentMessageData
	if err := json.Unmarshal(e.Data, &d); err != nil {
		t.Fatal(err)
	}
	return d
}

// Breakages it catches: no event when the owner writes (the very reason for the
// event); no event when another member writes; the event going to the author
// instead of the owner; a body cut short; missing author, agent or link; no
// message id; a bell row; an event for an unseated channel.
func TestAMessageInASeatedChannelReachesTheOwnersJournal(t *testing.T) {
	r := newAgentMessageRig(t)

	r.say(t, idAna, nil, "before anybody sat")
	if n := len(r.events()); n != 0 {
		t.Fatalf("an unseated channel wrote %d events", n)
	}

	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{r.anaBot}); err != nil {
		t.Fatal(err)
	}
	whole := "owner writes, whole **body** kept " + strings.Repeat("long ", 400)
	owner := r.say(t, idAna, nil, whole)
	got := r.events()
	if len(got) != 1 || got[0].UserID != idAna || !got[0].Mine || got[0].External || got[0].OrgID != "org-1" {
		t.Fatalf("owner writes: %+v", got)
	}
	d := decode(t, got[0])
	if d.Body != whole || d.MessageID != owner.ID || d.SpaceID != "esp-1" ||
		d.SpaceName != "Uno" || d.Author.ID != idAna || d.Author.Name != "ana" || d.Author.AgentName != "" ||
		d.Agent.TokenID != r.anaBot || d.Agent.Name != "foundry-ana" || d.Link != "/chat?space=esp-1" || d.RepliedTo != nil {
		t.Fatalf("event data: %s", got[0].Data)
	}

	r.say(t, idBea, nil, "another member writes")
	got = r.events()
	if len(got) != 2 || got[1].UserID != idAna || decode(t, got[1]).Author.ID != idBea {
		t.Fatalf("another member writes: %+v", got)
	}

	var bell int64
	r.db.Model(&domain.Notification{}).Count(&bell)
	if bell != 0 {
		t.Fatalf("the event rang the bell %d times", bell)
	}
}

// Breakages it catches: an agent waking itself (comparing the author instead of
// the token, or not comparing at all); excluding every agent instead of only
// the seated one; losing the reply reference.
func TestASeatedIdentityNeverWakesItselfButAnotherOneDoes(t *testing.T) {
	r := newAgentMessageRig(t)
	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{r.anaBot}); err != nil {
		t.Fatal(err)
	}

	r.say(t, idAna, &domain.AgentStamp{Name: "foundry-ana", TokenID: r.anaBot}, "I answer")
	if n := len(r.events()); n != 0 {
		t.Fatalf("the seated identity woke itself %d times", n)
	}

	first := r.say(t, idBea, nil, "question")
	other := r.say(t, idAna, &domain.AgentStamp{Name: "foundry-other", TokenID: "tok-other"}, "another agent talks")
	got := r.events()
	if len(got) != 2 {
		t.Fatalf("a different identity must produce the event: %+v", got)
	}
	d := decode(t, got[1])
	if d.MessageID != other.ID || d.Author.AgentName != "foundry-other" || d.Author.Name != "ana" {
		t.Fatalf("author of an agent's line: %s", got[1].Data)
	}

	reply, err := r.chat.ReplyAs(domain.ViaApp, nil, "esp-1", "org-1", idAna, "reply", first.ID)
	if err != nil {
		t.Fatal(err)
	}
	got = r.events()
	d = decode(t, got[len(got)-1])
	if d.MessageID != reply.ID || d.RepliedTo == nil || d.RepliedTo.MessageID != first.ID || d.RepliedTo.AuthorID != idBea {
		t.Fatalf("reply: %s", got[len(got)-1].Data)
	}
}

// Breakages it catches: writing for system lines, edits or withdrawals;
// writing again when the channel is left without agents.
func TestSystemLinesEditsAndWithdrawalsDoNotWakeTheAgent(t *testing.T) {
	r := newAgentMessageRig(t)
	// Written before anybody sat: it has no event of its own, so an edit or a
	// withdrawal that woke the agent could not hide behind the dedupe key.
	m := r.say(t, idBea, nil, "first")
	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{r.anaBot}); err != nil {
		t.Fatal(err)
	}
	r.say(t, idBea, nil, "second")
	before := len(r.events())
	if before != 1 {
		t.Fatalf("setup: %d", before)
	}

	if _, err := r.chat.PostSystem("esp-1", "org-1", idBea, "Recording ready", "Recording ready"); err != nil {
		t.Fatal(err)
	}
	if err := r.chat.Edit(m.ID, idBea, false, "first, corrected"); err != nil {
		t.Fatal(err)
	}
	if err := r.chat.Withdraw(m.ID, idBea, false); err != nil {
		t.Fatal(err)
	}
	if n := len(r.events()); n != before {
		t.Fatalf("system line, edit or withdrawal wrote %d extra events", n-before)
	}

	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, nil); err != nil {
		t.Fatal(err)
	}
	r.say(t, idBea, nil, "nobody is listening")
	if n := len(r.events()); n != before {
		t.Fatalf("an unseated channel wrote an event")
	}
}

// Breakages it catches: letting somebody seat another person's identity or take
// it off; an owner outside the organization; a nameless token taken for an
// identity; not removing the seat when the token is revoked; one event per
// identity (two seated identities of two owners, each hears its own).
func TestOnlyItsOwnerSeatsAnIdentityOnAChannel(t *testing.T) {
	r := newAgentMessageRig(t)

	if _, err := r.chat.SetAgents("esp-1", "org-1", idBea, []string{r.anaBot}); !errors.Is(err, ErrAgentNotYours) {
		t.Fatalf("Bea seated Ana's identity: %v", err)
	}
	if _, err := r.chat.SetAgents("esp-1", "org-1", idOlga, []string{r.olgaBot}); !errors.Is(err, ErrAssigneeNotMember) {
		t.Fatalf("an owner outside the organization: %v", err)
	}
	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{r.plain}); !errors.Is(err, ErrAgentNotFound) {
		t.Fatalf("a nameless token is not an identity: %v", err)
	}
	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{"no-such-token"}); !errors.Is(err, ErrAgentNotFound) {
		t.Fatalf("an unknown id: %v", err)
	}

	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{r.anaBot}); err != nil {
		t.Fatal(err)
	}
	if _, err := r.chat.SetAgents("esp-1", "org-1", idBea, []string{r.anaBot, r.beaBot}); err != nil {
		t.Fatalf("Bea adding her own next to Ana's: %v", err)
	}
	if _, err := r.chat.SetAgents("esp-1", "org-1", idBea, []string{r.beaBot}); !errors.Is(err, ErrAgentNotYours) {
		t.Fatalf("Bea took Ana's identity off: %v", err)
	}
	seated, err := r.chat.Agents("esp-1")
	if err != nil || len(seated) != 2 || seated[0].Name != "foundry-ana" || seated[0].OwnerName != "ana" || seated[1].Name != "foundry-bea" {
		t.Fatalf("seated: %+v, %v", seated, err)
	}

	r.say(t, idBea, nil, "hello both")
	got := r.events()
	if len(got) != 2 || got[0].UserID != idAna || got[1].UserID != idBea ||
		decode(t, got[0]).Agent.Name != "foundry-ana" || decode(t, got[1]).Agent.Name != "foundry-bea" {
		t.Fatalf("each owner hears for its own identity: %+v", got)
	}

	if err := r.tokens.Revoke(r.anaBot, idAna); err != nil {
		t.Fatal(err)
	}
	seated, _ = r.chat.Agents("esp-1")
	var rows int64
	r.db.Model(&domain.SpaceAgent{}).Where("token_id = ?", r.anaBot).Count(&rows)
	if len(seated) != 1 || seated[0].Name != "foundry-bea" || rows != 0 {
		t.Fatalf("revoking left the seat: %+v, %d rows", seated, rows)
	}
}

func (r *agentMessageRig) wokeFor(messageID string) int {
	n := 0
	for _, e := range r.events() {
		if decode2(e).MessageID == messageID {
			n++
		}
	}
	return n
}

func decode2(e domain.UserEvent) agentMessageData {
	var d agentMessageData
	_ = json.Unmarshal(e.Data, &d)
	return d
}

// Breakages it catches: no bound at all (two seated identities answering each
// other forever); a bound that counts people's lines as part of the run; an
// off-by-one that lets one more line through or cuts one too soon.
func TestAChainOfAgentLinesIsCutAtTheBound(t *testing.T) {
	r := newAgentMessageRig(t)
	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{r.anaBot}); err != nil {
		t.Fatal(err)
	}
	if _, err := r.chat.SetAgents("esp-1", "org-1", idBea, []string{r.anaBot, r.beaBot}); err != nil {
		t.Fatal(err)
	}
	ana := &domain.AgentStamp{Name: "foundry-ana", TokenID: r.anaBot}
	bea := &domain.AgentStamp{Name: "foundry-bea", TokenID: r.beaBot}

	if m := r.say(t, idBea, nil, "start"); r.wokeFor(m.ID) != 2 {
		t.Fatalf("a person's line must wake both identities")
	}
	// Each line of the chain wakes the other identity while the run is below
	// the bound; the line that reaches it wakes nobody.
	for i := 1; i < maxAgentRun; i++ {
		stamp := ana
		if i%2 == 0 {
			stamp = bea
		}
		m := r.say(t, idAna, stamp, "chain")
		if r.wokeFor(m.ID) != 1 {
			t.Fatalf("line %d of the run must wake the other identity", i)
		}
	}
	for i := 0; i < 3; i++ {
		stamp := bea
		if (maxAgentRun+i)%2 == 1 {
			stamp = ana
		}
		m := r.say(t, idAna, stamp, "past the bound")
		if n := r.wokeFor(m.ID); n != 0 {
			t.Fatalf("a line past the bound woke %d identities", n)
		}
	}
}

// Breakages it catches: a person's line that does not reset the run (the chain
// stays cut for good); a person's line that is itself subject to the bound; a
// system line counted as part of the run.
func TestAPersonsLineAlwaysWakesAndResetsTheRun(t *testing.T) {
	r := newAgentMessageRig(t)
	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{r.anaBot}); err != nil {
		t.Fatal(err)
	}
	if _, err := r.chat.SetAgents("esp-1", "org-1", idBea, []string{r.anaBot, r.beaBot}); err != nil {
		t.Fatal(err)
	}
	other := &domain.AgentStamp{Name: "foundry-other", TokenID: "tok-other"}
	for i := 0; i < maxAgentRun+2; i++ {
		r.say(t, idAna, other, "loud")
	}
	if m := r.say(t, idAna, other, "cut"); r.wokeFor(m.ID) != 0 {
		t.Fatalf("the run was not cut")
	}
	if m := r.say(t, idBea, nil, "a person speaks"); r.wokeFor(m.ID) != 2 {
		t.Fatalf("a person's line must always wake")
	}
	if m := r.say(t, idAna, other, "agent again"); r.wokeFor(m.ID) != 2 {
		t.Fatalf("the person's line must have reset the run")
	}
	for i := 1; i < maxAgentRun-1; i++ {
		r.say(t, idAna, other, "more")
	}
	if _, err := r.chat.PostSystem("esp-1", "org-1", idBea, "Recording ready", "Recording ready"); err != nil {
		t.Fatal(err)
	}
	if m := r.say(t, idAna, other, "the run reaches the bound"); r.wokeFor(m.ID) != 0 {
		t.Fatalf("a system line must not reset the run")
	}
}

// Breakages it catches: a bound that also silences the people who talk to a
// single seated identity, or one that counts the identity's own answers
// against what people say.
func TestASingleSeatedIdentityIsNotAffectedByTheBound(t *testing.T) {
	r := newAgentMessageRig(t)
	if _, err := r.chat.SetAgents("esp-1", "org-1", idAna, []string{r.anaBot}); err != nil {
		t.Fatal(err)
	}
	ana := &domain.AgentStamp{Name: "foundry-ana", TokenID: r.anaBot}
	for i := 0; i < maxAgentRun*3; i++ {
		if m := r.say(t, idBea, nil, "question"); r.wokeFor(m.ID) != 1 {
			t.Fatalf("question %d did not wake the identity", i)
		}
		if m := r.say(t, idAna, ana, "answer"); r.wokeFor(m.ID) != 0 {
			t.Fatalf("answer %d woke the identity that wrote it", i)
		}
	}
}

type seenNotices struct{ got []domain.Aviso }

func (s *seenNotices) Notify(a domain.Aviso) { s.got = append(s.got, a) }

func (s *seenNotices) kinds(userID string) []string {
	var out []string
	for _, a := range s.got {
		if a.UserID == userID {
			out = append(out, a.Kind)
		}
	}
	return out
}

// Breakages it catches: an owner who never hears an answer written with their
// identity (the author skip applied to agent lines); an identity line that
// does not carry the agent's name; a reply to the owner that is not a
// mention; a person's own typed line notifying them; a muted owner who never
// spoke being notified anyway; a muted owner who did talk being left out.
func TestTheOwnerHearsWhatTheirIdentityAnswers(t *testing.T) {
	r := newAgentMessageRig(t)
	seen := &seenNotices{}
	r.chat.WithNotifier(seen)
	ana := &domain.AgentStamp{Name: "foundry-ana", TokenID: r.anaBot}

	typed := r.say(t, idAna, nil, "question")
	if k := seen.kinds(idAna); len(k) != 0 {
		t.Fatalf("a person was notified of what they typed: %v", k)
	}

	r.say(t, idAna, ana, "plain answer")
	k := seen.kinds(idAna)
	if len(k) != 1 || k[0] != "chat:message" {
		t.Fatalf("owner after an identity line: %v", k)
	}
	if last := seen.got[len(seen.got)-1]; !strings.HasPrefix(last.Body, "foundry-ana: ") || last.Detail.(map[string]any)["agentName"] != "foundry-ana" {
		t.Fatalf("not marked with the agent: %+v", last)
	}

	seen.got = nil
	if _, err := r.chat.ReplyAs(domain.ViaMCP, ana, "esp-1", "org-1", idAna, "reply", typed.ID); err != nil {
		t.Fatal(err)
	}
	if k := seen.kinds(idAna); len(k) != 1 || k[0] != "chat:mention" {
		t.Fatalf("owner after a reply from their identity: %v", k)
	}
	if k := seen.kinds(idBea); len(k) != 1 {
		t.Fatalf("the other member still hears it once: %v", k)
	}

	// Muted and never wrote as a person: nothing. Muted but wrote: heard.
	if err := r.chat.Unfollow("esp-1", idBea); err != nil {
		t.Fatal(err)
	}
	seen.got = nil
	r.say(t, idBea, &domain.AgentStamp{Name: "foundry-bea", TokenID: r.beaBot}, "bea's identity speaks")
	if k := seen.kinds(idBea); len(k) != 0 {
		t.Fatalf("a muted owner who never wrote was notified: %v", k)
	}
	r.say(t, idBea, nil, "now bea writes")
	seen.got = nil
	r.say(t, idBea, &domain.AgentStamp{Name: "foundry-bea", TokenID: r.beaBot}, "bea's identity again")
	if k := seen.kinds(idBea); len(k) != 1 {
		t.Fatalf("a muted owner who wrote was left out: %v", k)
	}
}

// Breakages it catches: the owner's unread badge ignoring what their identity
// wrote (author filter); the list preview losing the agent's name.
func TestAnIdentityLineCountsAsUnreadAndSignsTheListPreview(t *testing.T) {
	r := newAgentMessageRig(t)
	r.say(t, idAna, nil, "typed by ana")
	r.say(t, idAna, &domain.AgentStamp{Name: "foundry-ana", TokenID: r.anaBot}, "answered by the identity")

	unread, err := r.chat.repo.UnreadBySpace(idAna, []string{"org-1"}, false)
	if err != nil || len(unread) != 1 || unread[0].Count != 1 {
		t.Fatalf("unread for the owner: %+v, %v", unread, err)
	}
	latest, err := r.chat.repo.LatestBySpace([]string{"org-1"}, false)
	if err != nil || len(latest) != 1 || latest[0].AgentName != "foundry-ana" {
		t.Fatalf("latest: %+v, %v", latest, err)
	}
}
