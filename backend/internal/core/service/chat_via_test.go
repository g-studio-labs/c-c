package service

import (
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Lo que escribe un agente en un canal o en un directo queda marcado, y vuelve
// marcado al leer (22-oct-2026). El token es la persona: sin la marca, un
// mensaje de un agente se lee como si lo hubiera tecleado ella.
//
// Roturas que detecta: no guardar la marca; no devolverla al leer el canal o
// el directo; marcar lo que se escribió desde la app; o aceptar una marca que
// no es de la lista cerrada (cualquier cadena acabaría pintada como etiqueta).
func TestAnAgentsMessageSaysItCameFromAnAgent(t *testing.T) {
	db, cleanup := chatFollowDB(t)
	defer cleanup()
	chat := NewChatService(repository.NewChatRepository(db), nil)

	agente, err := chat.ReplyVia(domain.ViaMCP, "esp-1", "org-1", ana, "El deploy de las 9 salió", "")
	if err != nil {
		t.Fatal(err)
	}
	persona, err := chat.Reply("esp-1", "org-1", ana, "Gracias", "")
	if err != nil {
		t.Fatal(err)
	}
	raro, err := chat.ReplyVia("jefe", "esp-1", "org-1", ana, "x", "")
	if err != nil {
		t.Fatal(err)
	}
	msgs, err := chat.List("esp-1", "", time.Time{}, 50)
	if err != nil {
		t.Fatal(err)
	}
	via := map[string]string{}
	for _, m := range msgs {
		via[m.ID] = m.Via
	}
	if via[agente.ID] != domain.ViaMCP || via[persona.ID] != "" || via[raro.ID] != "" {
		t.Fatalf("canal: agente %q, persona %q, marca desconocida %q", via[agente.ID], via[persona.ID], via[raro.ID])
	}
}

func TestAnAgentsDirectMessageSaysItCameFromAnAgent(t *testing.T) {
	db, cleanup := dmDB(t)
	defer cleanup()
	repo := repository.NewDMRepository(db)
	dms := NewDMService(repo, nil)
	c, _ := repo.OpenWith("org-1", "u-ana", "u-bea")

	agente, err := dms.ReplyVia(domain.ViaMCP, c.ID, "u-ana", "Te dejé el PR listo", "")
	if err != nil {
		t.Fatal(err)
	}
	persona, err := dms.Post(c.ID, "u-ana", "y un café")
	if err != nil {
		t.Fatal(err)
	}
	msgs, err := repo.List(c.ID, time.Time{}, time.Time{}, 50)
	if err != nil {
		t.Fatal(err)
	}
	via := map[string]string{}
	for _, m := range msgs {
		via[m.ID] = m.Via
	}
	if via[agente.ID] != domain.ViaMCP || via[persona.ID] != "" {
		t.Fatalf("directo: agente %q, persona %q", via[agente.ID], via[persona.ID])
	}
}

// Un mensaje retirado deja su lápida si el cliente la pide, y desaparece si no
// (command-and-control-548). La lápida no lleva cuerpo, y dice si lo escribió
// un agente; un aviso del sistema retirado no deja nada.
//
// Roturas que detecta: filtrar el retirado aunque se pida; devolver el cuerpo
// en la lápida; no marcar al agente; dejar lápida de un aviso del sistema; o
// que la lectura de siempre empiece a traer lápidas (Tauri las pintaría vacías).
func TestAWithdrawnMessageLeavesATombstoneOnlyWhenAsked(t *testing.T) {
	db, cleanup := chatFollowDB(t)
	defer cleanup()
	chat := NewChatService(repository.NewChatRepository(db), nil)

	agente, _ := chat.ReplyVia(domain.ViaMCP, "esp-1", "org-1", ana, "secreto del agente", "")
	persona, _ := chat.Reply("esp-1", "org-1", ana, "secreto de la persona", "")
	if err := chat.Withdraw(agente.ID, ana, false); err != nil {
		t.Fatal(err)
	}
	if err := chat.Withdraw(persona.ID, ana, false); err != nil {
		t.Fatal(err)
	}

	normal, err := chat.List("esp-1", "", time.Time{}, 50)
	if err != nil {
		t.Fatal(err)
	}
	if len(normal) != 0 {
		t.Fatalf("la lectura de siempre trajo %d líneas retiradas", len(normal))
	}
	con, err := chat.ListWithTombstones("esp-1", "", time.Time{}, 50)
	if err != nil {
		t.Fatal(err)
	}
	if len(con) != 2 {
		t.Fatalf("lápidas: %d, quería 2", len(con))
	}
	for _, m := range con {
		if m.Body != "" || m.WithdrawnAt == nil {
			t.Fatalf("lápida con cuerpo %q o sin fecha", m.Body)
		}
		if m.WithdrawnByAgent != (m.ID == agente.ID) {
			t.Fatalf("firma del agente mal en %s: %v", m.ID, m.WithdrawnByAgent)
		}
	}
	buscada, err := chat.ListWithTombstones("esp-1", "secreto", time.Time{}, 50)
	if err != nil || len(buscada) != 0 {
		t.Fatalf("una búsqueda no lleva lápidas: %d, %v", len(buscada), err)
	}
}

// A token with its own identity signs its channel lines with it, and keeps
// the token's id; the same name never reaches a line the app wrote
// (command-and-control-669).
//
// Breakages it catches: not storing the name or the token id; not reading the
// name back; signing an app line as the agent; a nameless token inventing
// one; the mention notice still signed with the owner's name.
func TestAnAgentWithANameSignsItsChannelLines(t *testing.T) {
	db, cleanup := chatFollowDB(t)
	defer cleanup()
	var notices []domain.Aviso
	chat := NewChatService(repository.NewChatRepository(db), nil).
		WithNotifier(notifierFunc(func(a domain.Aviso) { notices = append(notices, a) }))
	stamp := &domain.AgentStamp{Name: "foundry-ana", TokenID: "tok-1"}

	bot, err := chat.ReplyAs(domain.ViaMCP, stamp, "esp-1", "org-1", ana, "Listo, @bea", "")
	if err != nil {
		t.Fatal(err)
	}
	if bot.Agent == nil || bot.Agent.Name != "foundry-ana" {
		t.Fatalf("the answer to the write: %+v", bot.Agent)
	}
	app, _ := chat.ReplyAs(domain.ViaApp, stamp, "esp-1", "org-1", ana, "yo misma", "")
	nameless, _ := chat.ReplyAs(domain.ViaMCP, &domain.AgentStamp{TokenID: "tok-2"}, "esp-1", "org-1", ana, "sin nombre", "")
	quotesBot, _ := chat.ReplyAs(domain.ViaApp, nil, "esp-1", "org-1", ana, "gracias", bot.ID)
	quotesApp, _ := chat.ReplyAs(domain.ViaApp, nil, "esp-1", "org-1", ana, "eso", app.ID)

	msgs, err := chat.List("esp-1", "", time.Time{}, 50)
	if err != nil {
		t.Fatal(err)
	}
	agent := map[string]string{}
	quoted := map[string]string{}
	for _, m := range msgs {
		if m.Agent != nil {
			agent[m.ID] = m.Agent.Name
		}
		if m.ReplyTo != nil && m.ReplyTo.Agent != nil {
			quoted[m.ID] = m.ReplyTo.Agent.Name
		}
	}
	if agent[bot.ID] != "foundry-ana" || agent[app.ID] != "" || agent[nameless.ID] != "" {
		t.Fatalf("read back: %v", agent)
	}
	if quoted[quotesBot.ID] != "foundry-ana" || quoted[quotesApp.ID] != "" {
		t.Fatalf("a quote of the agent's line is signed by its owner: %v", quoted)
	}
	var token string
	db.Raw(`SELECT agent_token_id FROM chat_messages WHERE id = ?`, bot.ID).Scan(&token)
	if token != "tok-1" {
		t.Fatalf("token id stored: %q", token)
	}
	signed := 0
	for _, n := range notices {
		d := n.Detail.(map[string]any)
		if d["messageId"] != bot.ID {
			continue
		}
		if !strings.HasPrefix(n.Body, "foundry-ana: ") || d["author"] != "foundry-ana" {
			t.Fatalf("a notice of the agent's line is signed by its owner: %+v", n)
		}
		signed++
	}
	if signed == 0 {
		t.Fatal("the agent's line told nobody")
	}
}

func TestAnAgentWithANameSignsItsDirectLines(t *testing.T) {
	db, cleanup := dmDB(t)
	defer cleanup()
	repo := repository.NewDMRepository(db)
	var notices []domain.Aviso
	dms := NewDMService(repo, events.NewHub()).
		WithNotifier(notifierFunc(func(a domain.Aviso) { notices = append(notices, a) }))
	c, _ := repo.OpenWith("org-1", "u-ana", "u-bea")

	bot, err := dms.ReplyAs(domain.ViaMCP, &domain.AgentStamp{Name: "foundry-ana", TokenID: "tok-1"}, c.ID, "u-ana", "PR listo", "")
	if err != nil {
		t.Fatal(err)
	}
	app, _ := dms.ReplyAs(domain.ViaApp, &domain.AgentStamp{Name: "foundry-ana"}, c.ID, "u-ana", "café", "")
	quotesBot, _ := dms.ReplyAs(domain.ViaApp, nil, c.ID, "u-bea", "gracias", bot.ID)
	quotesApp, _ := dms.ReplyAs(domain.ViaApp, nil, c.ID, "u-bea", "eso", app.ID)
	msgs, err := repo.List(c.ID, time.Time{}, time.Time{}, 50)
	if err != nil {
		t.Fatal(err)
	}
	agent := map[string]string{}
	quoted := map[string]string{}
	for _, m := range msgs {
		if m.Agent != nil {
			agent[m.ID] = m.Agent.Name
		}
		if m.ReplyTo != nil && m.ReplyTo.Agent != nil {
			quoted[m.ID] = m.ReplyTo.Agent.Name
		}
	}
	if agent[bot.ID] != "foundry-ana" || agent[app.ID] != "" {
		t.Fatalf("read back: %v", agent)
	}
	if quoted[quotesBot.ID] != "foundry-ana" || quoted[quotesApp.ID] != "" {
		t.Fatalf("a quote of the agent's line is signed by its owner: %v", quoted)
	}
	var token string
	db.Raw(`SELECT agent_token_id FROM dm_messages WHERE id = ?`, bot.ID).Scan(&token)
	if token != "tok-1" {
		t.Fatalf("token id stored: %q", token)
	}
	if len(notices) == 0 || notices[0].TitleArgs["who"] != "foundry-ana" {
		t.Fatalf("the notice is signed by the agent: %+v", notices)
	}
}
