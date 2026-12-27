package service

import (
	"context"
	"errors"
	"github.com/guz-studio/cac/backend/internal/core/i18n"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

var (
	ErrLastSuperadmin = errors.New("cannot remove the last superadmin")
	ErrLastOrgAdmin   = errors.New("user is the only admin of an organization; reassign first")
)

type AuthService struct {
	repo *repository.AuthRepository
	// now: el reloj, para probar el margen de gracia del refresh sin dormir.
	now func() time.Time
	// hub: para avisar a los streams abiertos de alguien de que sus sesiones
	// se cerraron. Sin él (pruebas, colecciones) no se avisa a nadie.
	hub *events.Hub
	// emailChange: el cambio de correo pasa por confirmarlo (AccountService).
	// Sin él, el correo no se cambia.
	emailChange func(ctx context.Context, userID, email, lang string) error
}

// WithEmailChange engancha la confirmación del correo.
func (s *AuthService) WithEmailChange(fn func(ctx context.Context, userID, email, lang string) error) *AuthService {
	s.emailChange = fn
	return s
}

// SessionRevokedEvent: las sesiones de esa persona se cerraron (cambió la
// contraseña). Cada stream suyo que lo recibe se cierra; el que tenga una
// sesión buena reconecta, y el de una vieja ya no puede.
const SessionRevokedEvent = "session:revoked"

// WithHub: el hub por el que se avisa a los streams.
func (s *AuthService) WithHub(h *events.Hub) *AuthService {
	s.hub = h
	return s
}

func NewAuthService(repo *repository.AuthRepository) *AuthService {
	return &AuthService{repo: repo, now: time.Now}
}

// WithClock: otro reloj. Sólo para las pruebas.
func (s *AuthService) WithClock(now func() time.Time) *AuthService {
	s.now = now
	return s
}

// Logout cierra la sesión del refresh que se presenta: su familia entera queda
// revocada, así que ni ese refresh ni ninguno que saliera de él vuelven a
// valer. Uno que ya no valía no es un error: salir dos veces es salir.
func (s *AuthService) Logout(refreshToken string) error {
	claims, err := repository.ValidateRefreshToken(refreshToken)
	if err != nil {
		return nil
	}
	return s.repo.RevokeRefreshFamily(claims.TokenID, s.now())
}

// ErrInvalidCredentials: usuario o contraseña que no valen. El mismo texto
// para todo (no existe, pendiente, contraseña mala): distinguirlos le diría a
// quien prueba qué cuentas hay.
var ErrInvalidCredentials = errors.New("invalid credentials")

func (s *AuthService) Login(req domain.LoginRequest) (*domain.AuthResponse, error) {
	user, err := s.Authenticate(req.Username, req.Password)
	if err != nil {
		return nil, err
	}
	if req.Device != nil {
		return s.SessionFor(user, req.Client == "web", *req.Device)
	}
	return s.SessionFor(user, req.Client == "web")
}

// Authenticate: la puerta de usuario y contraseña. La usan `Login` y aprobar
// la entrada de la nativa desde el navegador (command-and-control-632): una
// regla nueva aquí vale para las dos, y no hay una segunda puerta más floja.
func (s *AuthService) Authenticate(username, password string) (*domain.User, error) {
	user, err := s.repo.FindByUsername(username)
	if err != nil {
		return nil, ErrInvalidCredentials
	}

	// Una cuenta pendiente no entra: su usuario es provisional y su contraseña
	// no la sabe nadie, pero que no entre no puede depender de eso.
	if user.SetupPending {
		return nil, ErrInvalidCredentials
	}

	match, err := repository.CompareHash(password, user.Password)
	if err != nil || !match {
		return nil, ErrInvalidCredentials
	}
	return user, nil
}

// SessionFor abre una sesión para alguien que ya demostró quién es: con su
// contraseña (Login) o con un enlace del correo (bienvenida, restablecer).
func (s *AuthService) SessionFor(user *domain.User, web bool, device ...domain.DeviceInfo) (*domain.AuthResponse, error) {
	out, tokens, err := s.prepareSession(user, web, device...)
	if err != nil {
		return nil, err
	}
	// Un login abre una familia de refresh nueva. Ver domain.RefreshSession.
	if err := s.repo.SaveRefresh(user.ID, "", tokens); err != nil {
		return nil, err
	}
	s.pruneRefresh()
	return out, nil
}

// prepareSession: la sesión y sus tokens, sin apuntar todavía el refresh. El
// canje de la nativa la prepara antes de quemar el código y apunta el refresh
// dentro de esa misma transacción, sin pedir otra conexión al pool con la fila
// bloqueada (command-and-control-632).
func (s *AuthService) prepareSession(user *domain.User, web bool, device ...domain.DeviceInfo) (*domain.AuthResponse, *domain.TokenPair, error) {
	orgs, err := s.repo.OrgClaimsForUser(user.ID)
	if err != nil {
		return nil, nil, err
	}
	tokens, err := repository.GenerateSessionTokens("", user.ID, user.Username, user.IsSuperadmin, orgs, web)
	if err != nil {
		return nil, nil, err
	}
	s.describe(tokens, web, device)
	return &domain.AuthResponse{
		AccessToken:  tokens.AccessToken,
		RefreshToken: tokens.RefreshToken,
		ExpiresIn:    time.Now().Add(60 * time.Minute).Unix(),
		Session: domain.Session{
			ID:                 user.ID,
			Username:           user.Username,
			Name:               user.Name,
			Email:              user.Email,
			Superadmin:         user.IsSuperadmin,
			MustChangePassword: user.MustChangePassword,
			Locale:             user.Locale,
		},
	}, tokens, nil
}

// pruneRefresh: barrer lo caducado al entrar y no en un reloj: entrar es poco
// frecuente y basta para que la tabla no crezca sin fin. Un fallo no impide
// entrar.
func (s *AuthService) pruneRefresh() { _ = s.repo.PruneRefresh(s.now()) }

// RevokeSessions cierra todas las sesiones de alguien y sus streams: lo que
// hace cambiar la contraseña, y también restablecerla por correo.
func (s *AuthService) RevokeSessions(userID string) error {
	if err := s.repo.RevokeAllRefresh(userID, s.now()); err != nil {
		return err
	}
	if s.hub != nil {
		s.hub.Publish(events.Event{Type: SessionRevokedEvent, UserID: userID})
	}
	return nil
}

// Me returns a fresh session from the DB (not the token) so late-changing flags
// like mustChangePassword / superadmin reflect immediately after an update.
func (s *AuthService) Me(userID string) (*domain.Session, error) {
	user, err := s.repo.FindByID(userID)
	if err != nil {
		return nil, err
	}
	return &domain.Session{
		ID:                 user.ID,
		Email:              user.Email,
		Username:           user.Username,
		Name:               user.Name,
		Superadmin:         user.IsSuperadmin,
		MustChangePassword: user.MustChangePassword,
		Locale:             user.Locale,
	}, nil
}

// SetLocale guarda en qué idioma lee cac esta persona.
//
// Lo desconocido se guarda como vacío en vez de rechazarse: el efecto de un
// idioma que no hablamos y el de no haber elegido son el mismo —el inglés—, y
// un error aquí sólo conseguiría que la pantalla de ajustes tuviera que saber
// la lista de idiomas para no enseñarlo.
func (s *AuthService) SetLocale(userID, locale string) error {
	guardado := ""
	if l, ok := i18n.Known(locale); ok {
		guardado = string(l)
	}
	return s.repo.UpdateUser(userID, map[string]any{"locale": guardado})
}

// UpdateProfile cambia lo que alguien puede cambiar de sí mismo.
//
// Sin `nil` no se toca nada, que es lo que permite mandar sólo el campo que se
// editó. Y no comparte camino con `UpdateUser`: aquél acepta rol y contraseña.
func (s *AuthService) UpdateProfile(userID string, req domain.UpdateProfileRequest) error {
	fields := map[string]any{}
	if req.Name != nil {
		fields["name"] = *req.Name
	}
	if req.GitHubLogin != nil {
		login, err := domain.NormalizeGitHubLogin(*req.GitHubLogin)
		if err != nil {
			return err
		}
		fields["github_login"] = login
	}
	if req.Timezone != nil {
		tz, err := domain.NormalizeTimezone(*req.Timezone)
		if err != nil {
			return err
		}
		fields["timezone"] = tz
	}
	// Al final: si otro campo no vale, no sale ningún correo.
	if len(fields) > 0 {
		if err := s.repo.UpdateUser(userID, fields); err != nil {
			return err
		}
	}
	if req.Email == nil || s.emailChange == nil {
		return nil
	}
	return s.emailChange(context.Background(), userID, *req.Email, req.Lang)
}

// ChangePassword verifies the caller's current password and sets a new one,
// clearing the must-change flag. Used both for the forced first-login change
// and voluntary changes.
//
// Y **cierra todas las sesiones** de la persona (barrido, 6-oct-2026): si la
// cambias porque alguien la sabía, ese alguien no puede seguir dentro con su
// refresh. Devuelve una sesión nueva para quien la cambió, que así sigue dentro
// en este dispositivo sin volver a entrar.
func (s *AuthService) ChangePassword(userID, current, next string, web bool, device ...domain.DeviceInfo) (*domain.AuthRefreshResponse, error) {
	user, err := s.repo.FindByID(userID)
	if err != nil {
		return nil, err
	}
	match, err := repository.CompareHash(current, user.Password)
	if err != nil || !match {
		return nil, errors.New("current password is incorrect")
	}
	hashed, err := repository.HashPassword(next)
	if err != nil {
		return nil, err
	}
	if err := s.repo.UpdateUser(userID, map[string]any{
		"password":             hashed,
		"must_change_password": false,
	}); err != nil {
		return nil, err
	}
	if err := s.repo.RevokeAllRefresh(userID, s.now()); err != nil {
		return nil, err
	}
	// Y los streams que estaban abiertos, también: un stream no vuelve a mirar
	// su credencial, así que sin esto quien tenía la sesión seguiría oyendo. Al
	// final: quien la cambió reconecta, y conviene que ya tenga su par nuevo.
	if s.hub != nil {
		defer s.hub.Publish(events.Event{Type: SessionRevokedEvent, UserID: userID})
	}
	orgs, err := s.repo.OrgClaimsForUser(user.ID)
	if err != nil {
		return nil, err
	}
	tokens, err := repository.GenerateSessionTokens("", user.ID, user.Username, user.IsSuperadmin, orgs, web)
	if err != nil {
		return nil, err
	}
	s.describe(tokens, web, device)
	if err := s.repo.SaveRefresh(user.ID, "", tokens); err != nil {
		return nil, err
	}
	return &domain.AuthRefreshResponse{AccessToken: tokens.AccessToken, RefreshToken: tokens.RefreshToken}, nil
}

func toUserResponse(u domain.User) domain.UserResponse {
	return domain.UserResponse{
		ID:           u.ID,
		Username:     u.Username,
		Email:        u.Email,
		Name:         u.Name,
		IsSuperadmin: u.IsSuperadmin,
		GitHubLogin:  u.GitHubLogin,
		CreatedAt:    u.CreatedAt,
	}
}

// CreateUser provisions a new user (superadmin-only). New users start with zero
// org memberships — they only see what they create or are invited to.
func (s *AuthService) CreateUser(req domain.CreateUserRequest) (*domain.UserResponse, error) {
	hashed, err := repository.HashPassword(req.Password)
	if err != nil {
		return nil, err
	}
	u := domain.User{
		Username:     req.Username,
		Password:     hashed,
		Email:        strings.TrimSpace(req.Email),
		Name:         strings.TrimSpace(req.Name),
		IsSuperadmin: req.IsSuperadmin,
		// Admin-provisioned password → user must set their own on first login.
		MustChangePassword: true,
	}
	u.ID = uuid.NewString()
	if err := s.repo.CreateUser(&u); err != nil {
		return nil, err
	}
	r := toUserResponse(u)
	return &r, nil
}

func (s *AuthService) ListUsers() ([]domain.UserResponse, error) {
	users, err := s.repo.ListUsers()
	if err != nil {
		return nil, err
	}
	out := make([]domain.UserResponse, len(users))
	for i, u := range users {
		out[i] = toUserResponse(u)
	}
	return out, nil
}

// UpdateUser patches a user's profile / password / superadmin flag.
func (s *AuthService) UpdateUser(id string, req domain.UpdateUserRequest) error {
	fields := map[string]any{}
	if req.Password != "" {
		hashed, err := repository.HashPassword(req.Password)
		if err != nil {
			return err
		}
		fields["password"] = hashed
		// An admin reset forces the user to choose their own again.
		fields["must_change_password"] = true
	}
	if req.Email != nil {
		fields["email"] = *req.Email
	}
	if req.Name != nil {
		fields["name"] = *req.Name
	}
	if req.IsSuperadmin != nil {
		// Block demoting the last superadmin (would lock out platform admin).
		if !*req.IsSuperadmin {
			if err := s.guardLastSuperadmin(id); err != nil {
				return err
			}
		}
		fields["is_superadmin"] = *req.IsSuperadmin
	}
	return s.repo.UpdateUser(id, fields)
}

func (s *AuthService) DeleteUser(id string) error {
	if err := s.guardLastSuperadmin(id); err != nil {
		return err
	}
	sole, err := s.repo.SoleAdminOrgCount(id)
	if err != nil {
		return err
	}
	if sole > 0 {
		return ErrLastOrgAdmin
	}
	return s.repo.DeleteUser(id)
}

// guardLastSuperadmin returns ErrLastSuperadmin if the target is currently a
// superadmin and the only one left.
func (s *AuthService) guardLastSuperadmin(id string) error {
	u, err := s.repo.FindByID(id)
	if err != nil {
		return err
	}
	if !u.IsSuperadmin {
		return nil
	}
	n, err := s.repo.CountSuperadmins()
	if err != nil {
		return err
	}
	if n <= 1 {
		return ErrLastSuperadmin
	}
	return nil
}

// SearchUsers exposes username autocomplete for share dialogs.
//
// Por toda la plataforma sólo busca un superadmin. Cualquier otro —y cualquiera
// puede ser admin de una organización propia— encuentra a alguien escribiendo
// su usuario exacto, como al invitar en GitHub: si no, buscando «a», «e»… se
// sacaba la lista de todas las cuentas. Y de un desconocido no se dice cuándo
// estuvo por última vez.
func (s *AuthService) SearchUsers(query, excludeUserID string, limit int, superadmin bool) ([]domain.UserSummary, error) {
	var (
		users []domain.User
		err   error
	)
	if superadmin {
		users, err = s.repo.SearchByUsername(query, excludeUserID, limit)
	} else {
		users, err = s.repo.FindExactUsername(query, excludeUserID)
	}
	if err != nil {
		return nil, err
	}
	if !superadmin {
		for i := range users {
			users[i].LastSeenAt = nil
		}
	}
	out := make([]domain.UserSummary, len(users))
	for i, u := range users {
		out[i] = domain.UserSummary{ID: u.ID, Username: u.Username, Name: u.Name, LastSeenAt: u.LastSeenAt}
	}
	return out, nil
}

// SearchUsersInOrg: colleagues only. See the repository for why this is a
// separate call rather than an argument on the platform-wide search.
func (s *AuthService) SearchUsersInOrg(query, orgID, excludeUserID string, limit int) ([]domain.UserSummary, error) {
	users, err := s.repo.SearchUsersInOrg(query, orgID, excludeUserID, limit)
	if err != nil {
		return nil, err
	}
	out := make([]domain.UserSummary, len(users))
	for i, u := range users {
		out[i] = domain.UserSummary{ID: u.ID, Username: u.Username, Name: u.Name, LastSeenAt: u.LastSeenAt}
	}
	return out, nil
}

func (s *AuthService) RefreshToken(refreshToken string, device ...domain.DeviceInfo) (*domain.AuthRefreshResponse, error) {
	claims, err := repository.ValidateRefreshToken(refreshToken)
	if err != nil {
		return nil, err
	}
	// Se canjea **antes** de emitir nada: un refresh revocado o reutilizado
	// no puede conseguir ni un token de acceso más.
	family, err := s.repo.ClaimRefresh(claims, s.now())
	if err != nil {
		return nil, err
	}

	user, err := s.repo.FindByID(claims.UserID)
	if err != nil {
		return nil, errors.New("user not found")
	}

	orgs, err := s.repo.OrgClaimsForUser(user.ID)
	if err != nil {
		return nil, err
	}

	// Una sesión web sigue siendo web al renovarse: lo dice el refresh firmado.
	tokens, err := repository.GenerateSessionTokens(family, user.ID, user.Username, user.IsSuperadmin, orgs, claims.Web)
	if err != nil {
		return nil, err
	}
	s.describe(tokens, claims.Web, device)
	if err := s.repo.SaveRefresh(user.ID, family, tokens); err != nil {
		return nil, err
	}

	return &domain.AuthRefreshResponse{
		AccessToken:  tokens.AccessToken,
		RefreshToken: tokens.RefreshToken,
	}, nil
}

// describe stamps a new pair with what its family must record.
func (s *AuthService) describe(tokens *domain.TokenPair, web bool, device []domain.DeviceInfo) {
	tokens.IssuedAt = s.now()
	if len(device) > 0 {
		tokens.Device = device[0]
	}
	if web {
		tokens.Device.Kind = domain.SessionKindWeb
	}
}
