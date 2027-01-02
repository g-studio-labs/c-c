package service

import (
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/url"
	"strings"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/webauthn"
	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

var (
	// ErrPasskeyRejected is the only answer to a sign-in that does not hold:
	// telling the reasons apart would only serve whoever is trying.
	ErrPasskeyRejected = errors.New("passkey-failed")
	// ErrPasskeyProof: the password or passkey given to add or remove one.
	ErrPasskeyProof   = errors.New("reauth-failed")
	ErrPasskeyInvalid = errors.New("passkey-invalid")
	ErrPasskeyLimit   = errors.New("passkey-limit")
	ErrNoPasskeys     = errors.New("passkey-none")
)

// PasskeyService: signing in with a passkey, and managing one's own. The web
// does it; the desktop gets it by signing in through the browser.
type PasskeyService struct {
	repo    *repository.PasskeyRepository
	auth    *AuthService
	desktop *DesktopSignInService
	rp      *webauthn.WebAuthn
	now     func() time.Time
}

// NewPasskeyService binds passkeys to the web app at publicURL: its host is the
// relying party and its origin the only one accepted.
func NewPasskeyService(repo *repository.PasskeyRepository, auth *AuthService, desktop *DesktopSignInService, publicURL string) (*PasskeyService, error) {
	u, err := url.Parse(publicURL)
	if err != nil {
		return nil, err
	}
	rp, err := webauthn.New(&webauthn.Config{
		RPID:          u.Hostname(),
		RPDisplayName: "cac",
		RPOrigins:     []string{u.Scheme + "://" + u.Host},
		AuthenticatorSelection: protocol.AuthenticatorSelection{
			ResidentKey:        protocol.ResidentKeyRequirementRequired,
			RequireResidentKey: protocol.ResidentKeyRequired(),
			UserVerification:   protocol.VerificationRequired,
		},
	})
	if err != nil {
		return nil, err
	}
	return &PasskeyService{repo: repo, auth: auth, desktop: desktop, rp: rp, now: time.Now}, nil
}

// WithClock is for tests.
func (s *PasskeyService) WithClock(now func() time.Time) *PasskeyService {
	s.now = now
	return s
}

// passkeyUser is a person as the library sees them.
type passkeyUser struct {
	user        *domain.User
	displayName string
	rows        []domain.Passkey
}

func (u passkeyUser) WebAuthnID() []byte          { return []byte(u.user.ID) }
func (u passkeyUser) WebAuthnName() string        { return u.user.Username }
func (u passkeyUser) WebAuthnDisplayName() string { return u.displayName }

func (u passkeyUser) WebAuthnCredentials() []webauthn.Credential {
	out := make([]webauthn.Credential, len(u.rows))
	for i, row := range u.rows {
		var transports []protocol.AuthenticatorTransport
		for _, t := range strings.Split(row.Transports, ",") {
			if t != "" {
				transports = append(transports, protocol.AuthenticatorTransport(t))
			}
		}
		out[i] = webauthn.Credential{
			ID:            row.CredentialID,
			PublicKey:     row.PublicKey,
			Transport:     transports,
			Flags:         webauthn.NewCredentialFlags(protocol.AuthenticatorFlags(row.Flags)),
			Authenticator: webauthn.Authenticator{AAGUID: row.AAGUID, SignCount: uint32(row.SignCount)},
		}
	}
	return out
}

func (s *PasskeyService) person(userID string) (passkeyUser, error) {
	user, err := s.auth.repo.FindByID(userID)
	if err != nil {
		return passkeyUser{}, err
	}
	name, err := s.repo.DisplayName(userID)
	if err != nil {
		return passkeyUser{}, err
	}
	rows, err := s.repo.List(userID)
	return passkeyUser{user: user, displayName: name, rows: rows}, err
}

func (s *PasskeyService) open(purpose, userID, binding string, options any, session *webauthn.SessionData) (*domain.PasskeyChallenge, error) {
	raw, err := json.Marshal(session)
	if err != nil {
		return nil, err
	}
	now := s.now()
	row := &domain.PasskeyCeremony{
		ID: uuid.NewString(), Purpose: purpose, UserID: userID, Binding: binding,
		Session: raw, ExpiresAt: now.Add(domain.PasskeyCeremonyTTL),
	}
	if err := s.repo.SaveCeremony(row, now); err != nil {
		return nil, err
	}
	return &domain.PasskeyChallenge{CeremonyID: row.ID, Options: options}, nil
}

func (s *PasskeyService) take(ceremonyID, purpose string) (*domain.PasskeyCeremony, webauthn.SessionData, error) {
	var session webauthn.SessionData
	row, err := s.repo.TakeCeremony(ceremonyID, purpose, s.now())
	if err != nil {
		return nil, session, err
	}
	return row, session, json.Unmarshal(row.Session, &session)
}

// ─── Signing in ──────────────────────────────────────────────────────────────

func (s *PasskeyService) beginAssertion(purpose, binding string) (*domain.PasskeyChallenge, error) {
	options, session, err := s.rp.BeginDiscoverableLogin(webauthn.WithUserVerification(protocol.VerificationRequired))
	if err != nil {
		return nil, err
	}
	return s.open(purpose, "", binding, options, session)
}

func (s *PasskeyService) BeginSignIn() (*domain.PasskeyChallenge, error) {
	return s.beginAssertion(domain.PasskeyForSignIn, "")
}

func (s *PasskeyService) SignIn(req domain.PasskeyLoginRequest) (*domain.AuthResponse, error) {
	_, session, err := s.take(req.CeremonyID, domain.PasskeyForSignIn)
	if err != nil {
		return nil, err
	}
	user, err := s.assert(session, req.Credential)
	if err != nil {
		return nil, err
	}
	if req.Device != nil {
		return s.auth.SessionFor(user, req.Client == "web", *req.Device)
	}
	return s.auth.SessionFor(user, req.Client == "web")
}

// assert says who answered a sign-in challenge, with the same rules as the
// password: a pending account does not get in.
func (s *PasskeyService) assert(session webauthn.SessionData, answer []byte) (*domain.User, error) {
	parsed, err := protocol.ParseCredentialRequestResponseBytes(answer)
	if err != nil {
		return nil, ErrPasskeyRejected
	}
	var row *domain.Passkey
	var who passkeyUser
	var failed error
	credential, err := s.rp.ValidateDiscoverableLogin(func(rawID, handle []byte) (webauthn.User, error) {
		if row, failed = s.repo.FindByCredential(rawID); failed != nil {
			return nil, failed
		}
		if row.UserID != string(handle) {
			return nil, ErrPasskeyRejected
		}
		who, failed = s.person(row.UserID)
		return who, failed
	}, session, parsed)
	if failed != nil && !errors.Is(failed, repository.ErrPasskeyNotFound) {
		return nil, failed
	}
	if err != nil || who.user.SetupPending {
		return nil, ErrPasskeyRejected
	}
	if err := s.used(row, credential); err != nil {
		return nil, err
	}
	return who.user, nil
}

// used refuses a signature counter that did not move forward (a copy of the key
// somewhere) and stores the new one. Synced passkeys always send zero.
func (s *PasskeyService) used(row *domain.Passkey, credential *webauthn.Credential) error {
	if credential.Authenticator.CloneWarning {
		return ErrPasskeyRejected
	}
	return s.repo.Used(row.ID, int64(credential.Authenticator.SignCount), int16(credential.Flags.ProtocolValue()), s.now())
}

// ─── Desktop approval ────────────────────────────────────────────────────────

func desktopBinding(requestID string) string {
	return hex.EncodeToString(repository.HashDesktopRequestID(requestID))
}

func (s *PasskeyService) BeginDesktopApproval(requestID string) (*domain.PasskeyChallenge, error) {
	return s.beginAssertion(domain.PasskeyForDesktop, desktopBinding(requestID))
}

// ApproveDesktop is Approve of the desktop sign-in, with a passkey instead of
// the password. Like it, it never takes the browser's session for an answer.
func (s *PasskeyService) ApproveDesktop(req domain.DesktopPasskeyApproveRequest) (string, error) {
	row, session, err := s.take(req.CeremonyID, domain.PasskeyForDesktop)
	if err != nil {
		return "", err
	}
	if row.Binding != desktopBinding(req.RequestID) {
		return "", repository.ErrPasskeyCeremony
	}
	return s.desktop.approveAs(req.RequestID, func() (*domain.User, error) {
		return s.assert(session, req.Credential)
	})
}

// ─── Managing one's own ──────────────────────────────────────────────────────

func (s *PasskeyService) List(userID string) ([]domain.PasskeyInfo, error) {
	rows, err := s.repo.List(userID)
	if err != nil {
		return nil, err
	}
	out := make([]domain.PasskeyInfo, len(rows))
	for i, r := range rows {
		out[i] = passkeyInfo(r)
	}
	return out, nil
}

func passkeyInfo(r domain.Passkey) domain.PasskeyInfo {
	return domain.PasskeyInfo{ID: r.ID, Name: r.Name, CreatedAt: r.CreatedAt, LastUsedAt: r.LastUsedAt}
}

// BeginProof asks one of the person's passkeys to stand in for the password.
func (s *PasskeyService) BeginProof(userID string) (*domain.PasskeyChallenge, error) {
	who, err := s.person(userID)
	if err != nil {
		return nil, err
	}
	if len(who.rows) == 0 {
		return nil, ErrNoPasskeys
	}
	options, session, err := s.rp.BeginLogin(who, webauthn.WithUserVerification(protocol.VerificationRequired))
	if err != nil {
		return nil, err
	}
	return s.open(domain.PasskeyForProof, userID, "", options, session)
}

// Prove: a signed-in session alone neither adds nor removes a passkey.
func (s *PasskeyService) Prove(userID string, proof domain.PasskeyProof) error {
	who, err := s.person(userID)
	if err != nil {
		return err
	}
	if proof.Password != "" {
		match, err := repository.CompareHash(proof.Password, who.user.Password)
		if err != nil || !match {
			return ErrPasskeyProof
		}
		return nil
	}
	row, session, err := s.take(proof.CeremonyID, domain.PasskeyForProof)
	if errors.Is(err, repository.ErrPasskeyCeremony) || (err == nil && row.UserID != userID) {
		return ErrPasskeyProof
	}
	if err != nil {
		return err
	}
	parsed, err := protocol.ParseCredentialRequestResponseBytes(proof.Credential)
	if err != nil {
		return ErrPasskeyProof
	}
	credential, err := s.rp.ValidateLogin(who, session, parsed)
	if err != nil {
		return ErrPasskeyProof
	}
	stored, err := s.repo.FindByCredential(credential.ID)
	if err != nil {
		return err
	}
	if err := s.used(stored, credential); errors.Is(err, ErrPasskeyRejected) {
		return ErrPasskeyProof
	} else if err != nil {
		return err
	}
	return nil
}

// BeginAdd opens a registration. The proof is asked here, and only the ceremony
// it opens can finish it.
func (s *PasskeyService) BeginAdd(userID string, proof domain.PasskeyProof) (*domain.PasskeyChallenge, error) {
	if err := s.Prove(userID, proof); err != nil {
		return nil, err
	}
	who, err := s.person(userID)
	if err != nil {
		return nil, err
	}
	if len(who.rows) >= domain.MaxPasskeys {
		return nil, ErrPasskeyLimit
	}
	options, session, err := s.rp.BeginRegistration(who,
		webauthn.WithExclusions(webauthn.Credentials(who.WebAuthnCredentials()).CredentialDescriptors()))
	if err != nil {
		return nil, err
	}
	return s.open(domain.PasskeyForRegister, userID, "", options, session)
}

func (s *PasskeyService) Add(userID string, req domain.AddPasskeyRequest, fallbackName string) (*domain.PasskeyInfo, error) {
	ceremony, session, err := s.take(req.CeremonyID, domain.PasskeyForRegister)
	if err != nil {
		return nil, err
	}
	if ceremony.UserID != userID {
		return nil, repository.ErrPasskeyCeremony
	}
	who, err := s.person(userID)
	if err != nil {
		return nil, err
	}
	parsed, err := protocol.ParseCredentialCreationResponseBytes(req.Credential)
	if err != nil {
		return nil, ErrPasskeyInvalid
	}
	credential, err := s.rp.CreateCredential(who, session, parsed)
	if err != nil {
		return nil, ErrPasskeyInvalid
	}
	name := domain.CleanDeviceText(req.Name, 64)
	if name == "" {
		name = domain.CleanDeviceText(fallbackName, 64)
	}
	transports := make([]string, len(credential.Transport))
	for i, t := range credential.Transport {
		transports[i] = string(t)
	}
	row := domain.Passkey{
		ID: uuid.NewString(), UserID: userID, CredentialID: credential.ID, PublicKey: credential.PublicKey,
		Name: name, SignCount: int64(credential.Authenticator.SignCount),
		Flags: int16(credential.Flags.ProtocolValue()), Transports: domain.CleanDeviceText(strings.Join(transports, ","), 64),
		AAGUID: credential.Authenticator.AAGUID, CreatedAt: s.now(),
	}
	if err := s.repo.Create(&row); err != nil {
		return nil, err
	}
	info := passkeyInfo(row)
	return &info, nil
}

func (s *PasskeyService) Rename(userID, id, name string) error {
	return s.repo.Rename(userID, id, domain.CleanDeviceText(name, 64))
}

func (s *PasskeyService) Remove(userID, id string, proof domain.PasskeyProof) error {
	if err := s.Prove(userID, proof); err != nil {
		return err
	}
	return s.repo.Delete(userID, id)
}
