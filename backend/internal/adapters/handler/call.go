package handler

import (
	"encoding/json"
	"errors"
	"net/http"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// CallHandler: invitar a gente de fuera a una llamada (W3).
//
// Dos mitades con puertas distintas. La de los miembros va detrás del JWT y de
// `authorizeOrg`, como todo. La pública no tiene JWT —quien entra no tiene
// cuenta— y lo único que la abre es el enlace firmado; por eso va con su propio
// límite de peticiones, y por eso es la única que contesta sin saber quién
// pregunta.
type CallHandler interface {
	Create(http.ResponseWriter, *http.Request)
	List(http.ResponseWriter, *http.Request)
	Get(http.ResponseWriter, *http.Request)
	Revoke(http.ResponseWriter, *http.Request)
	Token(http.ResponseWriter, *http.Request)
	Kick(http.ResponseWriter, *http.Request)
	Ring(http.ResponseWriter, *http.Request)
	RingCancel(http.ResponseWriter, *http.Request)
	RingDecline(http.ResponseWriter, *http.Request)
	RecordingPolicy(http.ResponseWriter, *http.Request)
	StartRecording(http.ResponseWriter, *http.Request)

	Waiting(http.ResponseWriter, *http.Request)
	Admit(http.ResponseWriter, *http.Request)
	Reject(http.ResponseWriter, *http.Request)

	PublicInspect(http.ResponseWriter, *http.Request)
	PublicJoin(http.ResponseWriter, *http.Request)
	PublicStatus(http.ResponseWriter, *http.Request)
	PublicChat(http.ResponseWriter, *http.Request)
	PublicChatSend(http.ResponseWriter, *http.Request)
}

// NameFinder: cómo se llama una persona. Lo da el repositorio de tareas.
type NameFinder interface {
	DisplayName(userID string) string
}

type callHandler struct {
	names   NameFinder
	svc     *service.CallInviteService
	rec     *service.RecordingService
	voice   *service.VoiceService
	spaces  SpaceFinder
	limiter *ingestLimiter
	// calls: el chat de la llamada, para la puerta del invitado (tanda 4).
	calls *service.CallSessionService
}

func NewCallHandler(svc *service.CallInviteService, rec *service.RecordingService,
	voice *service.VoiceService, spaces *repository.TaskRepository, calls *service.CallSessionService) CallHandler {
	return &callHandler{svc: svc, rec: rec, voice: voice, spaces: spaces, names: spaces, calls: calls,
		limiter: newIngestLimiter()}
}

// Cuántas veces por hora se puede tocar la puerta pública. Por IP, para quien
// prueba enlaces a ciegas; y por invitación, para que un enlace filtrado no se
// convierta en cien personas entrando por turnos.
const (
	publicCallPerIPPerHour     = 60
	publicCallPerInvitePerHour = 120
	// Quien espera pregunta cada pocos segundos: con el límite de la IP se
	// quedaría fuera a los tres minutos. Va por invitado, y sólo con un pase
	// válido, que sólo tiene quien ya pidió entrar.
	publicStatusPerGuestPerHour = 1500
)

// ─── Miembros ────────────────────────────────────────────────────────────────

// Create abre una invitación. Escribir en la organización, y si cuelga de un
// canal, que el canal sea de esa organización: si no, una invitación de mi org
// grabaría en el canal de otra.
func (h *callHandler) Create(w http.ResponseWriter, r *http.Request) {
	req, err := ValidateRequest[domain.CreateCallInviteRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, ok := authorizeOrg(w, r, req.OrgID, true)
	if !ok {
		return
	}
	var spaceID *string
	if req.SpaceID != "" {
		sp, err := h.spaces.FindSpace(req.SpaceID)
		if err != nil || sp.OrgID != req.OrgID {
			SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
			return
		}
		spaceID = &sp.ID
	}
	inv, err := h.svc.Create(req.OrgID, spaceID, user.UserID, req.Title, req.TTLHours, req.MaxGuests, req.MoveCall)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to create the invite", err.Error())
		return
	}
	out := h.svc.Describe(r.Context(), inv)
	SendResult(w, http.StatusCreated, domain.APIResponse[domain.CallInviteResponse]{Success: true, Data: out})
}

func (h *callHandler) List(w http.ResponseWriter, r *http.Request) {
	orgID := r.URL.Query().Get("orgId")
	if _, ok := authorizeOrg(w, r, orgID, false); !ok {
		return
	}
	out, err := h.svc.List(r.Context(), orgID, r.URL.Query().Get("spaceId"))
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to list invites", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.CallInviteResponse]{Success: true, Data: out})
}

// invite resuelve la invitación y comprueba la pertenencia. **404 antes que
// 403**, como `authorizeOrg`: a quien no es de la organización no se le
// confirma que esa reunión existe.
func (h *callHandler) invite(w http.ResponseWriter, r *http.Request, needWrite bool) (*domain.CallInvite, *domain.ClaimsJWT, bool) {
	inv, err := h.svc.Find(chi.URLParam(r, "id"))
	if err != nil {
		if errors.Is(err, repository.ErrCallInviteNotFound) {
			SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
			return nil, nil, false
		}
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to load the invite", err.Error())
		return nil, nil, false
	}
	user, ok := authorizeOrg(w, r, inv.OrgID, needWrite)
	if !ok {
		return nil, nil, false
	}
	return inv, user, true
}

func (h *callHandler) Get(w http.ResponseWriter, r *http.Request) {
	inv, _, ok := h.invite(w, r, false)
	if !ok {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[domain.CallInviteResponse]{
		Success: true, Data: h.svc.Describe(r.Context(), inv),
	})
}

// Revoke: quien la creó o quien administra la organización. Otro miembro puede
// entrar y echar a un invitado, pero cerrar la reunión de un compañero no.
func (h *callHandler) Revoke(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, true)
	if !ok {
		return
	}
	role, _ := user.RoleInOrg(inv.OrgID)
	if inv.CreatedBy != user.UserID && !user.Superadmin && role != domain.OrgRoleAdmin {
		SendErrorResponse(w, http.StatusForbidden, "Forbidden", "not-the-host")
		return
	}
	if err := h.svc.Revoke(r.Context(), inv); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to revoke the invite", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

// Token: la entrada de un miembro a la reunión. Cualquier miembro, también los
// que sólo leen: entrar a una llamada es lo mismo que entrar al canal.
func (h *callHandler) Token(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, false)
	if !ok {
		return
	}
	if !h.voice.Configured() {
		SendErrorResponse(w, http.StatusNotImplemented,
			"Voice is not configured on this server", "voice-unconfigured")
		return
	}
	out, err := h.svc.MemberToken(inv, user.UserID, user.Username)
	if err != nil {
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.MeetTokenResponse]{Success: true, Data: out})
}

// Kick saca a un invitado. Cualquier miembro que escriba: quien está en la
// llamada cuando alguien de fuera molesta no tiene por qué esperar a un admin.
func (h *callHandler) Kick(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, true)
	if !ok {
		return
	}
	if err := h.svc.Kick(r.Context(), inv, user.UserID, chi.URLParam(r, "identity")); err != nil {
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

// Ring llama a un compañero a la reunión. Mismo permiso que entrar: quien está
// en la llamada puede llamar a alguien más de la organización.
func (h *callHandler) Ring(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, false)
	if !ok {
		return
	}
	var req struct {
		UserID string `json:"userId"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid body", "invalid-body")
		return
	}
	timbre, err := h.svc.Ring(inv, domain.VoiceCaller{ID: user.UserID, Name: h.callerName(user)}, req.UserID)
	if err != nil {
		if errors.Is(err, service.ErrRingOutsider) {
			SendErrorResponse(w, http.StatusForbidden,
				"You can only call people in this organization", "ring-outsider")
			return
		}
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.VoiceRing]{Success: true, Data: timbre})
}

func (h *callHandler) RingCancel(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, false)
	if !ok {
		return
	}
	if err := h.svc.CancelRing(inv, user.UserID, chi.URLParam(r, "userId")); err != nil {
		if errors.Is(err, service.ErrRingOutsider) {
			SendErrorResponse(w, http.StatusForbidden,
				"You can only call people in this organization", "ring-outsider")
			return
		}
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

func (h *callHandler) RingDecline(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, false)
	if !ok {
		return
	}
	if err := h.svc.DeclineRing(inv, user.UserID, chi.URLParam(r, "userId")); err != nil {
		if errors.Is(err, service.ErrRingOutsider) {
			SendErrorResponse(w, http.StatusForbidden,
				"You can only call people in this organization", "ring-outsider")
			return
		}
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

// callerName: quién llama, por su nombre visible.
func (h *callHandler) callerName(user *domain.ClaimsJWT) string {
	if n := h.names.DisplayName(user.UserID); n != "" {
		return n
	}
	return user.Username
}

// RecordingPolicy: lo mismo que la del canal, para la sala de la reunión.
func (h *callHandler) RecordingPolicy(w http.ResponseWriter, r *http.Request) {
	inv, _, ok := h.invite(w, r, false)
	if !ok {
		return
	}
	if _, err := h.svc.RecordingTarget(inv); err != nil {
		SendResult(w, http.StatusOK, domain.APIResponse[*domain.RecordingPolicy]{
			Success: true, Data: &domain.RecordingPolicy{Enabled: false, Reason: err.Error()},
		})
		return
	}
	pol, err := h.rec.PolicyForRoom(inv.Room())
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the policy", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.RecordingPolicy]{Success: true, Data: pol})
}

// StartRecording graba la reunión. Parar, ver y borrar van por las rutas de
// siempre (`/recordings/{id}`), que autorizan por el canal del que cuelga.
func (h *callHandler) StartRecording(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, true)
	if !ok {
		return
	}
	target, err := h.svc.RecordingTarget(inv)
	if err != nil {
		callError(w, err)
		return
	}
	if !h.rec.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable,
			"Recording is not enabled on this server", "recordings-disabled")
		return
	}
	rec, err := h.rec.StartIn(r.Context(), target, user.UserID)
	if err != nil {
		switch {
		case errors.Is(err, repository.ErrAlreadyRecording):
			SendErrorResponse(w, http.StatusConflict, "This call is already being recorded", "already-recording")
		case errors.Is(err, service.ErrRoomEmpty):
			SendErrorResponse(w, http.StatusConflict, "There is nobody in this call", "room-empty")
		default:
			SendErrorResponse(w, http.StatusInternalServerError, "Failed to start recording", err.Error())
		}
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.Recording]{Success: true, Data: rec})
}

// Waiting: quién espera para entrar. Cualquier miembro: es lo que ve quien
// está en la llamada.
func (h *callHandler) Waiting(w http.ResponseWriter, r *http.Request) {
	inv, _, ok := h.invite(w, r, false)
	if !ok {
		return
	}
	out, err := h.svc.Waiting(inv)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to list who is waiting", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.WaitingGuest]{Success: true, Data: out})
}

// Admit deja entrar a quien espera. Quien escribe en la organización, como
// echar: es la misma decisión, al revés.
func (h *callHandler) Admit(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, true)
	if !ok {
		return
	}
	if err := h.svc.Admit(inv, chi.URLParam(r, "guestId"), user.UserID); err != nil {
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

func (h *callHandler) Reject(w http.ResponseWriter, r *http.Request) {
	inv, user, ok := h.invite(w, r, true)
	if !ok {
		return
	}
	if err := h.svc.Reject(inv, chi.URLParam(r, "guestId"), user.UserID); err != nil {
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

// ─── La puerta pública ───────────────────────────────────────────────────────

// El token viaja en el cuerpo de un POST y no en la ruta: una URL acaba en los
// logs del Gateway y de cualquier proxy del camino, y este token abre una
// reunión.

func (h *callHandler) PublicInspect(w http.ResponseWriter, r *http.Request) {
	req, ok := h.publicRequest(w, r)
	if !ok {
		return
	}
	out, err := h.svc.Inspect(req.Token)
	if err != nil {
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.PublicCallInvite]{Success: true, Data: out})
}

func (h *callHandler) PublicJoin(w http.ResponseWriter, r *http.Request) {
	req, err := ValidateRequest[domain.GuestJoinRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	if !h.allow(w, r, req.Token) {
		return
	}
	if !h.voice.Configured() {
		SendErrorResponse(w, http.StatusNotImplemented,
			"Voice is not configured on this server", "voice-unconfigured")
		return
	}
	out, err := h.svc.JoinAsGuest(req.Token, req.Name, req.Pass)
	if err != nil {
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.GuestJoinResponse]{Success: true, Data: out})
}

// PublicStatus: quien espera vuelve a preguntar si ya le dejaron entrar.
func (h *callHandler) PublicStatus(w http.ResponseWriter, r *http.Request) {
	req, err := ValidateRequest[domain.GuestStatusRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	// El límite va por invitado y sólo con un pase bueno; sin él, por IP como
	// el resto de la puerta.
	key := ""
	if id, ok := repository.VerifyCallInviteLink(req.Token); ok {
		if g, ok := repository.VerifyGuestPass(id, req.Pass, time.Now()); ok {
			key = "guest:" + g
		}
	}
	allowed := false
	if key != "" {
		allowed = h.limiter.allow(key, publicStatusPerGuestPerHour)
	} else {
		allowed = h.limiter.allow("ip:"+clientIP(r), publicCallPerIPPerHour)
	}
	if !allowed {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many requests", "rate-limited")
		return
	}
	out, err := h.svc.GuestStatus(req.Token, req.Pass)
	if err != nil {
		callError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.GuestJoinResponse]{Success: true, Data: out})
}

// Cuánto puede tocar un invitado el chat de la llamada. Leer, cada 3 s
// mientras está dentro (1200 por hora, con margen); escribir, como una
// persona que escribe mucho y nada más.
const (
	publicChatReadsPerGuestPerHour = 1500
	publicChatSendsPerGuestPerHour = 240
)

// guestChat: la puerta del chat para el invitado. El enlace y el pase dicen
// quién es; tiene que estar **admitido** y la llamada **abierta**. Cuando la
// llamada termina, el invitado deja de verlo: lo leen después los miembros.
func (h *callHandler) guestChat(w http.ResponseWriter, r *http.Request, sends bool) (
	*domain.GuestChatRequest, *domain.CallGuest, *domain.CallSession, bool) {
	req, err := ValidateRequest[domain.GuestChatRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return nil, nil, nil, false
	}
	inv, g, err := h.svc.AdmittedGuest(req.Token, req.Pass)
	if err != nil {
		// Sin invitado bueno, el límite va por IP, como el resto de la puerta.
		if !h.limiter.allow("ip:"+clientIP(r), publicCallPerIPPerHour) {
			SendErrorResponse(w, http.StatusTooManyRequests, "Too many requests", "rate-limited")
			return nil, nil, nil, false
		}
		callError(w, err)
		return nil, nil, nil, false
	}
	limit, key := publicChatReadsPerGuestPerHour, "guestchat:"+g.ID
	if sends {
		limit, key = publicChatSendsPerGuestPerHour, "guestchat-send:"+g.ID
	}
	if !h.limiter.allow(key, limit) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many requests", "rate-limited")
		return nil, nil, nil, false
	}
	if h.calls == nil {
		SendErrorResponse(w, http.StatusConflict, "This call has ended; its chat is read-only", "call-ended")
		return nil, nil, nil, false
	}
	cs, err := h.calls.OpenIn(inv.Room())
	if err != nil {
		SendErrorResponse(w, http.StatusConflict, "This call has ended; its chat is read-only", "call-ended")
		return nil, nil, nil, false
	}
	return &req, g, cs, true
}

// PublicChat: el chat de la llamada, para el invitado que está dentro.
func (h *callHandler) PublicChat(w http.ResponseWriter, r *http.Request) {
	_, g, cs, ok := h.guestChat(w, r, false)
	if !ok {
		return
	}
	out, err := h.calls.Messages(cs.ID, domain.GuestIdentity(g.ID))
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to load the chat", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.CallMessageResponse]{Success: true, Data: out})
}

// PublicChatSend: el invitado escribe en el chat de la llamada.
func (h *callHandler) PublicChatSend(w http.ResponseWriter, r *http.Request) {
	req, g, cs, ok := h.guestChat(w, r, true)
	if !ok {
		return
	}
	if strings.TrimSpace(req.Body) == "" {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "empty-body")
		return
	}
	m, err := h.calls.PostGuestMessage(cs, g.ID, g.Name, req.Body)
	if err != nil {
		SendErrorResponse(w, http.StatusConflict, "This call has ended; its chat is read-only", "call-ended")
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.CallMessage]{Success: true, Data: m})
}

func (h *callHandler) publicRequest(w http.ResponseWriter, r *http.Request) (*domain.PublicCallRequest, bool) {
	req, err := ValidateRequest[domain.PublicCallRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return nil, false
	}
	return &req, h.allow(w, r, req.Token)
}

// allow: el límite de la puerta pública, por IP y por invitación.
func (h *callHandler) allow(w http.ResponseWriter, r *http.Request, token string) bool {
	ok := h.limiter.allow("ip:"+clientIP(r), publicCallPerIPPerHour)
	if ok {
		if id, valid := repository.VerifyCallInviteLink(token); valid {
			ok = h.limiter.allow("invite:"+id, publicCallPerInvitePerHour)
		}
	}
	if !ok {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many requests", "rate-limited")
	}
	return ok
}

// callError traduce los errores del servicio a lo que la pantalla sabe decir.
func callError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, service.ErrInviteInvalid):
		SendErrorResponse(w, http.StatusNotFound, "This link does not open any call", "invite-invalid")
	case errors.Is(err, service.ErrInviteExpired):
		SendErrorResponse(w, http.StatusGone, "This invite has expired", "invite-expired")
	case errors.Is(err, service.ErrInviteRevoked):
		SendErrorResponse(w, http.StatusGone, "This invite was revoked", "invite-revoked")
	case errors.Is(err, repository.ErrCallInviteFull):
		SendErrorResponse(w, http.StatusConflict, "This invite is full", "invite-full")
	case errors.Is(err, service.ErrGuestRemoved):
		SendErrorResponse(w, http.StatusForbidden, "You were removed from this call", "guest-removed")
	case errors.Is(err, service.ErrGuestRejected):
		SendErrorResponse(w, http.StatusForbidden, "You were not let into this call", "guest-rejected")
	case errors.Is(err, repository.ErrGuestNotWaiting):
		SendErrorResponse(w, http.StatusConflict, "That person is no longer waiting", "guest-not-waiting")
	case errors.Is(err, service.ErrGuestNotAdmitted):
		SendErrorResponse(w, http.StatusForbidden, "You are not in this call yet", "guest-not-admitted")
	case errors.Is(err, service.ErrGuestNotAdmitted):
		SendErrorResponse(w, http.StatusForbidden, "You are not in this call yet", "guest-not-admitted")
	case errors.Is(err, service.ErrGuestName):
		SendErrorResponse(w, http.StatusBadRequest, "A name is required", "guest-name-required")
	case errors.Is(err, service.ErrOnlyGuests):
		SendErrorResponse(w, http.StatusForbidden, "Only guests can be removed", "kick-member-not-allowed")
	case errors.Is(err, service.ErrRecordingNeedsSpace):
		SendErrorResponse(w, http.StatusConflict, "This call is not attached to a channel", "recording-needs-space")
	case errors.Is(err, service.ErrVoiceUnconfigured):
		SendErrorResponse(w, http.StatusNotImplemented, "Voice is not configured on this server", "voice-unconfigured")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Call invite failed", err.Error())
	}
}
