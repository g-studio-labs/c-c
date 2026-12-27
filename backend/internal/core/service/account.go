package service

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"errors"
	"regexp"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/i18n"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"gorm.io/gorm"
)

// Mailer manda un correo. Lo pone el adaptador de SES; sin él, el alta da el
// enlace al admin para que se lo pase a mano, y restablecer no está.
type Mailer interface {
	Send(ctx context.Context, e domain.Email) error
}

var (
	ErrMailOff         = errors.New("email-off")
	ErrMailFailed      = errors.New("email-not-sent")
	ErrBadUsername     = errors.New("bad-username")
	ErrAccountNotFound = errors.New("account-not-pending")
)

const (
	// Una semana: quien recibe la bienvenida no siempre la abre el mismo día.
	welcomeTTL = 7 * 24 * time.Hour
	// Una hora: un enlace para cambiar la contraseña de alguien es una llave.
	resetTTL = time.Hour
	// Cuántas direcciones distintas puede pedir una cuenta en un día: cada una
	// recibe un correo que no pidió si no es suya.
	addressesPerDay = 5
)

// usernamePattern: lo que puede elegir alguien como usuario. En minúsculas,
// porque se compara tal cual al entrar y «Ana» y «ana» serían dos.
var usernamePattern = regexp.MustCompile(`^[a-z0-9][a-z0-9._-]{2,39}$`)

// AccountService da de alta por correo y restablece contraseñas. Ver
// domain/account.go.
type AccountService struct {
	accounts *repository.AccountRepository
	users    *repository.AuthRepository
	orgs     *repository.OrganizationRepository
	invites  *InvitationService
	auth     *AuthService
	mail     Mailer
	// publicURL: donde vive la web (`https://cac.guz-studio.dev`). Los enlaces
	// van a `/app/welcome#token` y `/app/reset-password#token`: el token detrás
	// del `#` no llega a ningún servidor ni a sus logs.
	publicURL string
	now       func() time.Time
	// async: restablecer manda el correo aparte, para que la respuesta tarde lo
	// mismo exista o no la cuenta. Las pruebas lo apagan para ver el correo.
	async bool
}

func NewAccountService(accounts *repository.AccountRepository, users *repository.AuthRepository,
	orgs *repository.OrganizationRepository, invites *InvitationService, auth *AuthService,
	mail Mailer, publicURL string) *AccountService {
	return &AccountService{
		accounts: accounts, users: users, orgs: orgs, invites: invites, auth: auth,
		mail: mail, publicURL: strings.TrimRight(publicURL, "/"), now: time.Now, async: true,
	}
}

// Sync manda los correos en el mismo hilo. Sólo para las pruebas.
func (s *AccountService) Sync() *AccountService {
	s.async = false
	return s
}

// CreateForOrg da de alta a alguien en una organización por su correo.
//
// Si el correo ya tiene cuenta, no se crea otra: se le invita como siempre (la
// acepta dentro de la app) y se le avisa por correo. Si no, se crea pendiente,
// ya miembro, y le llega el enlace para elegir su usuario y su contraseña.
// `lang` es la cabecera Accept-Language, por si el admin no eligió idioma.
func (s *AccountService) CreateForOrg(ctx context.Context, orgID, inviterID, lang string, req domain.CreateAccountRequest) (*domain.CreateAccountResponse, error) {
	org, err := s.orgs.FindByID(orgID)
	if err != nil {
		return nil, err
	}
	inviter, err := s.users.FindByID(inviterID)
	if err != nil {
		return nil, err
	}
	email := repository.NormalizeEmail(req.Email)
	args := map[string]string{"inviter": displayName(inviter), "org": org.Name}

	existing, err := s.accounts.FindByEmail(email)
	if err == nil && existing.SetupPending {
		// Ya dada de alta por otra org y sin terminar el registro: invitarla no
		// sirve —no puede entrar a aceptar, ni pedir un enlace para entrar—.
		// Se la hace miembro también de esta org y se le manda la bienvenida
		// otra vez (el enlace anterior deja de valer: es la misma persona).
		if err := s.accounts.AddMember(orgID, existing.ID, req.Role); err != nil {
			return nil, err
		}
		return s.sendWelcome(ctx, existing, org, inviter, lang)
	}
	if err == nil {
		err := s.invites.CreateByEmail(orgID, existing.ID, inviterID, req.Role, email)
		// Invitar otra vez a quien no ha confirmado le vuelve a mandar el enlace.
		if errors.Is(err, repository.ErrInvitationExists) && !existing.EmailConfirmed() {
			err = nil
		}
		if err != nil {
			return nil, err
		}
		l := emailLocale(existing.Locale, lang)
		args["name"] = displayName(existing)
		var sent bool
		if existing.EmailConfirmed() {
			sent = s.send(ctx, renderEmail(l, s.publicURL, existing.Email, mailInvited, args, s.publicURL+"/app/"))
		} else if sent, err = s.RequestEmailConfirmation(ctx, existing, email, lang,
			&Invitation{Inviter: displayName(inviter), Org: org.Name}); err != nil {
			return nil, err
		}
		return &domain.CreateAccountResponse{Status: domain.AccountInvited, UserID: existing.ID, EmailSent: sent}, nil
	}
	if !errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, err
	}

	u, err := s.newPendingUser(email, req.Name)
	if err != nil {
		return nil, err
	}
	if err := s.accounts.CreatePendingMember(u, orgID, req.Role); err != nil {
		return nil, err
	}
	return s.sendWelcome(ctx, u, org, inviter, lang)
}

// newPendingUser arma una cuenta sin terminar, con un usuario y una contraseña
// que nadie sabe hasta que elija los suyos.
func (s *AccountService) newPendingUser(email, name string) (*domain.User, error) {
	secret, err := randomSecret()
	if err != nil {
		return nil, err
	}
	hashed, err := repository.HashPassword(secret)
	if err != nil {
		return nil, err
	}
	u := &domain.User{
		Username: "pending-" + strings.ReplaceAll(uuid.NewString(), "-", "")[:12],
		Password: hashed, Email: email, Name: strings.TrimSpace(name), SetupPending: true,
	}
	u.ID = uuid.NewString()
	return u, nil
}

// ResendWelcome: otro enlace para alguien que no terminó el registro. El de
// antes deja de valer.
func (s *AccountService) ResendWelcome(ctx context.Context, orgID, userID, inviterID, lang string) (*domain.CreateAccountResponse, error) {
	u, err := s.users.FindByID(userID)
	if err != nil || !u.SetupPending {
		return nil, ErrAccountNotFound
	}
	if _, err := s.orgs.GetMembership(orgID, userID); err != nil {
		return nil, ErrAccountNotFound
	}
	org, err := s.orgs.FindByID(orgID)
	if err != nil {
		return nil, err
	}
	inviter, err := s.users.FindByID(inviterID)
	if err != nil {
		return nil, err
	}
	return s.sendWelcome(ctx, u, org, inviter, lang)
}

func (s *AccountService) sendWelcome(ctx context.Context, u *domain.User, org *domain.Organization, inviter *domain.User, lang string) (*domain.CreateAccountResponse, error) {
	// El enlace a mano es sólo para cuentas de una sola organización.
	shared, err := s.accounts.BelongsElsewhere(u.ID, org.ID)
	if err != nil {
		return nil, err
	}
	out := &domain.CreateAccountResponse{Status: domain.AccountCreated, UserID: u.ID}
	if shared && s.mail == nil {
		// Sin crear otro, y sin dejar vivo el que se hubiera dado a mano.
		if err := s.accounts.RevokeHandLinks(u.ID, s.now()); err != nil {
			return nil, err
		}
		out.LinkWithheld = true
		return out, nil
	}
	token, err := s.newLink(u.ID, domain.LinkWelcome, org.ID, inviter.ID, welcomeTTL)
	if err != nil {
		return nil, err
	}
	link := s.publicURL + "/app/welcome#" + token
	args := map[string]string{"inviter": displayName(inviter), "org": org.Name, "name": displayName(u)}
	// En el idioma del admin: la persona todavía no eligió el suyo.
	sent := s.send(ctx, renderEmail(emailLocale(inviter.Locale, lang), s.publicURL, u.Email, mailWelcome, args, link))
	if sent {
		if err := s.accounts.MarkLinkEmailed(token, u.Email); err != nil {
			return nil, err
		}
	}
	out.EmailSent = sent
	// Si el correo no salió, el admin se lo pasa a mano. Sólo entonces: el
	// enlace pone la contraseña de otra persona, y quien lo tiene puede entrar
	// en su lugar.
	if !sent && shared {
		out.LinkWithheld = true
	} else if !sent {
		out.Link = link
	}
	return out, nil
}

// InspectLink: de quién es un enlace y para qué, sin gastarlo.
func (s *AccountService) InspectLink(token string) (*domain.AccountLinkInfo, error) {
	for _, purpose := range []string{domain.LinkWelcome, domain.LinkReset} {
		l, err := s.accounts.FindLink(token, purpose, s.now())
		if errors.Is(err, repository.ErrLinkInvalid) {
			continue
		}
		if err != nil {
			return nil, err
		}
		u, err := s.users.FindByID(l.UserID)
		if err != nil {
			return nil, repository.ErrLinkInvalid
		}
		if purpose == domain.LinkWelcome && !l.Emailed {
			shared, err := s.accounts.BelongsElsewhere(u.ID, l.OrgID)
			if err != nil {
				return nil, err
			}
			if shared {
				return nil, repository.ErrLinkInvalid
			}
		}
		info := &domain.AccountLinkInfo{Purpose: purpose, Name: u.Name, Email: u.Email}
		if purpose == domain.LinkReset {
			if info.Tokens, info.Passkeys, err = s.accounts.Credentials(u.ID, s.now()); err != nil {
				return nil, err
			}
			if info.AgentTasks, info.AgentSpaces, err = s.accounts.AgentPlaces(u.ID); err != nil {
				return nil, err
			}
		}
		if l.OrgID != "" {
			if org, err := s.orgs.FindByID(l.OrgID); err == nil {
				info.OrgName = org.Name
			}
		}
		return info, nil
	}
	return nil, repository.ErrLinkInvalid
}

// CompleteWelcome: la persona elige su usuario y su contraseña, y entra.
func (s *AccountService) CompleteWelcome(req domain.CompleteWelcomeRequest) (*domain.AuthResponse, error) {
	username := strings.ToLower(strings.TrimSpace(req.Username))
	if !usernamePattern.MatchString(username) || strings.HasPrefix(username, "pending-") {
		return nil, ErrBadUsername
	}
	hashed, err := repository.HashPassword(req.Password)
	if err != nil {
		return nil, err
	}
	l, err := s.accounts.UseLink(req.Token, domain.LinkWelcome, s.now(), func(tx *gorm.DB, l *domain.AccountLink) error {
		// Un enlace a mano abre sólo lo de la organización que lo entregó.
		if !l.Emailed {
			shared, err := repository.BelongsElsewhere(tx, l.UserID, l.OrgID)
			if err != nil {
				return err
			}
			if shared {
				return repository.ErrLinkInvalid
			}
		}
		taken, err := repository.UsernameTaken(tx, username, l.UserID)
		if err != nil {
			return err
		}
		if taken {
			return repository.ErrUsernameTaken
		}
		res := tx.Model(&domain.User{}).Where("id = ? AND setup_pending", l.UserID).Updates(map[string]any{
			"username": username, "password": hashed, "setup_pending": false, "must_change_password": false,
		})
		if res.Error != nil {
			if repository.IsUniqueViolation(res.Error) {
				return repository.ErrUsernameTaken
			}
			return res.Error
		}
		if res.RowsAffected == 0 {
			return repository.ErrLinkInvalid
		}
		if !l.Emailed {
			return repository.ActivateOrgGrants(tx, l.UserID, l.OrgID)
		}
		var u domain.User
		if err := tx.First(&u, "id = ?", l.UserID).Error; err != nil {
			return err
		}
		// Sólo el correo al que de verdad llegó.
		if l.Email != repository.NormalizeEmail(u.Email) {
			return nil
		}
		return repository.ConfirmEmail(tx, u.ID, l.Email)
	})
	if err != nil {
		return nil, err
	}
	u, err := s.users.FindByID(l.UserID)
	if err != nil {
		return nil, err
	}
	return s.auth.SessionFor(u, req.Client == "web", req.Device)
}

// Invitation: quién invitó y a qué, para que el correo de confirmación lo diga.
type Invitation struct {
	Inviter, Org string
	Client       bool
}

// RequestEmailConfirmation manda a ese correo el enlace que lo confirma para la
// cuenta. No lo devuelve nunca: en otras manos no demostraría nada.
func (s *AccountService) RequestEmailConfirmation(ctx context.Context, u *domain.User, email, lang string, inv *Invitation) (bool, error) {
	k := mailConfirm
	args := map[string]string{}
	if inv != nil {
		args["inviter"], args["org"] = inv.Inviter, inv.Org
		k = mailConfirmInvited
		if inv.Client {
			k = mailConfirmClient
		}
	}
	return s.sendConfirmation(ctx, u, email, 0, func(link string) domain.Email {
		return renderEmail(emailLocale(u.Locale, lang), s.publicURL, email, k, args, link)
	})
}

// sendConfirmation crea el enlace y manda el correo que arme `compose`.
func (s *AccountService) sendConfirmation(ctx context.Context, u *domain.User, email string, limit int, compose func(link string) domain.Email) (bool, error) {
	if s.mail == nil {
		return false, nil
	}
	// Uno por minuto: si no, sirve para llenar el buzón de cualquiera.
	recent, err := s.accounts.RecentConfirmation(u.ID, email, s.now().Add(-time.Minute))
	if err != nil || recent {
		return recent, err
	}
	token, hash, err := repository.GenerateAccountLink()
	if err != nil {
		return false, err
	}
	now := s.now()
	l := &domain.AccountLink{UserID: u.ID, Purpose: domain.LinkConfirmEmail, TokenHash: hash,
		CreatedByUserID: u.ID, Email: email, ExpiresAt: now.Add(welcomeTTL)}
	if err := s.accounts.CreateConfirmLink(l, limit, now.Add(-24*time.Hour)); err != nil {
		return false, err
	}
	ctx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()
	if !s.send(ctx, compose(s.publicURL+"/app/confirm-email#"+token)) {
		// El que tuviera antes sigue sirviendo.
		return false, s.accounts.DropLink(l.ID)
	}
	return true, s.accounts.KeepOnlyLink(l, s.now())
}

// ChangeEmail pide el cambio del correo propio: no cambia hasta que se abra el
// enlace que llega al nuevo. Contesta lo mismo, también cuando el correo falla,
// esté o no cogido por otra cuenta: a esa dirección se le manda un aviso en
// lugar del enlace.
func (s *AccountService) ChangeEmail(ctx context.Context, userID, email, lang string) error {
	u, err := s.users.FindByID(userID)
	if err != nil {
		return err
	}
	email = repository.NormalizeEmail(email)
	if email == repository.NormalizeEmail(u.Email) {
		return nil
	}
	if email == "" {
		return s.users.UpdateUser(userID, map[string]any{"email": ""})
	}
	if s.mail == nil {
		return ErrMailOff
	}
	other, err := s.accounts.FindByEmail(email)
	if err != nil && !errors.Is(err, gorm.ErrRecordNotFound) {
		return err
	}
	taken := err == nil && other.ID != userID
	sent, err := s.sendConfirmation(ctx, u, email, addressesPerDay, func(link string) domain.Email {
		if taken {
			return renderEmail(emailLocale(other.Locale, lang), s.publicURL, email, mailTaken, nil, s.publicURL+"/app/")
		}
		return renderEmail(emailLocale(u.Locale, lang), s.publicURL, email, mailConfirm, nil, link)
	})
	if err != nil {
		return err
	}
	if !sent {
		return ErrMailFailed
	}
	return nil
}

// Awaiting: si la cuenta tiene algo esperando a que confirme su correo.
func (s *AccountService) Awaiting(userID string) (*domain.AwaitingAccess, error) {
	u, err := s.users.FindByID(userID)
	if err != nil {
		return nil, err
	}
	out := &domain.AwaitingAccess{CanEmail: s.mail != nil}
	if u.Email == "" || u.EmailConfirmed() {
		return out, nil
	}
	out.Waiting, err = s.accounts.HasPendingAccess(userID, repository.NormalizeEmail(u.Email), s.now())
	if out.Waiting {
		out.Email = u.Email
	}
	return out, err
}

// ConfirmEmail canjea el enlace. Sólo lo canjea la cuenta que lo pidió, con su
// sesión: hace falta tener el buzón y la cuenta a la vez.
func (s *AccountService) ConfirmEmail(userID, token string) (string, error) {
	l, err := s.accounts.UseLink(token, domain.LinkConfirmEmail, s.now(), func(tx *gorm.DB, l *domain.AccountLink) error {
		if l.UserID != userID {
			return repository.ErrLinkInvalid
		}
		return repository.ConfirmEmail(tx, userID, l.Email)
	})
	if err != nil {
		return "", err
	}
	return l.Email, nil
}

// ForgotPassword manda el enlace para restablecer, si hay a quién.
//
// Contesta lo mismo exista o no la cuenta, y tarde lo mismo (el correo sale
// aparte): si no, sirve para averiguar qué usuarios y qué correos hay.
func (s *AccountService) ForgotPassword(ctx context.Context, login, lang string) error {
	if s.mail == nil {
		return ErrMailOff
	}
	// Todo aparte, también buscar la cuenta y crear el enlace: si sólo el
	// correo saliera aparte, una cuenta que existe tardaría lo que tardan esas
	// escrituras, y medir la respuesta diría qué cuentas hay.
	work := func(ctx context.Context) {
		u, err := s.accounts.FindByLogin(login)
		if err != nil || u.SetupPending || u.Email == "" {
			return
		}
		token, err := s.newLink(u.ID, domain.LinkReset, "", u.ID, resetTTL)
		if err != nil {
			lg.Error("forgot password: " + err.Error())
			return
		}
		s.send(ctx, renderEmail(emailLocale(u.Locale, lang), s.publicURL, u.Email, mailReset,
			map[string]string{"name": displayName(u)},
			s.publicURL+"/app/reset-password#"+token))
	}
	if s.async {
		go work(context.WithoutCancel(ctx))
	} else {
		work(ctx)
	}
	return nil
}

// ResetPassword pone la contraseña nueva, cierra todas las sesiones (como
// cambiarla: si la restableces es porque alguien podía saberla) y abre una.
func (s *AccountService) ResetPassword(req domain.ResetPasswordRequest) (*domain.AuthResponse, error) {
	hashed, err := repository.HashPassword(req.Password)
	if err != nil {
		return nil, err
	}
	l, err := s.accounts.UseLink(req.Token, domain.LinkReset, s.now(), func(tx *gorm.DB, l *domain.AccountLink) error {
		res := tx.Model(&domain.User{}).Where("id = ? AND NOT setup_pending", l.UserID).Updates(map[string]any{
			"password": hashed, "must_change_password": false,
		})
		if res.Error != nil {
			return res.Error
		}
		if res.RowsAffected == 0 {
			return repository.ErrLinkInvalid
		}
		return repository.RevokeCredentials(tx, l.UserID)
	})
	if err != nil {
		return nil, err
	}
	if err := s.auth.RevokeSessions(l.UserID); err != nil {
		return nil, err
	}
	u, err := s.users.FindByID(l.UserID)
	if err != nil {
		return nil, err
	}
	return s.auth.SessionFor(u, req.Client == "web", req.Device)
}

func (s *AccountService) newLink(userID, purpose, orgID, byID string, ttl time.Duration) (string, error) {
	plain, hash, err := repository.GenerateAccountLink()
	if err != nil {
		return "", err
	}
	now := s.now()
	l := &domain.AccountLink{
		UserID: userID, Purpose: purpose, TokenHash: hash, OrgID: orgID,
		CreatedByUserID: byID, ExpiresAt: now.Add(ttl),
	}
	if err := s.accounts.CreateLink(l, now); err != nil {
		return "", err
	}
	_ = s.accounts.PruneLinks(now)
	return plain, nil
}

// send: si salió. Un fallo se apunta y no tumba nada: el alta ya está hecha y
// el admin recibe el enlace a mano.
func (s *AccountService) send(ctx context.Context, e domain.Email) bool {
	if s.mail == nil {
		return false
	}
	if err := s.mail.Send(ctx, e); err != nil {
		lg.Error("email: " + err.Error())
		return false
	}
	return true
}

// emailLocale: el idioma guardado de quien lo va a leer y, si no eligió, el
// de la petición.
func emailLocale(saved, acceptLanguage string) i18n.Locale {
	if l, ok := i18n.Known(saved); ok {
		return l
	}
	return i18n.FromAcceptLanguage(acceptLanguage)
}

// displayName: la regla de `nombreVisible` (repository/nombres.go) para quien
// ya está cargado en Go: el nombre, y sólo si no lo hay, el usuario.
func displayName(u *domain.User) string {
	if n := strings.TrimSpace(u.Name); n != "" {
		return n
	}
	return u.Username
}

func randomSecret() (string, error) {
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		return "", err
	}
	return base64.RawURLEncoding.EncodeToString(raw), nil
}
