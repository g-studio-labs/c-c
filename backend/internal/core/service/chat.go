package service

import (
	"errors"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// ErrNotTheAuthor: editing or withdrawing somebody else's words.
//
// The same rule the item threads apply, and for the same reason: rewriting what
// another person said is not a permission an org role should grant. A superadmin
// is the one exception, as elsewhere.
var ErrNotTheAuthor = errors.New("only the author can change this message")

// ErrNotAUserMessage: rewriting a line nobody wrote.
//
// Its own error, and checked **before** authorship, because the two refusals
// are different answers and the app renders them differently: "you are not the
// author" hides the menu on somebody else's message, this one hides it on
// everybody's. A system line that looks unforgeable and whose text anyone can
// edit is worse than not having one.
//
// A superadmin is not the exception here, unlike everywhere else: this is a
// record of something that happened, and the cleanup a superadmin does to a
// person's words has no meaning applied to it.
var ErrNotAUserMessage = errors.New("a system message is nobody's to rewrite")

// ErrBadReaction: un emoji fuera del juego que se acepta (domain.ReactionEmojis).
var ErrBadReaction = errors.New("that reaction is not one of the accepted emoji")

// broadcast is a message about to be announced — to the bus, and to the inbox.
//
// A struct rather than eight positional arguments because the last two arrived
// together and are easy to confuse: `body` is the markdown that goes in the
// channel, `notice` the flat line that goes in the inbox. Side by side in a
// call, swapping them compiles.
type broadcast struct {
	orgID, spaceID, messageID, actorID string
	kind                               domain.ChatKind
	body                               string
	// notice is the inbox line for a message whose body can't make one.
	//
	// Empty for a person's message, where Adelanto() takes it from the body.
	// There is no markdown parser on this server and this is the honest answer
	// to that: whoever writes a system line writes both versions of it, rather
	// than the inbox showing somebody a raw `[watch it](cac:recording/…)`.
	notice   string
	mentions []string
	// edited: la línea ya estaba y cambió. Viaja en el evento para que la app
	// refresque sin anunciarla otra vez.
	edited bool
	// repliedTo: quien escribió lo que esta línea contesta. Se le avisa como a
	// alguien nombrado — le están hablando a él —, salvo que sea quien escribe.
	repliedTo string
	// via: por dónde entró la línea, para decir en el evento si la escribió un
	// agente.
	via string
	// agentName: the token identity that wrote it; it signs the line instead
	// of the owner's name.
	agentName string
}

// detail: lo que el evento del diario lleva de esta línea y la campana no
// cabe: el texto **entero**, no el adelanto de 400 caracteres del aviso.
func (b broadcast) detail(author string) map[string]any {
	d := map[string]any{
		"spaceId": b.spaceID, "messageId": b.messageID, "author": author,
		"viaAgent": b.via == domain.ViaMCP,
	}
	if b.agentName != "" {
		d["agentName"] = b.agentName
	}
	putText(d, "text", b.body)
	return d
}

type ChatService struct {
	repo     *repository.ChatRepository
	hub      *events.Hub
	notifier Notifier
}

func NewChatService(repo *repository.ChatRepository, hub *events.Hub) *ChatService {
	return &ChatService{repo: repo, hub: hub}
}

// WithNotifier records mentions, so being named survives closing the app.
// Only mentions: a channel message is for everyone in it, and an inbox row per
// person per message would turn the inbox into the channel.
func (s *ChatService) WithNotifier(n Notifier) *ChatService {
	s.notifier = n
	return s
}

// publish tells the consoles of one organization that a channel moved.
//
// Deliberately the hub and nothing else. The other publisher in this codebase,
// emitItemEvent, also dispatches the tenant's webhook — reaching for it here
// would put a private team conversation on a client's doorstep. Chat has no
// audience outside cac, so it uses the narrow path on purpose, and this comment
// is here so nobody "unifies" the two later.
//
// actorId rides along from day one. Every console in the organization hears this
// stream, including the one that just typed the message, and without a name on
// the event the app announces it back at its author — a bug this codebase found
// the hard way the day before this feature was written.
func (s *ChatService) publish(b broadcast) {
	if b.orgID == "" {
		return
	}
	// El bus y la bandeja son dos trabajos distintos, y por eso se guardan por
	// separado. Estaban bajo la misma condición: sin bus no se anotaba **ni
	// una** notificación, así que una configuración sin Valkey dejaba de avisar
	// a todo el mundo sin dar ningún error. Nadie lo habría visto hasta que
	// alguien se quejara de no enterarse de nada.
	if s.hub != nil {
		s.publicarAlStream(b)
	}
	// Corregir o retirar no es decir algo nuevo: se avisa por el bus, marcado
	// como edición, para que quien tiene el canal delante lo vea cambiar, pero
	// no deja fila en la campana ni push al teléfono. Hasta el 19-nov-2026 una
	// corrección contaba como mensaje nuevo, y la app de Tauri lo anunciaba
	// otra vez (command-and-control-418).
	if !b.edited {
		s.anotarAvisos(b)
	}
}

// quienHabla: el rótulo del canal y el nombre con el que firmar, **si hay
// alguien firmando**.
//
// Un mensaje del sistema no tiene autor que enseñar aunque tenga actor: la
// columna guarda a quien grabó, y anteponer ese nombre convertiría «Grabación
// lista» en «Jose: Grabación lista», que dice exactamente lo contrario de lo
// que la línea es. Se resuelve una vez y lo usan los dos caminos —el bus y la
// bandeja— para que no puedan discrepar.
func (s *ChatService) speaker(b broadcast) (channel, author string) {
	channel, author = s.repo.Rotulos(b.spaceID, b.actorID)
	if b.kind == domain.ChatKindSystem {
		return channel, ""
	}
	if b.agentName != "" {
		return channel, b.agentName
	}
	return channel, author
}

// laLinea: el texto de una línea de aviso, ya recortado.
//
// El del sistema llega escrito desde quien publica, porque su cuerpo es
// markdown con un enlace `cac:` dentro y ahí no hay nada que recortar que se
// lea bien.
func (b broadcast) noticeLine() string {
	if b.kind == domain.ChatKindSystem {
		return Adelanto(b.notice)
	}
	return Adelanto(b.body)
}

func (s *ChatService) publicarAlStream(b broadcast) {
	channel, author := s.speaker(b)
	s.hub.Publish(events.Event{
		Type:  "chat:message",
		OrgID: b.orgID,
		Data: map[string]any{
			"spaceId": b.spaceID, "messageId": b.messageID, "actorId": b.actorID,
			// El kind, para que el eco se filtre bien al otro lado. `actorId`
			// es quien provocó la línea, así que en una del sistema la consola
			// de esa persona la tomaría por suya y no la pintaría nunca — que
			// es justo a quien más le interesa ver que su grabación ya está.
			"kind": b.kind,
			// El canal, quién escribe y un adelanto del texto, para que el
			// aviso del sistema diga algo. Sin esto la consola sólo tenía un
			// id de espacio y anunciaba «New message in a channel».
			"spaceName": channel, "authorName": author, "preview": b.noticeLine(),
			// Who was named. Sent to the whole organization along with the rest
			// of the event — the channel is theirs to read anyway — and each
			// console decides whether it is being spoken to. Nothing private
			// travels here: these are ids of people who share this channel.
			"mentions": b.mentions,
			// A quién se contesta, para que su consola le avise como a una
			// mención y no como a una línea más del canal.
			"repliedTo": b.repliedTo,
			"edited":    b.edited,
			"agentName": b.agentName,
		},
	})
}

// isOwnLine: the line was typed by the person it is attributed to. A line an
// agent identity wrote is stored under its owner's account but the owner did
// not type it, so they are told about it like anybody else.
func (b broadcast) isOwnLine(uid string) bool {
	return uid == b.actorID && b.agentName == ""
}

func (s *ChatService) anotarAvisos(b broadcast) {
	if s.notifier == nil {
		return
	}
	// Con qué se rellenan los avisos. Si el canal no tiene nombre —borrado a
	// medio camino— se dice «a channel» y el aviso sigue sirviendo para algo.
	channel, author := s.speaker(b)
	where := "a channel"
	if channel != "" {
		where = "#" + channel
	}
	// «Quién: qué», que es como se lee un chat. Sin autor conocido queda sólo
	// el texto, que sigue siendo lo más informativo de los dos — y el sistema
	// no tiene autor que anteponer, ver `quienHabla`.
	line := b.noticeLine()
	if author != "" && line != "" {
		line = author + ": " + line
	} else if author != "" {
		line = author
	}
	for _, uid := range b.mentions {
		// Not the author: being told you named somebody is the app talking to
		// itself, and this codebase has already shipped that bug once.
		if b.isOwnLine(uid) {
			continue
		}
		// ViaApp fijo: hoy ninguna herramienta del MCP escribe en un canal. El
		// día que exista una, este servicio tendrá que recibir el contexto de
		// la petición — si no, un mensaje del agente se pintará como tuyo.
		s.notifier.Notify(domain.Aviso{
			UserID: uid, OrgID: b.orgID, Kind: "chat:mention",
			TitleKey:  "notify.chat.mentioned",
			TitleArgs: map[string]string{"where": where},
			Body:      line,
			Link:      "/chat?space=" + b.spaceID, Via: domain.ViaApp,
			// Mismo grupo que un mensaje corriente: una mención pasa **en el
			// canal**, no en un sitio aparte. El rótulo va sin el envoltorio,
			// que es del título de la fila y no del nombre del canal.
			Group: domain.ChannelGroup(b.spaceID), Label: where,
			Detail: b.detail(author),
		})
	}

	// A quien le contestan, como a quien nombran, y con su título. Si además lo
	// nombraron, ya tiene su aviso: uno basta.
	if b.repliedTo != "" && !b.isOwnLine(b.repliedTo) && !slices.Contains(b.mentions, b.repliedTo) {
		s.notifier.Notify(domain.Aviso{
			UserID: b.repliedTo, OrgID: b.orgID, Kind: "chat:mention",
			TitleKey:  "notify.chat.replied",
			TitleArgs: map[string]string{"where": where},
			Body:      line,
			Link:      "/chat?space=" + b.spaceID, Via: domain.ViaApp,
			Group: domain.ChannelGroup(b.spaceID), Label: where,
			Detail: b.detail(author),
		})
	}

	// Y a quien sigue el canal, por lo corriente. Sólo a quien lo sigue: avisar
	// a todo el espacio de cada línea convierte la bandeja en una copia del
	// chat, y cuarenta mensajes de un canal ajeno tapan la mención que sí te
	// buscaba. Sin repetir a los ya nombrados, que acaban de recibir el suyo.
	named := make(map[string]bool, len(b.mentions))
	for _, uid := range b.mentions {
		named[uid] = true
	}
	if b.repliedTo != "" {
		named[b.repliedTo] = true
	}
	followers, err := s.repo.Followers(b.spaceID)
	if err != nil {
		return
	}
	// The owner of the identity that wrote the line hears it if they follow
	// the channel or have ever spoken in it themselves.
	if b.agentName != "" && !slices.Contains(followers, b.actorID) {
		if wrote, err := s.repo.HasWrittenAsPerson(b.spaceID, b.actorID); err == nil && wrote {
			followers = append(followers, b.actorID)
		}
	}
	for _, uid := range followers {
		if b.isOwnLine(uid) || named[uid] {
			continue
		}
		// La clase de siempre, **también para el sistema**. Una `chat:system`
		// nueva no está en `Allows()`, así que caería en la casilla DESCONOCIDA
		// de las preferencias y nadie podría apagarla; y salirse del canal —que
		// es lo que alguien hace cuando no quiere saber de esto— dejaría de
		// silenciarla. Lo que se anuncia es una línea del canal, se llame como
		// se llame.
		s.notifier.Notify(domain.Aviso{
			UserID: uid, OrgID: b.orgID, Kind: "chat:message",
			Title: where, Body: line,
			Link: "/chat?space=" + b.spaceID, Via: domain.ViaApp,
			Group: domain.ChannelGroup(b.spaceID), Label: where,
			Detail: b.detail(author),
		})
	}
}

// Follow / Unfollow / Following: quién quiere enterarse de lo que se hable
// aquí. La autorización por pertenencia a la organización la aplica el handler,
// igual que en el resto del módulo.
func (s *ChatService) Follow(spaceID, userID string) error {
	return s.repo.Follow(spaceID, userID)
}

func (s *ChatService) Unfollow(spaceID, userID string) error {
	return s.repo.Unfollow(spaceID, userID)
}

func (s *ChatService) Following(userID string) ([]string, error) {
	return s.repo.FollowedSpaces(userID)
}

// mentioned answers who this body actually names.
//
// The ids come out of text the author typed, so they are asserted and nothing
// more. Anyone not in this organization is dropped rather than refused: naming
// a stranger is not an error worth failing a message over, it just doesn't ping
// anybody.
func (s *ChatService) mentioned(orgID, body string) []string {
	named := domain.ExtractMentions(body)
	if len(named) == 0 {
		return nil
	}
	ok, err := s.repo.MembersOf(orgID, named)
	if err != nil {
		// A message that sends is better than a message refused because the
		// membership lookup blinked; it simply pings nobody.
		return nil
	}
	return ok
}

// linkHandMentions convierte cada `@usuario` escrito a mano que sea miembro de
// la organización en el enlace que escribe el menú de `@` de la app, antes de
// guardar. Así avisa (ver `mentioned`) y se pinta como mención venga de donde
// venga: el MCP y quien escribe a mano mandan texto, no enlaces.
//
// Si la consulta falla, el cuerpo se guarda como llegó: mejor un mensaje sin
// aviso que un mensaje rechazado, como en `mentioned`.
func (s *ChatService) linkHandMentions(orgID, body string) string {
	names := domain.HandMentions(body)
	if len(names) == 0 {
		return body
	}
	found, err := s.repo.MentionTargets(orgID, names)
	if err != nil || len(found) == 0 {
		return body
	}
	members := make(map[string]domain.MentionTarget, len(found))
	for _, t := range found {
		members[t.Username] = t
	}
	return domain.LinkHandMentions(body, members)
}

// List: el canal, y con `query` sólo las líneas que la contienen.
//
// Buscar **dentro de un canal** y no en toda la organización: la búsqueda
// global ya existe en la paleta, sin ancla, y ésta contesta la otra pregunta —
// «¿dónde lo dijimos, aquí?». El filtro vive en el servidor porque el hilo va
// paginado; en el cliente sólo encontraría lo de la última página.
func (s *ChatService) List(spaceID, query string, before time.Time, limit int) ([]domain.ChatMessageResponse, error) {
	return s.repo.List(spaceID, query, before, limit)
}

// ListWithTombstones: el canal con lo retirado como lápida (ver el repositorio).
func (s *ChatService) ListWithTombstones(spaceID, query string, before time.Time, limit int) ([]domain.ChatMessageResponse, error) {
	return s.repo.ListWithTombstones(spaceID, query, before, limit)
}

// Post writes a person's line. The kind is fixed here and nowhere else.
func (s *ChatService) Post(spaceID, orgID, userID, body string) (*domain.ChatMessage, error) {
	return s.Reply(spaceID, orgID, userID, body, "")
}

// ErrReplyElsewhere: lo que se quiere contestar no es una línea viva de este
// hilo. Lo mismo si no existe, si se retiró o si es de otro canal — no se
// distingue, para no contestar preguntas sobre hilos ajenos.
var ErrReplyElsewhere = errors.New("the message you reply to is not in this thread")

// Reply writes a person's line that answers another one of the same channel.
// Con replyToID vacío es Post.
//
// **La guarda es el canal.** El id llega de fuera, y la cita se lee con un
// join que no mira de qué canal es lo citado: sin esta comprobación,
// contestar a un id de otro canal —de otra org— enseñaría aquí un trozo de
// su texto. Un mensaje retirado tampoco: retirar es dejar de enseñarlo.
func (s *ChatService) Reply(spaceID, orgID, userID, body, replyToID string) (*domain.ChatMessage, error) {
	return s.ReplyVia(domain.ViaApp, spaceID, orgID, userID, body, replyToID)
}

// ReplyVia es Reply diciendo por dónde entró (ver domain/via.go): un agente
// escribe con el token de la persona, y la línea lo dice.
func (s *ChatService) ReplyVia(via, spaceID, orgID, userID, body, replyToID string) (*domain.ChatMessage, error) {
	return s.ReplyAs(via, nil, spaceID, orgID, userID, body, replyToID)
}

// ReplyAs is ReplyVia with the agent that wrote it (AgentStampFor): a line
// from a token with its own identity keeps that name and the token's id.
func (s *ChatService) ReplyAs(via string, agent *domain.AgentStamp, spaceID, orgID, userID, body, replyToID string) (*domain.ChatMessage, error) {
	via = domain.NormalizeVia(via)
	if replyToID == "" {
		return s.write(domain.ChatKindUser, spaceID, orgID, userID, body, "", nil, "", via, agent)
	}
	target, err := s.repo.Find(replyToID)
	if err != nil || target.SpaceID != spaceID {
		return nil, ErrReplyElsewhere
	}
	// A una línea del sistema se puede contestar, pero no se avisa a nadie:
	// su autor es quien la provocó, no quien la dijo.
	repliedTo := target.AuthorUserID
	if target.Kind == domain.ChatKindSystem {
		repliedTo = ""
	}
	return s.write(domain.ChatKindUser, spaceID, orgID, userID, body, "", &target.ID, repliedTo, via, agent)
}

// PostSystem writes a line that nobody typed.
//
// **The only door to `system`, on purpose.** ChatMessageRequest gains no field
// and Post takes no kind parameter: if the kind could arrive from outside, a
// line that claims to be from cac would be a line anybody can write, and it
// would be worth exactly as much as one that says so in its own text.
//
// Two strings because a channel and an inbox read differently. `body` is
// markdown and may carry a `cac:` link; `notice` is the flat sentence that goes
// in the notification, written by the caller because this server has no
// markdown parser to make one from the other.
//
// `actorID` is a real person: whoever's action produced the line. It is what
// makes the row legal against `not null`, what an app that predates `kind`
// signs the line with, and — because they caused it — who is not notified
// about it.
func (s *ChatService) PostSystem(spaceID, orgID, actorID, body, notice string) (*domain.ChatMessage, error) {
	return s.write(domain.ChatKindSystem, spaceID, orgID, actorID, body, notice, nil, "", domain.ViaApp, nil)
}

func (s *ChatService) write(
	kind domain.ChatKind, spaceID, orgID, actorID, body, notice string,
	replyToID *string, repliedTo string, via string, agent *domain.AgentStamp,
) (*domain.ChatMessage, error) {
	if kind == domain.ChatKindUser {
		body = s.linkHandMentions(orgID, body)
	}
	m := &domain.ChatMessage{
		SpaceID: spaceID, OrgID: orgID, AuthorUserID: actorID, Body: body, Kind: kind,
		ReplyToID: replyToID, Via: via,
	}
	if kind == domain.ChatKindUser {
		m.AgentName, m.AgentTokenID = domain.StampedAgent(domain.NormalizeVia(via), agent)
		m.Agent = domain.MessageAgentOf(m.AgentName)
	}
	m.ID = uuid.NewString()
	if err := s.repo.Create(m); err != nil {
		return nil, err
	}
	s.publish(broadcast{
		orgID: orgID, spaceID: spaceID, messageID: m.ID, actorID: actorID,
		kind: kind, body: body, notice: notice,
		// Las menciones se leen del cuerpo también aquí: si algún día una línea
		// del sistema nombra a alguien, que le llegue. Hoy ninguna lo hace.
		mentions:  s.mentioned(orgID, body),
		repliedTo: repliedTo, via: domain.NormalizeVia(via), agentName: m.AgentName,
	})
	if kind == domain.ChatKindUser {
		s.wakeAgents(m, repliedTo)
	}
	return m, nil
}

// maxAgentRun bounds how long agent-written lines may keep waking agents: a
// line an agent wrote wakes the seated identities only while the run of
// consecutive agent-written lines ending in it is shorter than this. A line a
// person wrote always wakes and starts the count again.
const maxAgentRun = 4

// wakeAgents writes `agent:message` in the owner's journal for each identity
// seated on the channel. Not through `anotarAvisos`: the owner who writes must
// hear it too (the notifier skips the author), and there is no bell row. The
// identity that wrote the line is skipped, so an agent never wakes itself.
func (s *ChatService) wakeAgents(m *domain.ChatMessage, repliedTo string) {
	if journalOut == nil {
		return
	}
	if m.AgentName != "" {
		// The line is already stored, so the run includes it.
		if run, err := s.repo.AgentRun(m.SpaceID, maxAgentRun); err != nil || run >= maxAgentRun {
			if err != nil {
				lg.Warn("chat: could not measure the run of agent lines: " + err.Error())
			}
			return
		}
	}
	seated, err := s.repo.SeatedAgents(m.SpaceID)
	if err != nil || len(seated) == 0 {
		if err != nil {
			lg.Warn("chat: could not read the seated agents: " + err.Error())
		}
		return
	}
	channel, person := s.repo.Rotulos(m.SpaceID, m.AuthorUserID)
	author := map[string]any{"id": m.AuthorUserID, "name": person}
	if m.AgentName != "" {
		author["agentName"] = m.AgentName
	}
	for _, a := range seated {
		if m.AgentTokenID != "" && m.AgentTokenID == a.ID {
			continue
		}
		data := map[string]any{
			"spaceId": m.SpaceID, "spaceName": channel, "messageId": m.ID,
			"author": author,
			"agent":  map[string]any{"tokenId": a.ID, "name": a.Name},
			"link":   "/chat?space=" + m.SpaceID,
		}
		putText(data, "body", m.Body)
		if m.ReplyToID != nil {
			data["repliedTo"] = map[string]any{"messageId": *m.ReplyToID, "authorId": repliedTo}
		}
		_, _, _ = journalOut.Append(domain.UserEventInput{
			UserID: a.OwnerID, OrgID: m.OrgID, Type: domain.UserEventAgentMessage, Mine: true,
			Key: "agent:message:" + m.ID + ":" + a.ID, Data: data,
		})
	}
}

// Agents: the identities seated on a channel.
func (s *ChatService) Agents(spaceID string) ([]domain.TaskAgent, error) {
	return s.repo.SeatedAgents(spaceID)
}

// SetAgents replaces the identities seated on a channel, under the rules of
// agent assignees on a task (TaskService.setAgents): each one added or removed
// must be the actor's own token, and its owner a member of the organization.
func (s *ChatService) SetAgents(spaceID, orgID, actorID string, tokenIDs []string) ([]domain.TaskAgent, error) {
	want := []string{}
	seen := map[string]bool{}
	for _, id := range tokenIDs {
		if id = strings.TrimSpace(id); id != "" && !seen[id] {
			seen[id] = true
			want = append(want, id)
		}
	}
	before, err := s.repo.SeatedAgentIDs(spaceID)
	if err != nil {
		return nil, err
	}
	had := map[string]bool{}
	for _, id := range before {
		had[id] = true
	}
	var changed []string
	for _, id := range want {
		if !had[id] {
			changed = append(changed, id)
		}
	}
	for _, id := range before {
		if !seen[id] {
			changed = append(changed, id)
		}
	}
	tokens, err := s.repo.TokensByID(changed)
	if err != nil {
		return nil, err
	}
	byID := map[string]domain.PersonalAccessToken{}
	for _, t := range tokens {
		byID[t.ID] = t
	}
	for _, id := range changed {
		t, ok := byID[id]
		if !seen[id] {
			// A token revoked in between leaves no owner to ask.
			if ok && t.UserID != actorID {
				return nil, ErrAgentNotYours
			}
			continue
		}
		if !ok || t.AgentName == "" {
			return nil, ErrAgentNotFound
		}
		if t.UserID != actorID {
			return nil, ErrAgentNotYours
		}
		if member, err := s.repo.MembersOf(orgID, []string{t.UserID}); err != nil {
			return nil, err
		} else if len(member) == 0 {
			return nil, ErrAssigneeNotMember
		}
	}
	if err := s.repo.SetSeatedAgents(spaceID, want); err != nil {
		return nil, err
	}
	return s.repo.SeatedAgents(spaceID)
}

// authoredBy answers whether this caller may change this message.
func authoredBy(m *domain.ChatMessage, by domain.MessageChanger) bool {
	return m.AuthorUserID == by.UserID || by.MayChangeOthers()
}

func (s *ChatService) Edit(messageID, userID string, superadmin bool, body string) error {
	return s.EditAs(domain.MessageChanger{UserID: userID, Superadmin: superadmin}, messageID, body)
}

// EditAs corrige un mensaje diciendo quién lo corrige y por dónde
// (command-and-control-547).
func (s *ChatService) EditAs(by domain.MessageChanger, messageID, body string) error {
	m, err := s.repo.Find(messageID)
	if err != nil {
		return err
	}
	body = s.linkHandMentions(m.OrgID, body)

	// Antes que el autor, y no después: la línea del sistema lleva el id de
	// quien grabó, así que la comprobación de autoría **le diría que sí**. Ese
	// es el orden entero del asunto.
	if m.Kind != domain.ChatKindUser {
		return ErrNotAUserMessage
	}
	if !authoredBy(m, by) {
		return ErrNotTheAuthor
	}
	if err := s.repo.Rewrite(messageID, body, by.WrittenVia()); err != nil {
		return err
	}
	// Same event as a new message: the receiver reloads the channel either way,
	// and a second event type would be two things to handle for one outcome.
	// Marked as an edit, so it is not announced as new nor rings the bell (see
	// `publish`).
	s.publish(broadcast{
		orgID: m.OrgID, spaceID: m.SpaceID, messageID: m.ID, actorID: by.UserID,
		kind: m.Kind, body: body, mentions: s.mentioned(m.OrgID, body), edited: true,
	})
	s.announceEdit(m, by, body)
	return nil
}

// announceEdit: «Ana editó su mensaje», a quien el original avisó por su
// nombre —los que nombraba y aquel a quien contestaba—, y a nadie más
// (command-and-control-547). No a quien sigue el canal: una corrección no es
// algo nuevo que decir en él, y la campana no es una copia del chat.
//
// Sólo si quien corrige es el autor: lo que limpia un superadmin no es «su
// mensaje». Lleva el texto nuevo como los avisos de canal, que ya lee toda la
// organización.
func (s *ChatService) announceEdit(original *domain.ChatMessage, by domain.MessageChanger, body string) {
	if s.notifier == nil || original.AuthorUserID != by.UserID {
		return
	}
	told := s.mentioned(original.OrgID, original.Body)
	if original.ReplyToID != nil {
		if target, err := s.repo.Find(*original.ReplyToID); err == nil &&
			target.Kind == domain.ChatKindUser && !slices.Contains(told, target.AuthorUserID) {
			told = append(told, target.AuthorUserID)
		}
	}
	if len(told) == 0 {
		return
	}
	channel, author := s.repo.Rotulos(original.SpaceID, by.UserID)
	where := "a channel"
	if channel != "" {
		where = "#" + channel
	}
	key := "notify.message.edited.in"
	if by.AsAgent() {
		key = "notify.message.edited.agent.in"
	}
	for _, uid := range told {
		if uid == by.UserID {
			continue
		}
		s.notifier.Notify(domain.Aviso{
			UserID: uid, OrgID: original.OrgID, Kind: domain.MessageEditedChat,
			TitleKey:  key,
			TitleArgs: map[string]string{"who": author, "where": where},
			Body:      Adelanto(body),
			Link:      "/chat?space=" + original.SpaceID, Via: by.WrittenVia(),
			Group: domain.ChannelGroup(original.SpaceID), Label: where,
			Detail: editedDetail(map[string]any{
				"spaceId": original.SpaceID, "messageId": original.ID, "author": author,
				"viaAgent": by.AsAgent(), "edited": true,
			}, body),
		})
	}
}

// UpdateSystem reescribe una línea del sistema: el resumen de una llamada
// cuando su grabación queda lista (ver CallSessionService.RecordingReady).
//
// **Sin bandeja**: la línea ya avisó al ponerse, y que la grabación esté
// lista no es otra línea del canal. Sólo el evento, marcado como edición, para
// que quien lo tenga abierto lo vea cambiar.
func (s *ChatService) UpdateSystem(messageID, body string) error {
	m, err := s.repo.Find(messageID)
	if err != nil {
		return err
	}
	if m.Kind != domain.ChatKindSystem {
		return ErrNotAUserMessage
	}
	if err := s.repo.UpdateBody(messageID, body); err != nil {
		return err
	}
	if s.hub != nil {
		s.publicarAlStream(broadcast{
			orgID: m.OrgID, spaceID: m.SpaceID, messageID: m.ID, actorID: m.AuthorUserID,
			kind: m.Kind, body: body, edited: true,
		})
	}
	return nil
}

// RetractSystem retira el aviso del sistema que apuntaba a algo que ya no está.
//
// **Sin la guarda de `Withdraw`**, y a propósito: aquella existe para que una
// *persona* no reescriba ni borre un mensaje del sistema. Ésta la llama el
// servicio que acaba de borrar aquello de lo que el aviso hablaba, así que el
// mensaje ya no describe nada.
//
// No lleva autor ni permisos porque no los necesita: quien puede borrar una
// grabación ya pasó por su propia comprobación.
func (s *ChatService) RetractSystem(spaceID, ref string) error {
	n, err := s.repo.WithdrawSystemRef(spaceID, ref)
	if err != nil {
		return err
	}
	if n > 0 {
		lg.Info("chat: retracted " + strconv.FormatInt(n, 10) + " system notice(s) for " + ref)
	}
	return nil
}

func (s *ChatService) Withdraw(messageID, userID string, superadmin bool) error {
	return s.WithdrawAs(domain.MessageChanger{UserID: userID, Superadmin: superadmin}, messageID)
}

// ErrTokenWithdrawsOnlyAgentWords: un token quiso retirar lo que la persona
// tecleó en la app (command-and-control-547). Lo que escribió un agente lo
// puede retirar un agente; lo que dijo ella, sólo ella.
var ErrTokenWithdrawsOnlyAgentWords = errors.New("a token only withdraws what an agent wrote")

// WithdrawAs retira diciendo quién. Sin aviso en la campana, como siempre:
// retirar no es decir nada nuevo.
func (s *ChatService) WithdrawAs(by domain.MessageChanger, messageID string) error {
	m, err := s.repo.Find(messageID)
	if err != nil {
		return err
	}
	if m.Kind != domain.ChatKindUser {
		return ErrNotAUserMessage
	}
	if !authoredBy(m, by) {
		return ErrNotTheAuthor
	}
	if !by.MayWithdraw(m.CreatedVia) {
		return ErrTokenWithdrawsOnlyAgentWords
	}
	if err := s.repo.Withdraw(messageID); err != nil {
		return err
	}
	// A withdrawn message names nobody: pinging over something just retracted
	// would be the opposite of retracting it. Marked as an edit for the same
	// reason: the channel moves, nothing new was said.
	s.publish(broadcast{
		orgID: m.OrgID, spaceID: m.SpaceID, messageID: m.ID, actorID: by.UserID,
		kind: m.Kind, edited: true,
	})
	return nil
}

// React pone o quita un emoji en un mensaje del canal.
//
// **El mensaje tiene que ser de `spaceID`**, que es el canal que el handler
// autorizó. Sin esa comprobación, quien puede leer un canal reaccionaría a un
// mensaje de cualquier otro pasando su id en la ruta del suyo. Editar no la
// necesita porque ahí manda la autoría; aquí no hay autoría que mande.
//
// Una línea del sistema sí admite reacciones: celebrar que la grabación ya está
// es justo para lo que sirven.
func (s *ChatService) React(spaceID, messageID, userID, emoji string, on bool) error {
	if !domain.ValidReaction(emoji) {
		return ErrBadReaction
	}
	m, err := s.repo.Find(messageID)
	if err != nil {
		return err
	}
	if m.SpaceID != spaceID {
		return repository.ErrMessageNotFound
	}
	if err := s.repo.Reactions().Set(domain.ReactionChannel, m.ID, userID, emoji, on); err != nil {
		return err
	}
	// Su propio evento y no `chat:message`: ése cuenta como mensaje nuevo, y
	// una reacción no debe avisar a nadie ni marcar el canal como no leído.
	if s.hub != nil {
		s.hub.Publish(events.Event{
			Type:  "chat:reaction",
			OrgID: m.OrgID,
			Data:  map[string]any{"spaceId": m.SpaceID, "messageId": m.ID, "actorId": userID},
		})
	}
	return nil
}

// FillReactions cuenta las reacciones de una página ya leída, para quien la pide.
func (s *ChatService) FillReactions(msgs []domain.ChatMessageResponse, viewerID string) error {
	ids := make([]string, len(msgs))
	for i, m := range msgs {
		ids[i] = m.ID
	}
	por, err := s.repo.Reactions().Summaries(domain.ReactionChannel, ids, viewerID)
	if err != nil {
		return err
	}
	for i := range msgs {
		msgs[i].Reactions = por[msgs[i].ID]
		if msgs[i].WithdrawnAt != nil {
			msgs[i].Reactions = nil
		}
		if msgs[i].Reactions == nil {
			msgs[i].Reactions = []domain.ReactionSummary{}
		}
	}
	return nil
}

// Latest: la última línea de cada canal que esta persona puede ver.
func (s *ChatService) Latest(orgIDs []string, superadmin bool) ([]domain.ChatLatest, error) {
	return s.repo.LatestBySpace(orgIDs, superadmin)
}

func (s *ChatService) MarkRead(spaceID, userID string) error {
	return s.repo.MarkRead(spaceID, userID)
}

func (s *ChatService) Unread(userID string, orgIDs []string, superadmin bool) ([]domain.ChatUnread, error) {
	return s.repo.UnreadBySpace(userID, orgIDs, superadmin)
}

func (s *ChatService) AddAttachment(a *domain.ChatAttachment) error {
	return s.repo.CreateAttachment(a)
}

func (s *ChatService) FindAttachment(id string) (*domain.ChatAttachment, error) {
	return s.repo.FindAttachment(id)
}

// Media y Links: las pestañas del canal, leídas de los propios cuerpos. Por qué
// no hay tabla que las guarde está en `repository/chat.go`.
func (s *ChatService) Media(spaceID, query string, before time.Time, limit int) (*domain.ChatMediaPage, error) {
	return s.repo.MediaOf(spaceID, query, before, limit)
}

func (s *ChatService) Links(spaceID, query string, before time.Time, limit int) (*domain.ChatLinkPage, error) {
	return s.repo.LinksOf(spaceID, query, before, limit)
}

// Adelanto recorta un mensaje a lo que cabe en un aviso.
//
// Tres cosas, y las tres tienen su motivo:
//
//   - **Los saltos de línea se vuelven espacios.** Un aviso es una línea; con
//     un mensaje de varios párrafos, el sistema operativo recorta por el primer
//     salto y enseña una palabra suelta.
//   - **Se cuenta en runas, no en bytes.** Cortar por bytes parte una «ñ» o una
//     tilde por la mitad y deja un carácter roto al final de cada aviso en
//     castellano. Es el clásico que sólo se ve cuando el texto no es inglés.
//   - **Se avisa del recorte con «…»**, para que nadie lea media frase creyendo
//     que es entera.
func Adelanto(cuerpo string) string {
	const tope = 140

	limpio := strings.Join(strings.Fields(cuerpo), " ")
	runas := []rune(limpio)
	if len(runas) <= tope {
		return limpio
	}
	return strings.TrimRight(string(runas[:tope]), " ") + "…"
}

// editedDetail: el detalle de un aviso de corrección, con el texto recortado
// como en un mensaje nuevo (ver putText).
func editedDetail(d map[string]any, text string) map[string]any {
	putText(d, "text", text)
	return d
}
