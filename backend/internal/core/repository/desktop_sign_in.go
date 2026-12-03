package repository

import (
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"errors"
	"fmt"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
)

var (
	ErrDesktopRequestUnknown  = errors.New("request-unknown")
	ErrDesktopRequestExpired  = errors.New("request-expired")
	ErrDesktopAlreadyApproved = errors.New("already-approved")
	// ErrDesktopCodeInvalid: un solo error para todo lo que falle en un código
	// (no existe, caducó, ya se usó, el verifier no casa): distinguirlos sólo
	// le serviría a quien prueba.
	ErrDesktopCodeInvalid = errors.New("code-invalid")
)

// Con su propio prefijo cada uno, como HashAccountLink: el hash de un id de
// pedido nunca vale como el de un código, ni al revés.
func HashDesktopRequestID(plain string) []byte { return desktopHash("desktop-request:", plain) }
func HashDesktopCode(plain string) []byte      { return desktopHash("desktop-code:", plain) }

func desktopHash(prefix, plain string) []byte {
	mac := hmac.New(sha256.New, ingestSecret())
	mac.Write([]byte(prefix + plain))
	return mac.Sum(nil)
}

// RandomDesktopSecret: 32 bytes al azar en base64url (43 caracteres).
func RandomDesktopSecret() (string, error) {
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		return "", fmt.Errorf("failed to generate a desktop sign-in secret: %w", err)
	}
	return base64.RawURLEncoding.EncodeToString(raw), nil
}

type DesktopSignInRepository struct{ db *gorm.DB }

func NewDesktopSignInRepository(db *gorm.DB) *DesktopSignInRepository {
	return &DesktopSignInRepository{db: db}
}

func (r *DesktopSignInRepository) Create(req *domain.DesktopSignInRequest) error {
	if req.ID == "" {
		req.ID = uuid.NewString()
	}
	return r.db.Create(req).Error
}

// Prune borra los pedidos que caducaron hace más de un día. Pasado ese día, un
// código repetido ya no revoca nada: su sesión ya tuvo que rotar.
func (r *DesktopSignInRepository) Prune(now time.Time) error {
	return r.db.Where("expires_at < ?", now.Add(-24*time.Hour)).Delete(&domain.DesktopSignInRequest{}).Error
}

func (r *DesktopSignInRepository) FindByRequestID(plain string) (*domain.DesktopSignInRequest, error) {
	var req domain.DesktopSignInRequest
	err := r.db.Where("request_hash = ?", HashDesktopRequestID(plain)).First(&req).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrDesktopRequestUnknown
	}
	if err != nil {
		return nil, err
	}
	return &req, nil
}

// Approve marca el pedido aprobado y le pone su código, en una sola
// sentencia condicionada: de dos aprobaciones a la vez sólo una emite código.
// La caducidad la mira el servicio antes de pedir la contraseña, con este
// mismo `now`.
func (r *DesktopSignInRepository) Approve(id, userID string, codeHash []byte, now time.Time) error {
	res := r.db.Model(&domain.DesktopSignInRequest{}).
		Where("id = ? AND approved_at IS NULL", id).
		Updates(map[string]any{
			"approved_at":      now,
			"approved_user_id": userID,
			"code_hash":        codeHash,
			"code_expires_at":  now.Add(domain.DesktopCodeTTL),
		})
	if res.Error != nil {
		return res.Error
	}
	if res.RowsAffected != 1 {
		return ErrDesktopAlreadyApproved
	}
	return nil
}

// Redeemed: lo que deja un canje. ReplayOf trae la familia de refresh que hay
// que revocar cuando el código ya se había usado.
type Redeemed struct {
	ReplayOf string
}

// Redeem canjea un código, con la fila bloqueada de principio a fin.
//
// Dentro: si ya se canjeó, es una repetición (y se devuelve la familia que
// salió de él para revocarla); si no, se quema **antes** de mirar el verifier,
// y `issue` decide. Si `issue` dice que el verifier no casa, la quema se
// queda: un código robado no admite probar verifiers. Si `issue` falla por
// otra cosa (la base), no se quema nada.
//
// El bloqueo es lo que hace que de dos canjes a la vez salga una sola sesión,
// y que el segundo vea ya la familia del primero y la revoque.
func (r *DesktopSignInRepository) Redeem(code string, now time.Time,
	issue func(*domain.DesktopSignInRequest) (refreshID string, err error)) (Redeemed, error) {
	var out Redeemed
	// burned: el código se quemó y hay que contestar que no vale, pero la
	// transacción tiene que confirmarse. Una bandera y no un error devuelto
	// desde dentro, porque eso desharía la quema (como en ClaimRefresh).
	burned := false
	err := r.db.Transaction(func(tx *gorm.DB) error {
		var req domain.DesktopSignInRequest
		e := tx.Clauses(clause.Locking{Strength: "UPDATE"}).
			Where("code_hash = ?", HashDesktopCode(code)).First(&req).Error
		if errors.Is(e, gorm.ErrRecordNotFound) {
			burned = true
			return nil
		}
		if e != nil {
			return e
		}
		if req.ExchangedAt != nil {
			out.ReplayOf = req.RefreshID
			burned = true
			return nil
		}
		if err := tx.Model(&req).Update("exchanged_at", now).Error; err != nil {
			return err
		}
		if req.CodeExpiresAt == nil || now.After(*req.CodeExpiresAt) {
			burned = true
			return nil
		}
		refreshID, err := issue(&req)
		if errors.Is(err, ErrDesktopCodeInvalid) {
			burned = true
			return nil
		}
		if err != nil {
			return err
		}
		return tx.Model(&req).Update("refresh_id", refreshID).Error
	})
	if err != nil {
		return out, err
	}
	if burned {
		return out, ErrDesktopCodeInvalid
	}
	return out, nil
}
