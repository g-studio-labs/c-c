package service

import (
	"crypto/rand"
	"crypto/subtle"
	"errors"
	"fmt"
	"math/big"
	"slices"
	"strings"
	"time"

	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// «Mi PC»: ver domain/linked_pc.go.

var (
	ErrPCSessionKey   = errors.New("session-key")       // no es la sesión que dice ser
	ErrPCSessionTaken = errors.New("session-in-use")    // ese id ya está escuchando
	ErrPCTooMany      = errors.New("too-many-sessions") //
	ErrPCNotYours     = errors.New("assigned-elsewhere")
	ErrPCNoSession    = errors.New("session-gone")
	ErrPCEmpty        = errors.New("empty-message")
	ErrPCLinkGone     = errors.New("link-expired")
	ErrPCLinkUsed     = errors.New("link-used")
	ErrPCLinkPending  = errors.New("link-pending")
	ErrPCLinkRejected = errors.New("link-rejected")
)

// PCEvent avisa a las pantallas del dueño de que su conversación cambió. No va
// al diario: la escucha de tokens no lo recibe.
const PCEvent = "pc:message"

type LinkedPCService struct {
	repo  *repository.LinkedPCRepository
	auth  *AuthService
	tasks *repository.TaskRepository
	hub   *events.Hub
	now   func() time.Time
}

func NewLinkedPCService(repo *repository.LinkedPCRepository, auth *AuthService, tasks *repository.TaskRepository, hub *events.Hub) *LinkedPCService {
	return &LinkedPCService{repo: repo, auth: auth, tasks: tasks, hub: hub, now: time.Now}
}

// WithClock: otro reloj. Sólo para las pruebas.
func (s *LinkedPCService) WithClock(now func() time.Time) *LinkedPCService {
	s.now = now
	return s
}

func (s *LinkedPCService) announce(userID, pcID string) {
	if s.hub != nil {
		s.hub.Publish(events.Event{Type: PCEvent, UserID: userID, Data: map[string]string{"pcId": pcID}})
	}
}

// ─── El dueño ────────────────────────────────────────────────────────────────

// Connect crea el acceso de una máquina, o lo renueva si ya estaba: el de antes
// deja de valer en el acto.
func (s *LinkedPCService) Connect(userID, sessionID string, req domain.ConnectPCRequest) (*domain.ConnectPCResponse, error) {
	name := domain.CleanDeviceText(req.Name, 60)
	if name == "" {
		return nil, ErrPCEmpty
	}
	secret, err := repository.RandomDesktopSecret()
	if err != nil {
		return nil, err
	}
	token := domain.LinkedPCTokenPrefix + secret
	pc, err := s.repo.ByName(userID, name)
	switch {
	case errors.Is(err, repository.ErrPCNotFound):
		pc = &domain.LinkedPC{UserID: userID, Name: name}
		pc.ID = uuid.NewString()
	case err != nil:
		return nil, err
	}
	pc.OS, pc.TokenHash, pc.RevokedAt = req.OS, repository.HashPCSecret("token", token), nil
	pc.ConnectedBy = sessionID
	if err := s.repo.Save(pc); err != nil {
		return nil, err
	}
	if err := s.repo.DropSessions(pc.ID, ""); err != nil {
		return nil, err
	}
	view, err := s.view(pc)
	if err != nil {
		return nil, err
	}
	return &domain.ConnectPCResponse{PC: *view, Token: token}, nil
}

func (s *LinkedPCService) view(pc *domain.LinkedPC) (*domain.PCView, error) {
	live, err := s.repo.LiveSessions(pc.ID, s.now().Add(-domain.PCSessionLive))
	if err != nil {
		return nil, err
	}
	open, err := s.repo.Unanswered(pc.ID)
	if err != nil {
		return nil, err
	}
	v := &domain.PCView{ID: pc.ID, Name: pc.Name, OS: pc.OS, Listening: len(live) > 0,
		Sessions: []domain.PCSessionView{}, CreatedAt: pc.CreatedAt}
	for _, m := range open {
		if m.TakenAt == nil {
			v.Waiting++
		}
	}
	for _, x := range live {
		v.Sessions = append(v.Sessions, domain.PCSessionView{SessionID: x.SessionID, Name: x.Name, Topic: x.Topic, Primary: x.Primary})
	}
	return v, nil
}

func (s *LinkedPCService) List(userID string) ([]domain.PCView, error) {
	pcs, err := s.repo.ListByUser(userID)
	if err != nil {
		return nil, err
	}
	out := []domain.PCView{}
	for i := range pcs {
		v, err := s.view(&pcs[i])
		if err != nil {
			return nil, err
		}
		out = append(out, *v)
	}
	return out, nil
}

// Disconnect corta el acceso de la máquina y saca a sus teléfonos. La conversación se queda por si
// vuelve a conectarse con el mismo nombre.
func (s *LinkedPCService) Disconnect(pcID, userID string) error {
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return err
	}
	if err := s.repo.Disconnect(pcID, s.now()); err != nil {
		return err
	}
	s.auth.cutStreams(userID)
	return nil
}

// Messages reparte lo que haya que repartir y devuelve la conversación.
func (s *LinkedPCService) Messages(pcID, userID string) ([]domain.PCMessageView, error) {
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return nil, err
	}
	var out []domain.PCMessageView
	err := s.repo.Locked(pcID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		live, err := s.dispatch(tx, pc)
		if err != nil {
			return err
		}
		msgs, err := tx.Messages(pc.ID, 200)
		out = []domain.PCMessageView{}
		for _, m := range msgs {
			out = append(out, pcView(m, live))
		}
		return err
	})
	return out, err
}

func pcView(m domain.PCMessage, live []domain.PCSession) domain.PCMessageView {
	v := domain.PCMessageView{ID: m.ID, FromPC: m.FromPC, Body: m.Body, SessionID: m.SessionID,
		SessionName: m.SessionName, ReplyToID: m.ReplyToID, CreatedAt: m.CreatedAt}
	if m.FromPC {
		return v
	}
	alive := slices.ContainsFunc(live, func(x domain.PCSession) bool { return x.SessionID == m.SessionID })
	switch {
	case m.AnsweredAt != nil:
		v.State = domain.PCStateAnswered
	case m.TakenAt != nil && alive:
		v.State = domain.PCStateTaken
	case m.TakenAt != nil:
		v.State = domain.PCStateOrphaned
	case m.SessionID != "":
		v.State = domain.PCStateOffered
	case len(live) > 0:
		v.State = domain.PCStateChoose
	default:
		v.State = domain.PCStatePending
	}
	return v
}

// Post es la persona escribiendo desde la app.
func (s *LinkedPCService) Post(pcID, userID string, req domain.PostPCMessageRequest) (*domain.PCMessageView, error) {
	body := strings.TrimSpace(req.Body)
	if body == "" {
		return nil, ErrPCEmpty
	}
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return nil, err
	}
	m := &domain.PCMessage{ID: uuid.NewString(), PCID: pcID, UserID: userID, Body: body,
		TargetSessionID: req.SessionID, CreatedAt: s.now()}
	var view domain.PCMessageView
	err := s.repo.Locked(pcID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		if err := tx.Create(m); err != nil {
			return err
		}
		live, err := s.dispatch(tx, pc)
		if err != nil {
			return err
		}
		saved, err := tx.Message(pcID, m.ID)
		if err != nil {
			return err
		}
		view = pcView(*saved, live)
		return nil
	})
	if err != nil {
		return nil, err
	}
	s.announce(userID, pcID)
	return &view, nil
}

// Assign: la persona elige a qué sesión va un mensaje sin contestar.
func (s *LinkedPCService) Assign(pcID, userID, messageID, sessionID string) error {
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return err
	}
	err := s.repo.Locked(pcID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		m, err := tx.Message(pcID, messageID)
		if err != nil {
			return err
		}
		if m.FromPC || m.AnsweredAt != nil {
			return repository.ErrPCNotFound
		}
		x, err := tx.Session(pcID, sessionID)
		if err != nil || !x.LastSeenAt.After(s.now().Add(-domain.PCSessionLive)) {
			return ErrPCNoSession
		}
		now := s.now()
		m.TargetSessionID, m.SessionID, m.SessionName = x.SessionID, x.SessionID, x.Name
		m.OfferedAt, m.TakenAt, m.Tried = &now, nil, ""
		return tx.Save(m)
	})
	if err == nil {
		s.announce(userID, pcID)
	}
	return err
}

// ─── Reparto ─────────────────────────────────────────────────────────────────

// dispatch: dar a **una** sesión lo que no la tiene, y pasar a otra lo que la
// elegida dejó vencer. Sólo se llama con la PC bloqueada.
func (s *LinkedPCService) dispatch(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) ([]domain.PCSession, error) {
	now := s.now()
	live, err := tx.LiveSessions(pc.ID, now.Add(-domain.PCSessionLive))
	if err != nil {
		return nil, err
	}
	open, err := tx.Unanswered(pc.ID)
	if err != nil {
		return nil, err
	}
	for i := range open {
		m := &open[i]
		// Lo tomado no se reparte otra vez: si su sesión se cerró a medias, lo
		// decide la persona (Assign), para que el trabajo no se haga dos veces.
		if m.TakenAt != nil {
			continue
		}
		var tried []string
		if m.Tried != "" {
			tried = strings.Split(m.Tried, "\n")
		}
		if m.SessionID != "" {
			alive := slices.ContainsFunc(live, func(x domain.PCSession) bool { return x.SessionID == m.SessionID })
			late := m.OfferedAt != nil && now.Sub(*m.OfferedAt) > domain.PCTakeDeadline
			others := slices.ContainsFunc(live, func(x domain.PCSession) bool {
				return x.SessionID != m.SessionID && !slices.Contains(tried, x.SessionID)
			})
			// Sola y ocupada, se queda con ella: quitárselo no lo entrega a nadie.
			if alive && (!late || !others) {
				continue
			}
			// Sólo queda descartada quien dejó vencer el plazo estando viva. La que
			// se ausentó (equipo dormido, sin red) vuelve a poder recibirlo.
			if alive {
				tried = append(tried, m.SessionID)
			}
			m.SessionID, m.SessionName, m.OfferedAt = "", "", nil
			m.Tried = strings.Join(tried, "\n")
			if err := tx.Save(m); err != nil {
				return nil, err
			}
		}
		candidates := make([]domain.PCCandidate, 0, len(live))
		for _, x := range live {
			candidates = append(candidates, domain.PCCandidate{ID: x.SessionID, Name: x.Name, Topic: x.Topic, Primary: x.Primary})
		}
		id := domain.PickPCSession(domain.PCRoute{Body: m.Body, Target: m.TargetSessionID, Last: pc.LastSessionID,
			Claimed: s.claimers(pc.UserID, m.Body), Tried: tried}, candidates)
		if id == "" {
			continue
		}
		for _, x := range live {
			if x.SessionID == id {
				m.SessionID, m.SessionName, m.OfferedAt = x.SessionID, x.Name, &now
			}
		}
		if err := tx.Save(m); err != nil {
			return nil, err
		}
		pc.LastSessionID = id
		if err := tx.Save(pc); err != nil {
			return nil, err
		}
	}
	return live, nil
}

// claimers: las sesiones con reclamo vivo de las tareas que nombra el mensaje.
func (s *LinkedPCService) claimers(userID, body string) []string {
	if s.tasks == nil {
		return nil
	}
	refs := domain.PCTaskRefs(body)
	if len(refs) == 0 {
		return nil
	}
	orgs, err := s.auth.repo.OrgClaimsForUser(userID)
	if err != nil {
		return nil
	}
	ids := (&domain.ClaimsJWT{Orgs: orgs}).OrgIDs()
	var out []string
	for _, ref := range refs {
		it, err := s.tasks.FindByRef(ids, ref)
		if err != nil || it.ClaimSession == nil || it.ClaimUserID == nil || *it.ClaimUserID != userID ||
			it.ClaimLeaseUntil == nil || it.ClaimLeaseUntil.Before(s.now()) {
			continue
		}
		out = append(out, *it.ClaimSession)
	}
	return out
}

// ─── La PC ───────────────────────────────────────────────────────────────────

// Authenticate: el dueño del acceso de una máquina. No sirve para nada más.
func (s *LinkedPCService) Authenticate(token string) (*domain.LinkedPC, error) {
	if !strings.HasPrefix(token, domain.LinkedPCTokenPrefix) {
		return nil, repository.ErrPCNotFound
	}
	return s.repo.ByToken(token)
}

func (s *LinkedPCService) Me(pc *domain.LinkedPC) (*domain.PCMeResponse, error) {
	owner, err := s.ownerName(pc.UserID)
	if err != nil {
		return nil, err
	}
	return &domain.PCMeResponse{PCID: pc.ID, Name: pc.Name, Owner: owner}, nil
}

func (s *LinkedPCService) ownerName(userID string) (string, error) {
	u, err := s.auth.repo.FindByID(userID)
	if err != nil {
		return "", err
	}
	if n := strings.TrimSpace(u.Name); n != "" {
		return n, nil
	}
	return u.Username, nil
}

// pcSessionName: en minúsculas y sin espacios, para poder nombrarla con @.
func pcSessionName(raw string) string {
	name := strings.Join(strings.Fields(strings.ToLower(domain.CleanDeviceText(raw, 40))), "-")
	if name == "" {
		return "sesion"
	}
	return name
}

// Register declara una sesión que escucha. Una viva no se puede pisar sin su
// llave: así ninguna otra se hace pasar por ella.
func (s *LinkedPCService) Register(pc *domain.LinkedPC, key string, req domain.RegisterPCSessionRequest) (*domain.RegisterPCSessionResponse, error) {
	if strings.ContainsAny(req.SessionID, "\n/ ") {
		return nil, ErrPCEmpty
	}
	var out domain.RegisterPCSessionResponse
	err := s.repo.Locked(pc.ID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		now := s.now()
		if err := tx.PruneSessions(now); err != nil {
			return err
		}
		live, err := tx.LiveSessions(pc.ID, now.Add(-domain.PCSessionLive))
		if err != nil {
			return err
		}
		created := now
		if prev, err := tx.Session(pc.ID, req.SessionID); err == nil {
			same := pcKeyMatches(prev, key)
			if prev.LastSeenAt.After(now.Add(-domain.PCSessionLive)) && !same {
				return ErrPCSessionTaken
			}
			if same {
				created = prev.CreatedAt
			}
		} else if !errors.Is(err, repository.ErrPCNotFound) {
			return err
		}
		others := slices.DeleteFunc(live, func(x domain.PCSession) bool { return x.SessionID == req.SessionID })
		if len(others) >= domain.PCSessionsMax {
			return ErrPCTooMany
		}
		base := pcSessionName(req.Name)
		name := base
		for n := 2; slices.ContainsFunc(others, func(x domain.PCSession) bool { return x.Name == name }); n++ {
			name = fmt.Sprintf("%s-%d", base, n)
		}
		secret, err := repository.RandomDesktopSecret()
		if err != nil {
			return err
		}
		out = domain.RegisterPCSessionResponse{Key: secret, Name: name}
		if err := tx.Save(&domain.PCSession{PCID: pc.ID, SessionID: req.SessionID, Name: name,
			Topic: domain.CleanDeviceText(req.Topic, 400), Primary: req.Primary,
			KeyHash: repository.HashPCSecret("session", secret), LastSeenAt: now, CreatedAt: created}); err != nil {
			return err
		}
		_, err = s.dispatch(tx, pc)
		return err
	})
	if err != nil {
		return nil, err
	}
	s.announce(pc.UserID, pc.ID)
	return &out, nil
}

func pcKeyMatches(x *domain.PCSession, key string) bool {
	return key != "" && subtle.ConstantTimeCompare(x.KeyHash, repository.HashPCSecret("session", key)) == 1
}

// session: la sesión que dice ser, comprobada con su llave.
func (s *LinkedPCService) session(tx *repository.LinkedPCRepository, pcID, sessionID, key string) (*domain.PCSession, error) {
	x, err := tx.Session(pcID, sessionID)
	if errors.Is(err, repository.ErrPCNotFound) {
		return nil, ErrPCNoSession
	}
	if err != nil {
		return nil, err
	}
	if !pcKeyMatches(x, key) {
		return nil, ErrPCSessionKey
	}
	return x, nil
}

// Next: lo suyo sin tomar. Preguntar es lo que la mantiene viva.
func (s *LinkedPCService) Next(pc *domain.LinkedPC, sessionID, key string) (*domain.PCInbox, error) {
	owner, err := s.ownerName(pc.UserID)
	if err != nil {
		return nil, err
	}
	out := &domain.PCInbox{Owner: owner, Messages: []domain.PCMessageView{}}
	err = s.repo.Locked(pc.ID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		if _, err := s.session(tx, pc.ID, sessionID, key); err != nil {
			return err
		}
		if err := tx.TouchSession(pc.ID, sessionID, s.now()); err != nil {
			return err
		}
		live, err := s.dispatch(tx, pc)
		if err != nil {
			return err
		}
		open, err := tx.Unanswered(pc.ID)
		for _, m := range open {
			if m.SessionID == sessionID && m.TakenAt == nil {
				out.Messages = append(out.Messages, pcView(m, live))
			}
		}
		return err
	})
	return out, err
}

// Take es el acuse: a partir de aquí el mensaje es suyo y de nadie más.
func (s *LinkedPCService) Take(pc *domain.LinkedPC, sessionID, key, messageID string) error {
	var asked domain.PCMessage
	err := s.repo.Locked(pc.ID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		if _, err := s.session(tx, pc.ID, sessionID, key); err != nil {
			return err
		}
		m, err := tx.Message(pc.ID, messageID)
		if err != nil {
			return err
		}
		if m.FromPC || m.SessionID != sessionID {
			return ErrPCNotYours
		}
		if m.TakenAt != nil {
			return nil
		}
		now := s.now()
		m.TakenAt = &now
		asked = *m
		return tx.Save(m)
	})
	if err == nil {
		s.announce(pc.UserID, pc.ID)
		s.announceQuestion(&asked)
	}
	return err
}

// Reply es la PC hablando. No genera entrega para ninguna sesión.
func (s *LinkedPCService) Reply(pc *domain.LinkedPC, sessionID, key string, req domain.PCReplyRequest) (*domain.PCMessageView, error) {
	body := strings.TrimSpace(req.Body)
	if body == "" {
		return nil, ErrPCEmpty
	}
	var asked domain.PCMessage
	var view domain.PCMessageView
	err := s.repo.Locked(pc.ID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		x, err := s.session(tx, pc.ID, sessionID, key)
		if err != nil {
			return err
		}
		now := s.now()
		if req.ReplyTo != "" {
			m, err := tx.Message(pc.ID, req.ReplyTo)
			if err != nil {
				return err
			}
			if m.FromPC || m.SessionID != sessionID {
				return ErrPCNotYours
			}
			if m.TakenAt == nil {
				m.TakenAt = &now
			}
			m.AnsweredAt = &now
			asked = *m
			if err := tx.Save(m); err != nil {
				return err
			}
		}
		out := &domain.PCMessage{ID: uuid.NewString(), PCID: pc.ID, UserID: pc.UserID, FromPC: true, Body: body,
			SessionID: x.SessionID, SessionName: x.Name, ReplyToID: req.ReplyTo, CreatedAt: now}
		if err := tx.Create(out); err != nil {
			return err
		}
		view = pcView(*out, nil)
		pc.LastSessionID = sessionID
		return tx.Save(pc)
	})
	if err != nil {
		return nil, err
	}
	s.announceQuestion(&asked)
	s.announce(pc.UserID, pc.ID)
	return &view, nil
}

// Leave: la sesión se cierra por las buenas.
func (s *LinkedPCService) Leave(pc *domain.LinkedPC, sessionID, key string) error {
	err := s.repo.Locked(pc.ID, func(tx *repository.LinkedPCRepository, pc *domain.LinkedPC) error {
		if _, err := s.session(tx, pc.ID, sessionID, key); err != nil {
			return err
		}
		if err := tx.DropSessions(pc.ID, sessionID); err != nil {
			return err
		}
		_, err := s.dispatch(tx, pc)
		return err
	})
	if err == nil {
		s.announce(pc.UserID, pc.ID)
	}
	return err
}

// ─── El QR ───────────────────────────────────────────────────────────────────

func (s *LinkedPCService) CreateLink(pcID, userID string) (*domain.PCLinkCreated, error) {
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return nil, err
	}
	code, err := repository.RandomDesktopSecret()
	if err != nil {
		return nil, err
	}
	now := s.now()
	link := &domain.PCLink{ID: uuid.NewString(), PCID: pcID, UserID: userID,
		CodeHash: repository.HashPCSecret("link", code), ExpiresAt: now.Add(domain.PCLinkTTL), CreatedAt: now}
	if err := s.repo.Create(link); err != nil {
		return nil, err
	}
	// El QR lleva la PC (para un teléfono que ya entró) y el código, nunca una llave.
	return &domain.PCLinkCreated{LinkID: link.ID, Code: code, QR: "cac-link:" + pcID + ":" + code, ExpiresAt: link.ExpiresAt}, nil
}

func (s *LinkedPCService) ownedLink(pcID, userID, linkID string) (*domain.PCLink, error) {
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return nil, err
	}
	return s.repo.Link(pcID, linkID)
}

func (s *LinkedPCService) LinkStatus(pcID, userID, linkID string) (*domain.PCLinkStatus, error) {
	l, err := s.ownedLink(pcID, userID, linkID)
	if err != nil {
		return nil, err
	}
	out := &domain.PCLinkStatus{LinkID: l.ID, DeviceName: l.DeviceName, DeviceOS: l.DeviceOS, Check: l.Check}
	switch {
	case l.RejectedAt != nil:
		out.Status = domain.PCLinkRejected
	case l.ExchangedAt != nil:
		out.Status = domain.PCLinkDone
	case s.now().After(l.ExpiresAt):
		out.Status = domain.PCLinkExpired
	case l.ConfirmedAt != nil:
		out.Status = domain.PCLinkConfirmed
	case l.ClaimedAt != nil:
		out.Status = domain.PCLinkClaimed
	default:
		out.Status = domain.PCLinkWaiting
	}
	return out, nil
}

// DecideLink: la persona, en el escritorio, deja entrar (o no) a ese teléfono.
// El «no» gana siempre: si el teléfono ya había canjeado, se le cierra.
func (s *LinkedPCService) DecideLink(pcID, userID, linkID string, ok bool) error {
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return err
	}
	entered := false
	err := s.repo.LinkLocked(pcID, linkID, func(tx *repository.LinkedPCRepository, l *domain.PCLink) error {
		now := s.now()
		if l.ClaimedAt == nil {
			return ErrPCLinkUsed
		}
		if !ok {
			l.RejectedAt = &now
			if l.ExchangedAt != nil {
				entered = true
				l.RevokedAt = &now
				if err := tx.RevokeFamily(l.RefreshID, now); err != nil {
					return err
				}
			}
			return tx.Save(l)
		}
		switch {
		case now.After(l.ExpiresAt):
			return ErrPCLinkGone
		case l.ExchangedAt != nil || l.RejectedAt != nil || l.RevokedAt != nil:
			return ErrPCLinkUsed
		}
		l.ConfirmedAt = &now
		return tx.Save(l)
	})
	if err == nil && entered {
		s.auth.cutStreams(userID)
	}
	return err
}

func pcCheckCode() (string, error) {
	n, err := rand.Int(rand.Reader, big.NewInt(10000))
	if err != nil {
		return "", err
	}
	return fmt.Sprintf("%04d", n.Int64()), nil
}

// Claim: un teléfono se queda con el código. Desde aquí sólo él puede canjearlo.
func (s *LinkedPCService) Claim(req domain.ClaimPCLinkRequest) (*domain.ClaimPCLinkResponse, error) {
	if !domain.ValidPKCEVerifier(req.CodeChallenge) || len(req.CodeChallenge) != 43 {
		return nil, ErrPCEmpty
	}
	var out domain.ClaimPCLinkResponse
	err := s.repo.LinkByCode(req.Code, func(tx *repository.LinkedPCRepository, l *domain.PCLink, pc *domain.LinkedPC) error {
		now := s.now()
		switch {
		case now.After(l.ExpiresAt) || l.RevokedAt != nil:
			return ErrPCLinkGone
		case l.ClaimedAt != nil:
			return ErrPCLinkUsed
		}
		check, err := pcCheckCode()
		if err != nil {
			return err
		}
		u, err := s.auth.repo.FindByID(l.UserID)
		if err != nil {
			return err
		}
		l.ClaimedAt, l.Challenge, l.Check = &now, req.CodeChallenge, check
		l.DeviceName, l.DeviceOS = domain.CleanDeviceText(req.DeviceName, 64), req.DeviceOS
		out = domain.ClaimPCLinkResponse{PCID: pc.ID, PCName: pc.Name, Account: u.Username, Check: check, ExpiresAt: l.ExpiresAt}
		return tx.Save(l)
	})
	return &out, err
}

// Exchange: con la confirmación del escritorio, el teléfono recibe una sesión
// web, una sola vez. Un código que vuelve a canjearse revoca la que salió.
func (s *LinkedPCService) Exchange(req domain.ExchangeDesktopCodeRequest) (*domain.AuthResponse, error) {
	var (
		out    *domain.AuthResponse
		replay bool
	)
	err := s.repo.LinkByCode(req.Code, func(tx *repository.LinkedPCRepository, l *domain.PCLink, _ *domain.LinkedPC) error {
		now := s.now()
		proven := l.Challenge != "" && domain.ValidPKCEVerifier(req.CodeVerifier) &&
			subtle.ConstantTimeCompare([]byte(domain.PKCEChallengeS256(req.CodeVerifier)), []byte(l.Challenge)) == 1
		switch {
		case !proven:
			return ErrPCLinkUsed
		case l.ExchangedAt != nil:
			// Se confirma la transacción: la revocación no puede deshacerse.
			replay, l.RevokedAt = true, &now
			if err := tx.RevokeFamily(l.RefreshID, now); err != nil {
				return err
			}
			return tx.Save(l)
		case l.RejectedAt != nil || l.RevokedAt != nil:
			return ErrPCLinkRejected
		case now.After(l.ExpiresAt.Add(domain.PCLinkExchangeGrace)):
			return ErrPCLinkGone
		case l.ConfirmedAt == nil:
			return ErrPCLinkPending
		}
		user, err := s.auth.repo.FindByID(l.UserID)
		if err != nil {
			return err
		}
		session, tokens, err := s.auth.prepareSession(user, true,
			domain.DeviceInfo{Name: l.DeviceName, OS: l.DeviceOS})
		if err != nil {
			return err
		}
		if err := tx.SaveFamily(user.ID, tokens); err != nil {
			return err
		}
		l.ExchangedAt, l.RefreshID, out = &now, tokens.RefreshID, session
		return tx.Save(l)
	})
	if err != nil {
		return nil, err
	}
	if replay {
		return nil, ErrPCLinkUsed
	}
	return out, nil
}

func (s *LinkedPCService) Phones(pcID, userID string) ([]domain.PCPhoneView, error) {
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return nil, err
	}
	links, err := s.repo.Phones(pcID)
	out := []domain.PCPhoneView{}
	for _, l := range links {
		out = append(out, domain.PCPhoneView{ID: l.ID, DeviceName: l.DeviceName, DeviceOS: l.DeviceOS, LinkedAt: *l.ExchangedAt})
	}
	return out, err
}

// RevokePhone: a lost phone. Its session closes and, as in «Dispositivos», open
// streams are cut so nothing else reaches it.
func (s *LinkedPCService) RevokePhone(pcID, userID, linkID string) error {
	if _, err := s.repo.Owned(pcID, userID); err != nil {
		return err
	}
	err := s.repo.LinkLocked(pcID, linkID, func(tx *repository.LinkedPCRepository, l *domain.PCLink) error {
		now := s.now()
		l.RevokedAt = &now
		if err := tx.RevokeFamily(l.RefreshID, now); err != nil {
			return err
		}
		return tx.Save(l)
	})
	if err == nil {
		s.auth.cutStreams(userID)
	}
	return err
}
