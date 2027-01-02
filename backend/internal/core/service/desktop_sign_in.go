package service

import (
	"crypto/subtle"
	"errors"
	"net/url"
	"strconv"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// ErrPKCEMethod: el pedido no viene con S256.
var ErrPKCEMethod = errors.New("pkce-method")

// DesktopSignInService: entrar en la nativa con el navegador. Ver
// domain/desktop_sign_in.go para el flujo.
type DesktopSignInService struct {
	repo *repository.DesktopSignInRepository
	auth *AuthService
	// publicURL: donde vive la web; la página de autorizar cuelga de ahí.
	publicURL string
	now       func() time.Time
}

func NewDesktopSignInService(repo *repository.DesktopSignInRepository, auth *AuthService, publicURL string) *DesktopSignInService {
	return &DesktopSignInService{repo: repo, auth: auth, publicURL: strings.TrimRight(publicURL, "/"), now: time.Now}
}

// WithClock: otro reloj. Sólo para las pruebas.
func (s *DesktopSignInService) WithClock(now func() time.Time) *DesktopSignInService {
	s.now = now
	return s
}

// Start abre un pedido. El id va en el `#` de la página (no sale del
// navegador en ninguna petición) y aquí sólo queda su hash.
func (s *DesktopSignInService) Start(req domain.StartDesktopSignInRequest, ip string) (*domain.StartDesktopSignInResponse, error) {
	if req.CodeChallengeMethod != domain.PKCEMethodS256 {
		return nil, ErrPKCEMethod
	}
	// El challenge es base64url de un SHA-256: 43 caracteres de ese alfabeto,
	// el mismo que el de un verifier.
	if !domain.ValidPKCEVerifier(req.CodeChallenge) || len(req.CodeChallenge) != 43 {
		return nil, ErrDesktopBadRequest
	}
	now := s.now()
	_ = s.repo.Prune(now)

	requestID, err := repository.RandomDesktopSecret()
	if err != nil {
		return nil, err
	}
	row := &domain.DesktopSignInRequest{
		RequestHash:   repository.HashDesktopRequestID(requestID),
		CodeChallenge: req.CodeChallenge,
		State:         req.State,
		Port:          req.Port,
		DeviceName:    domain.CleanDeviceText(req.DeviceName, 64),
		DeviceOS:      req.DeviceOS,
		AppVersion:    domain.CleanDeviceText(req.AppVersion, 32),
		RequestIP:     domain.CleanDeviceText(ip, 64),
		ExpiresAt:     now.Add(domain.DesktopSignInTTL),
		CreatedAt:     now,
	}
	if err := s.repo.Create(row); err != nil {
		return nil, err
	}
	return &domain.StartDesktopSignInResponse{
		RequestID:    requestID,
		AuthorizeURL: s.publicURL + "/app/desktop-authorize#" + requestID,
		ExpiresAt:    row.ExpiresAt,
	}, nil
}

// ErrDesktopBadRequest: un pedido mal formado que el validador no ve.
var ErrDesktopBadRequest = errors.New("bad-request")

// Inspect: lo que enseña la página antes de pedir nada.
func (s *DesktopSignInService) Inspect(requestID string) (*domain.DesktopSignInInfo, error) {
	row, err := s.repo.FindByRequestID(requestID)
	if err != nil {
		return nil, err
	}
	status := domain.DesktopSignInPending
	switch {
	case row.ApprovedAt != nil:
		status = domain.DesktopSignInApproved
	case s.now().After(row.ExpiresAt):
		status = domain.DesktopSignInExpired
	}
	return &domain.DesktopSignInInfo{
		DeviceName: row.DeviceName,
		DeviceOS:   row.DeviceOS,
		AppVersion: row.AppVersion,
		CreatedAt:  row.CreatedAt,
		ExpiresAt:  row.ExpiresAt,
		Status:     status,
	}, nil
}

// Approve: la persona da su usuario y su contraseña en el navegador. **Siempre
// la contraseña**, aunque el navegador tenga sesión web: una sesión web no
// llega a lo que es sólo del escritorio, y si bastara para aprobar, un XSS en
// la web se fabricaría una sesión de escritorio con su propio verifier.
//
// La redirección se arma con el puerto y el `state` guardados al empezar.
func (s *DesktopSignInService) Approve(req domain.ApproveDesktopSignInRequest) (string, error) {
	return s.approveAs(req.RequestID, func() (*domain.User, error) {
		return s.auth.Authenticate(req.Username, req.Password)
	})
}

// approveAs approves a request for whoever `who` proves to be, by password or
// by passkey.
func (s *DesktopSignInService) approveAs(requestID string, who func() (*domain.User, error)) (string, error) {
	row, err := s.repo.FindByRequestID(requestID)
	if err != nil {
		return "", err
	}
	// Antes de mirar la contraseña: si no, un pedido muerto contestaría 401 o
	// 410 según acertara, y serviría para probar contraseñas sin gastar uno vivo.
	now := s.now()
	if row.ApprovedAt != nil {
		return "", repository.ErrDesktopAlreadyApproved
	}
	if now.After(row.ExpiresAt) {
		return "", repository.ErrDesktopRequestExpired
	}
	user, err := who()
	if err != nil {
		return "", err
	}
	code, err := repository.RandomDesktopSecret()
	if err != nil {
		return "", err
	}
	if err := s.repo.Approve(row.ID, user.ID, repository.HashDesktopCode(code), now); err != nil {
		return "", err
	}
	return LoopbackRedirect(row.Port, code, row.State), nil
}

// LoopbackRedirect: la única redirección que existe. El literal `127.0.0.1` y
// no `localhost`, que puede resolver a otra cosa (RFC 8252 §8.3).
func LoopbackRedirect(port int, code, state string) string {
	q := url.Values{}
	q.Set("code", code)
	q.Set("state", state)
	return "http://127.0.0.1:" + strconv.Itoa(port) + "/callback?" + q.Encode()
}

// Exchange: la app canjea el código con su verifier y recibe la misma sesión
// que da `Login` desde el escritorio. Un código que se repite revoca la sesión
// que salió de él: si llega dos veces, alguien más lo tiene.
//
// Todo lo que lee la base para preparar la sesión va **antes** de quemar el
// código, fuera del bloqueo; ver DesktopSignInRepository.Redeem.
func (s *DesktopSignInService) Exchange(req domain.ExchangeDesktopCodeRequest) (*domain.AuthResponse, error) {
	now := s.now()
	row, err := s.repo.FindByCode(req.Code)
	if err != nil {
		return nil, err
	}
	var (
		out    *domain.AuthResponse
		tokens *domain.TokenPair
	)
	// Challenge y caducidad no cambian después de aprobar: mirarlos en la
	// lectura vale lo mismo que en la fila quemada. Ya canjeado, no se prepara
	// nada: Redeem lo verá y dirá qué familia revocar.
	if row.ExchangedAt == nil && s.verifierAndTimeHold(row, req.CodeVerifier, now) {
		if user, uerr := s.auth.repo.FindByID(row.ApprovedUserID); uerr == nil {
			device := domain.DeviceInfo{
				Kind: domain.SessionKindDesktop, Name: row.DeviceName, OS: row.DeviceOS, Version: row.AppVersion,
			}
			if out, tokens, err = s.auth.prepareSession(user, false, device); err != nil {
				return nil, err
			}
		}
	}
	redeemed, err := s.repo.Redeem(req.Code, now, tokens, row.ApprovedUserID)
	if redeemed.ReplayOf != "" {
		if rerr := s.auth.repo.RevokeRefreshFamily(redeemed.ReplayOf, now); rerr != nil {
			return nil, rerr
		}
	}
	if err != nil {
		return nil, err
	}
	s.auth.pruneRefresh()
	return out, nil
}

func (s *DesktopSignInService) verifierAndTimeHold(row *domain.DesktopSignInRequest, verifier string, now time.Time) bool {
	if row.CodeExpiresAt == nil || now.After(*row.CodeExpiresAt) {
		return false
	}
	return domain.ValidPKCEVerifier(verifier) &&
		subtle.ConstantTimeCompare([]byte(domain.PKCEChallengeS256(verifier)), []byte(row.CodeChallenge)) == 1
}
