package handler

import (
	"context"
	"errors"
	"net/http"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// «Mi PC». Las rutas de la app son de la persona en persona; las de `agent` sólo
// las abre el acceso de la PC, que no abre ninguna otra.
type LinkedPCHandler struct {
	svc     *service.LinkedPCService
	limiter *loginLimiter
}

func NewLinkedPCHandler(svc *service.LinkedPCService) *LinkedPCHandler {
	return &LinkedPCHandler{svc: svc, limiter: newLoginLimiter()}
}

const (
	pcKeyHeader = "X-Pc-Session-Key"
	// pcMaxWait queda por debajo del WriteTimeout del servidor (15 s).
	pcMaxWait         = 10 * time.Second
	pcClaimsPerIP     = 30
	pcExchangesPerIP  = 200
	pcPollInterval    = 500 * time.Millisecond
	pcAgentContextKey = pcContextKey("linked-pc")
)

type pcContextKey string

// InPerson: la conversación es de su dueño en persona. Un token personal no la
// lee ni con permiso de lectura: AuthMiddleware deja pasar cualquier GET suyo.
func (h *LinkedPCHandler) InPerson(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if c, ok := currentUser(r); !ok || c.ViaToken {
			SendErrorResponse(w, http.StatusForbidden, "Only you, in the app", "needs-a-person")
			return
		}
		next.ServeHTTP(w, r)
	})
}

// FromDesktop: dar acceso a una máquina o dejar entrar a un teléfono no se hace
// desde la web ni desde un teléfono.
func (h *LinkedPCHandler) FromDesktop(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if c, ok := currentUser(r); !ok || c.Web || c.ViaToken {
			SendErrorResponse(w, http.StatusForbidden, "Desktop only", "desktop-only")
			return
		}
		next.ServeHTTP(w, r)
	})
}

// Agent autentica el acceso de la PC.
func (h *LinkedPCHandler) Agent(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		token, _ := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
		pc, err := h.svc.Authenticate(token)
		if errors.Is(err, repository.ErrPCNotFound) {
			SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "invalid-token")
			return
		}
		if err != nil {
			pcError(w, err)
			return
		}
		next.ServeHTTP(w, r.WithContext(context.WithValue(r.Context(), pcAgentContextKey, pc)))
	})
}

func agentPC(r *http.Request) *domain.LinkedPC {
	pc, _ := r.Context().Value(pcAgentContextKey).(*domain.LinkedPC)
	return pc
}

func pcError(w http.ResponseWriter, err error) {
	codes := []struct {
		err    error
		status int
	}{
		{repository.ErrPCNotFound, http.StatusNotFound},
		{service.ErrPCSessionKey, http.StatusForbidden},
		{service.ErrPCSessionTaken, http.StatusConflict},
		{service.ErrPCTooMany, http.StatusTooManyRequests},
		{service.ErrPCNotYours, http.StatusConflict},
		{service.ErrPCNoSession, http.StatusGone},
		{service.ErrPCEmpty, http.StatusBadRequest},
		{service.ErrPCLinkGone, http.StatusGone},
		{service.ErrPCLinkUsed, http.StatusConflict},
		{service.ErrPCLinkPending, http.StatusAccepted},
		{service.ErrPCLinkRejected, http.StatusForbidden},
	}
	for _, c := range codes {
		if errors.Is(err, c.err) {
			SendErrorResponse(w, c.status, c.err.Error(), c.err.Error())
			return
		}
	}
	SendErrorResponse(w, http.StatusInternalServerError, "Linked PC failed", "linked-pc-failed")
}

func pcReply[T any](w http.ResponseWriter, out T, err error) {
	if err != nil {
		pcError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[T]{Success: true, Data: out})
}

func pcDone(w http.ResponseWriter, err error) { pcReply(w, true, err) }

func pcBody[T any](w http.ResponseWriter, r *http.Request) (T, bool) {
	req, err := ValidateRequest[T](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
	}
	return req, err == nil
}

func userID(r *http.Request) string {
	c, _ := currentUser(r)
	return c.UserID
}

func (h *LinkedPCHandler) Connect(w http.ResponseWriter, r *http.Request) {
	if req, ok := pcBody[domain.ConnectPCRequest](w, r); ok {
		c, _ := currentUser(r)
		out, err := h.svc.Connect(c.UserID, c.SessionID, req)
		pcReply(w, out, err)
	}
}

func (h *LinkedPCHandler) List(w http.ResponseWriter, r *http.Request) {
	out, err := h.svc.List(userID(r))
	pcReply(w, out, err)
}

func (h *LinkedPCHandler) Disconnect(w http.ResponseWriter, r *http.Request) {
	pcDone(w, h.svc.Disconnect(chi.URLParam(r, "pcId"), userID(r)))
}

func (h *LinkedPCHandler) Messages(w http.ResponseWriter, r *http.Request) {
	out, err := h.svc.Messages(chi.URLParam(r, "pcId"), userID(r))
	pcReply(w, out, err)
}

func (h *LinkedPCHandler) Post(w http.ResponseWriter, r *http.Request) {
	if req, ok := pcBody[domain.PostPCMessageRequest](w, r); ok {
		out, err := h.svc.Post(chi.URLParam(r, "pcId"), userID(r), req)
		pcReply(w, out, err)
	}
}

func (h *LinkedPCHandler) Assign(w http.ResponseWriter, r *http.Request) {
	if req, ok := pcBody[domain.AssignPCMessageRequest](w, r); ok {
		pcDone(w, h.svc.Assign(chi.URLParam(r, "pcId"), userID(r), chi.URLParam(r, "messageId"), req.SessionID))
	}
}

func (h *LinkedPCHandler) CreateLink(w http.ResponseWriter, r *http.Request) {
	out, err := h.svc.CreateLink(chi.URLParam(r, "pcId"), userID(r))
	pcReply(w, out, err)
}

func (h *LinkedPCHandler) LinkStatus(w http.ResponseWriter, r *http.Request) {
	out, err := h.svc.LinkStatus(chi.URLParam(r, "pcId"), userID(r), chi.URLParam(r, "linkId"))
	pcReply(w, out, err)
}

func (h *LinkedPCHandler) ConfirmLink(w http.ResponseWriter, r *http.Request) {
	pcDone(w, h.svc.DecideLink(chi.URLParam(r, "pcId"), userID(r), chi.URLParam(r, "linkId"), true))
}

func (h *LinkedPCHandler) RejectLink(w http.ResponseWriter, r *http.Request) {
	pcDone(w, h.svc.DecideLink(chi.URLParam(r, "pcId"), userID(r), chi.URLParam(r, "linkId"), false))
}

func (h *LinkedPCHandler) Phones(w http.ResponseWriter, r *http.Request) {
	out, err := h.svc.Phones(chi.URLParam(r, "pcId"), userID(r))
	pcReply(w, out, err)
}

func (h *LinkedPCHandler) RevokePhone(w http.ResponseWriter, r *http.Request) {
	pcDone(w, h.svc.RevokePhone(chi.URLParam(r, "pcId"), userID(r), chi.URLParam(r, "linkId")))
}

func (h *LinkedPCHandler) count(w http.ResponseWriter, key string, max int) bool {
	if h.limiter.locked(key, max) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many attempts", "rate-limited")
		return false
	}
	h.limiter.fail(key)
	return true
}

// Claim y Exchange son públicas: el teléfono todavía no tiene sesión.
func (h *LinkedPCHandler) Claim(w http.ResponseWriter, r *http.Request) {
	if !h.count(w, "pc-claim-ip:"+clientIP(r), pcClaimsPerIP) {
		return
	}
	if req, ok := pcBody[domain.ClaimPCLinkRequest](w, r); ok {
		out, err := h.svc.Claim(req)
		pcReply(w, out, err)
	}
}

func (h *LinkedPCHandler) Exchange(w http.ResponseWriter, r *http.Request) {
	// El teléfono pregunta cada par de segundos mientras se confirma.
	if !h.count(w, "pc-exchange-ip:"+clientIP(r), pcExchangesPerIP) {
		return
	}
	if req, ok := pcBody[domain.ExchangeDesktopCodeRequest](w, r); ok {
		out, err := h.svc.Exchange(req)
		pcReply(w, out, err)
	}
}

// ─── La PC ───────────────────────────────────────────────────────────────────

func (h *LinkedPCHandler) Me(w http.ResponseWriter, r *http.Request) {
	out, err := h.svc.Me(agentPC(r))
	pcReply(w, out, err)
}

func (h *LinkedPCHandler) Register(w http.ResponseWriter, r *http.Request) {
	if req, ok := pcBody[domain.RegisterPCSessionRequest](w, r); ok {
		out, err := h.svc.Register(agentPC(r), r.Header.Get(pcKeyHeader), req)
		pcReply(w, out, err)
	}
}

// Next espera hasta `?wait=` segundos a que haya algo suyo.
func (h *LinkedPCHandler) Next(w http.ResponseWriter, r *http.Request) {
	pc, sid, key := agentPC(r), chi.URLParam(r, "sessionId"), r.Header.Get(pcKeyHeader)
	wait, _ := time.ParseDuration(r.URL.Query().Get("wait") + "s")
	deadline := time.Now().Add(min(max(wait, 0), pcMaxWait))
	for {
		out, err := h.svc.Next(pc, sid, key)
		if err != nil || len(out.Messages) > 0 || !time.Now().Before(deadline) {
			pcReply(w, out, err)
			return
		}
		select {
		case <-r.Context().Done():
			return
		case <-drain:
			pcReply(w, out, nil)
			return
		case <-time.After(pcPollInterval):
		}
	}
}

func (h *LinkedPCHandler) Take(w http.ResponseWriter, r *http.Request) {
	pcDone(w, h.svc.Take(agentPC(r), chi.URLParam(r, "sessionId"), r.Header.Get(pcKeyHeader), chi.URLParam(r, "messageId")))
}

func (h *LinkedPCHandler) Reply(w http.ResponseWriter, r *http.Request) {
	if req, ok := pcBody[domain.PCReplyRequest](w, r); ok {
		out, err := h.svc.Reply(agentPC(r), chi.URLParam(r, "sessionId"), r.Header.Get(pcKeyHeader), req)
		pcReply(w, out, err)
	}
}

func (h *LinkedPCHandler) Leave(w http.ResponseWriter, r *http.Request) {
	pcDone(w, h.svc.Leave(agentPC(r), chi.URLParam(r, "sessionId"), r.Header.Get(pcKeyHeader)))
}
