package repository

import (
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
)

var (
	// ErrLinkInvalid: el enlace no existe, ya se usó o caducó. Las tres cosas
	// se contestan igual: distinguirlas sólo le sirve a quien prueba tokens.
	ErrLinkInvalid = errors.New("account link is invalid")
	ErrEmailTaken  = errors.New("email already in use")
)

// HashAccountLink: el HMAC de un token de enlace. Con su propio prefijo, como
// los demás (`pat:`, `deploy:`), para que el hash de un tipo de token nunca
// valga como el de otro.
func HashAccountLink(plain string) []byte {
	mac := hmac.New(sha256.New, ingestSecret())
	mac.Write([]byte("account-link:" + plain))
	return mac.Sum(nil)
}

// GenerateAccountLink: un token aleatorio de 32 bytes, y su hash.
func GenerateAccountLink() (string, []byte, error) {
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		return "", nil, fmt.Errorf("failed to generate account link: %w", err)
	}
	plain := base64.RawURLEncoding.EncodeToString(raw)
	return plain, HashAccountLink(plain), nil
}

// NormalizeEmail: como se compara un correo. Sin espacios y en minúsculas: la
// parte local distingue mayúsculas según el estándar, pero ningún proveedor
// real lo hace, y dos cuentas para `Ana@x` y `ana@x` serían la misma persona.
func NormalizeEmail(email string) string {
	return strings.ToLower(strings.TrimSpace(email))
}

// EnsureUserIndexes: un correo, una cuenta. Parcial porque hay cuentas sin
// correo (las de antes de que se pidiera), y sobre `lower()` porque así se
// compara (NormalizeEmail). Con el índice, dos altas a la vez del mismo correo
// chocan en la base y no en una comprobación previa que no ve a la otra.
func EnsureUserIndexes(db *gorm.DB) error {
	return db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email_lower
		ON users (lower(email)) WHERE email <> ''`).Error
}

type AccountRepository struct{ db *gorm.DB }

func NewAccountRepository(db *gorm.DB) *AccountRepository { return &AccountRepository{db: db} }

// FindByEmail: la cuenta de un correo, comparado como NormalizeEmail.
func (r *AccountRepository) FindByEmail(email string) (*domain.User, error) {
	var u domain.User
	err := r.db.Where("lower(email) = ? AND email <> ''", NormalizeEmail(email)).First(&u).Error
	if err != nil {
		return nil, err
	}
	return &u, nil
}

// FindByLogin: la cuenta de un usuario o de un correo, lo que la persona
// recuerde. El usuario se mira primero: es único siempre, el correo no en las
// cuentas viejas sin él.
func (r *AccountRepository) FindByLogin(login string) (*domain.User, error) {
	login = strings.TrimSpace(login)
	u, err := findByUsernameFold(r.db, login)
	if err == nil {
		return u, nil
	}
	if !errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, err
	}
	return r.FindByEmail(login)
}

// CreatePendingMember crea la cuenta pendiente y la hace miembro de la
// organización, en una transacción: una cuenta sin organización no la vería
// nadie para reenviarle el enlace.
func (r *AccountRepository) CreatePendingMember(u *domain.User, orgID string, role domain.OrgRole) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Create(u).Error; err != nil {
			if isUniqueViolation(err) {
				return ErrEmailTaken
			}
			return err
		}
		return tx.Create(&domain.OrgMembership{OrgID: orgID, UserID: u.ID, Role: role}).Error
	})
}

// AddMember hace miembro a alguien de una organización si aún no lo es.
func (r *AccountRepository) AddMember(orgID, userID string, role domain.OrgRole) error {
	return r.db.Clauses(clause.OnConflict{DoNothing: true}).
		Create(&domain.OrgMembership{OrgID: orgID, UserID: userID, Role: role}).Error
}

// CreateLink guarda un enlace nuevo y da por usados los anteriores de la misma
// persona y el mismo propósito: el último correo es el único que vale.
func (r *AccountRepository) CreateLink(l *domain.AccountLink, now time.Time) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Model(&domain.AccountLink{}).
			Where("user_id = ? AND purpose = ? AND used_at IS NULL", l.UserID, l.Purpose).
			Update("used_at", now).Error; err != nil {
			return err
		}
		if l.ID == "" {
			l.ID = uuid.NewString()
		}
		return tx.Create(l).Error
	})
}

// ErrTooManyAddresses: la cuenta ya pidió confirmar demasiadas direcciones.
var ErrTooManyAddresses = errors.New("too-many-addresses")

// CreateConfirmLink guarda un enlace de confirmación sin dar por usados los
// anteriores: eso lo hace KeepOnlyLink cuando el nuevo salió. Con `limit` > 0,
// no deja pasar de ese número de direcciones distintas desde `since`. Bloquea
// la fila de la persona: pedidos a la vez se cuentan de uno en uno.
func (r *AccountRepository) CreateConfirmLink(l *domain.AccountLink, limit int, since time.Time) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		if limit > 0 {
			var u domain.User
			if err := tx.Clauses(clause.Locking{Strength: "NO KEY UPDATE"}).Select("id").First(&u, "id = ?", l.UserID).Error; err != nil {
				return err
			}
			var others int64
			if err := tx.Model(&domain.AccountLink{}).Distinct("email").
				Where("user_id = ? AND purpose = ? AND email <> ? AND created_at > ?", l.UserID, l.Purpose, l.Email, since).
				Count(&others).Error; err != nil {
				return err
			}
			if others >= int64(limit) {
				return ErrTooManyAddresses
			}
		}
		if l.ID == "" {
			l.ID = uuid.NewString()
		}
		return tx.Create(l).Error
	})
}

// KeepOnlyLink apunta que el enlace salió por correo y deja sin valor los
// anteriores de la misma persona y propósito.
func (r *AccountRepository) KeepOnlyLink(l *domain.AccountLink, now time.Time) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Model(&domain.AccountLink{}).
			Where("user_id = ? AND purpose = ? AND used_at IS NULL AND id <> ?", l.UserID, l.Purpose, l.ID).
			Update("used_at", now).Error; err != nil {
			return err
		}
		return tx.Model(&domain.AccountLink{}).Where("id = ?", l.ID).Update("emailed", true).Error
	})
}

// DropLink borra un enlace que no llegó a salir.
func (r *AccountRepository) DropLink(id string) error {
	return r.db.Unscoped().Delete(&domain.AccountLink{}, "id = ?", id).Error
}

// FindLink: un enlace vivo (sin usar y sin caducar) de ese propósito.
func (r *AccountRepository) FindLink(plain, purpose string, now time.Time) (*domain.AccountLink, error) {
	var l domain.AccountLink
	err := r.db.Where("token_hash = ? AND purpose = ? AND used_at IS NULL AND expires_at > ?",
		HashAccountLink(plain), purpose, now).First(&l).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrLinkInvalid
	}
	if err != nil {
		return nil, err
	}
	return &l, nil
}

// UseLink gasta un enlace y aplica lo que trae, en una transacción: o las dos
// cosas, o ninguna. La fila se bloquea antes de mirarla, así que dos clics al
// mismo enlace no lo usan dos veces; y si `apply` falla (el usuario elegido ya
// existe), el enlace sigue vivo para intentarlo con otro.
func (r *AccountRepository) UseLink(plain, purpose string, now time.Time, apply func(tx *gorm.DB, l *domain.AccountLink) error) (*domain.AccountLink, error) {
	var l domain.AccountLink
	err := r.db.Transaction(func(tx *gorm.DB) error {
		err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).
			Where("token_hash = ? AND purpose = ? AND used_at IS NULL AND expires_at > ?",
				HashAccountLink(plain), purpose, now).
			First(&l).Error
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return ErrLinkInvalid
		}
		if err != nil {
			return err
		}
		if err := apply(tx, &l); err != nil {
			return err
		}
		return tx.Model(&domain.AccountLink{}).Where("id = ?", l.ID).Update("used_at", now).Error
	})
	if err != nil {
		return nil, err
	}
	return &l, nil
}

// PruneLinks borra los enlaces que ya no valen y llevan un mes así: lo que
// queda de un enlace usado no sirve más que para saber cuándo se usó.
func (r *AccountRepository) PruneLinks(now time.Time) error {
	cutoff := now.Add(-30 * 24 * time.Hour)
	return r.db.Where("expires_at < ? OR used_at < ?", cutoff, cutoff).Delete(&domain.AccountLink{}).Error
}

// UsernameTaken: si un usuario ya existe, dentro de la transacción del enlace.
func UsernameTaken(tx *gorm.DB, username, exceptID string) (bool, error) {
	var n int64
	err := tx.Model(&domain.User{}).Where("lower(username) = lower(?) AND id <> ?", username, exceptID).Count(&n).Error
	return n > 0, err
}

// IsUniqueViolation: si un error de la base es un índice único que chocó.
func IsUniqueViolation(err error) bool { return isUniqueViolation(err) }

// CreatePendingUser: una cuenta sin membresía, la de un cliente.
func (r *AccountRepository) CreatePendingUser(u *domain.User) error {
	err := r.db.Create(u).Error
	if isUniqueViolation(err) {
		return ErrEmailTaken
	}
	return err
}

// MarkLinkEmailed apunta que el enlace salió por correo, y a cuál.
func (r *AccountRepository) MarkLinkEmailed(plain, email string) error {
	return r.db.Model(&domain.AccountLink{}).Where("token_hash = ?", HashAccountLink(plain)).
		Updates(map[string]any{"emailed": true, "email": NormalizeEmail(email)}).Error
}

// RecentConfirmation: si ya salió un enlace a ese correo hace un momento.
func (r *AccountRepository) RecentConfirmation(userID, email string, since time.Time) (bool, error) {
	var n int64
	err := r.db.Model(&domain.AccountLink{}).
		Where("user_id = ? AND purpose = ? AND email = ? AND used_at IS NULL AND emailed AND created_at > ?",
			userID, domain.LinkConfirmEmail, email, since).Count(&n).Error
	return n > 0, err
}

// ConfirmEmail pone y confirma el correo, y da por buenas las concesiones de
// cliente que lo esperaban. Dentro de la transacción del enlace.
func ConfirmEmail(tx *gorm.DB, userID, email string) error {
	err := tx.Model(&domain.User{}).Where("id = ?", userID).
		Updates(map[string]any{"email": email, "verified_email": email}).Error
	if isUniqueViolation(err) {
		return ErrEmailTaken
	}
	if err != nil {
		return err
	}
	return tx.Model(&domain.ClientGrant{}).Where("user_id = ? AND pending_email = ?", userID, email).
		Update("pending_email", "").Error
}

// ActivateOrgGrants: quien termina el alta con un enlace que le dio a mano el
// admin ve lo que esa organización le asignó, sin dar por confirmado el correo.
func ActivateOrgGrants(tx *gorm.DB, userID, orgID string) error {
	return tx.Model(&domain.ClientGrant{}).Where("user_id = ? AND org_id = ?", userID, orgID).
		Update("pending_email", "").Error
}

// RevokeCredentials revoca los tokens personales, con sus asignaciones de
// agente, y las passkeys. Dentro de la transacción de restablecer.
func RevokeCredentials(tx *gorm.DB, userID string) error {
	if err := recordAgents(tx, userID); err != nil {
		return err
	}
	mine := tx.Model(&domain.PersonalAccessToken{}).Select("id").Where("user_id = ?", userID)
	for _, assigned := range []any{&domain.SpaceAgent{}, &domain.ItemAgentAssignee{}} {
		if err := tx.Where("token_id IN (?)", mine).Delete(assigned).Error; err != nil {
			return err
		}
	}
	if err := tx.Where("user_id = ?", userID).Delete(&domain.PersonalAccessToken{}).Error; err != nil {
		return err
	}
	return tx.Where("user_id = ?", userID).Delete(&domain.Passkey{}).Error
}

// removedPerEvent: cuántos ids caben en un evento sin que el diario lo recorte.
const removedPerEvent = 500

// recordAgents apunta en el diario de la persona dónde estaban sus agentes,
// antes de quitarlos.
func recordAgents(tx *gorm.DB, userID string) error {
	var tokens []domain.PersonalAccessToken
	if err := tx.Where("user_id = ?", userID).Order("created_at").Find(&tokens).Error; err != nil {
		return err
	}
	journal := NewUserEventRepository(tx)
	for _, t := range tokens {
		var tasks, spaces []string
		if err := tx.Model(&domain.ItemAgentAssignee{}).Where("token_id = ?", t.ID).Pluck("item_id", &tasks).Error; err != nil {
			return err
		}
		if err := tx.Model(&domain.SpaceAgent{}).Where("token_id = ?", t.ID).Pluck("space_id", &spaces).Error; err != nil {
			return err
		}
		for len(tasks)+len(spaces) > 0 {
			out := domain.RemovedAgent{Name: t.Name, AgentName: t.AgentName}
			n := min(len(spaces), removedPerEvent)
			out.SpaceIDs, spaces = spaces[:n], spaces[n:]
			m := min(len(tasks), removedPerEvent-n)
			out.TaskIDs, tasks = tasks[:m], tasks[m:]
			data, err := json.Marshal(out)
			if err != nil {
				return err
			}
			if _, _, err := journal.Append(domain.UserEventInput{UserID: userID, Type: domain.UserEventAgentsRemoved},
				data, time.Now); err != nil {
				return err
			}
		}
	}
	return nil
}

// AgentPlaces: en cuántas tareas y espacios están puestos los agentes de sus
// tokens.
func (r *AccountRepository) AgentPlaces(userID string) (tasks, spaces int, err error) {
	var out struct{ Tasks, Spaces int }
	err = r.db.Raw(`SELECT
		(SELECT COUNT(DISTINCT a.item_id) FROM item_agent_assignees a
			JOIN personal_access_tokens t ON t.id = a.token_id WHERE t.user_id = ?) AS tasks,
		(SELECT COUNT(DISTINCT s.space_id) FROM space_agents s
			JOIN personal_access_tokens t ON t.id = s.token_id WHERE t.user_id = ?) AS spaces`,
		userID, userID).Scan(&out).Error
	return out.Tasks, out.Spaces, err
}

// Credentials: los tokens personales vivos y cuántas passkeys hay.
func (r *AccountRepository) Credentials(userID string, now time.Time) ([]domain.ResetToken, int, error) {
	var tokens []domain.ResetToken
	if err := r.db.Model(&domain.PersonalAccessToken{}).Select("name, agent_name, scopes").
		Where("user_id = ? AND (expires_at IS NULL OR expires_at > ?)", userID, now).
		Order("created_at").Scan(&tokens).Error; err != nil {
		return nil, 0, err
	}
	var passkeys int64
	err := r.db.Model(&domain.Passkey{}).Where("user_id = ?", userID).Count(&passkeys).Error
	return tokens, int(passkeys), err
}

// RevokeHandLinks da por usados los enlaces de alta que no salieron por correo.
func (r *AccountRepository) RevokeHandLinks(userID string, now time.Time) error {
	return r.db.Model(&domain.AccountLink{}).
		Where("user_id = ? AND purpose = ? AND used_at IS NULL AND NOT emailed", userID, domain.LinkWelcome).
		Update("used_at", now).Error
}

// BelongsElsewhere: si la cuenta es miembro o cliente de otra organización.
func (r *AccountRepository) BelongsElsewhere(userID, orgID string) (bool, error) {
	return BelongsElsewhere(r.db, userID, orgID)
}

// BelongsElsewhere, también dentro de la transacción de un enlace.
func BelongsElsewhere(db *gorm.DB, userID, orgID string) (bool, error) {
	var yes bool
	err := db.Raw(`SELECT
		EXISTS (SELECT 1 FROM org_memberships WHERE user_id = ? AND org_id <> ?) OR
		EXISTS (SELECT 1 FROM client_grants WHERE user_id = ? AND org_id <> ? AND revoked_at IS NULL)`,
		userID, orgID, userID, orgID).Scan(&yes).Error
	return yes, err
}

// HasPendingAccess: algo asignado o una invitación que esperan a que confirme
// ese correo.
func (r *AccountRepository) HasPendingAccess(userID, email string, now time.Time) (bool, error) {
	var yes bool
	err := r.db.Raw(`SELECT
		EXISTS (SELECT 1 FROM client_grants WHERE user_id = ? AND revoked_at IS NULL AND pending_email = ?) OR
		EXISTS (SELECT 1 FROM org_invitations WHERE invited_user_id = ? AND status = ? AND email = ?
			AND (expires_at IS NULL OR expires_at > ?))`,
		userID, email, userID, domain.InvitePending, email, now).Scan(&yes).Error
	return yes, err
}
