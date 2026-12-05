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

// FindByCode: el pedido de un código, sin bloquear nada. El canje lo lee antes
// de quemarlo para preparar la sesión fuera del bloqueo; lo que mira de él
// (usuario, challenge, caducidad) no cambia después de aprobar.
func (r *DesktopSignInRepository) FindByCode(code string) (*domain.DesktopSignInRequest, error) {
	var req domain.DesktopSignInRequest
	err := r.db.Where("code_hash = ?", HashDesktopCode(code)).First(&req).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrDesktopCodeInvalid
	}
	if err != nil {
		return nil, err
	}
	return &req, nil
}

// Redeem canjea un código: lo quema y, si trae `session`, apunta su refresh,
// todo en una transacción corta por **una sola conexión**. La sesión llega ya
// preparada (tokens generados, organizaciones leídas) y el verifier y la
// caducidad ya mirados: con la fila bloqueada no se pide nada más al pool. Si
// se pidiera, N canjes a la vez del mismo código ocuparían N conexiones
// esperando el bloqueo, y quien lo tiene no encontraría una libre: con el pool
// lleno se cuelga toda la API (la revisión lo midió con 25 canjes y un pool de
// 20).
//
// Sin `session` (el verifier no casa, caducó) el código se quema igual: uno
// robado no admite probar verifiers.
//
// Apuntar el refresh en la misma transacción que `refresh_id` es lo que hace
// que una repetición nunca llegue antes que la sesión que tiene que revocar:
// su UPDATE espera a que esto confirme.
//
// Devuelve ReplayOf cuando el código ya se había canjeado: la familia que hay
// que revocar.
func (r *DesktopSignInRepository) Redeem(code string, now time.Time, session *domain.TokenPair, userID string) (Redeemed, error) {
	var out Redeemed
	refreshID := ""
	if session != nil {
		refreshID = session.RefreshID
	}
	burned := false
	err := r.db.Transaction(func(tx *gorm.DB) error {
		res := tx.Exec(`UPDATE desktop_sign_in_requests SET exchanged_at = ?, refresh_id = ?
			WHERE code_hash = ? AND exchanged_at IS NULL`, now, refreshID, HashDesktopCode(code))
		if res.Error != nil {
			return res.Error
		}
		burned = res.RowsAffected == 1
		if !burned || session == nil {
			return nil
		}
		return saveRefreshIn(tx, userID, "", session)
	})
	if err != nil {
		return out, err
	}
	if burned && session != nil {
		return out, nil
	}
	if !burned {
		// Ya se había canjeado. Se lee después de que el UPDATE esperara al
		// bloqueo: el refresh_id del primero ya está confirmado, y su sesión
		// apuntada.
		var prev domain.DesktopSignInRequest
		if e := r.db.Where("code_hash = ?", HashDesktopCode(code)).First(&prev).Error; e == nil {
			out.ReplayOf = prev.RefreshID
		} else if !errors.Is(e, gorm.ErrRecordNotFound) {
			return out, e
		}
	}
	return out, ErrDesktopCodeInvalid
}

// Redeemed: lo que deja un canje. ReplayOf trae la familia de refresh que hay
// que revocar cuando el código ya se había usado.
type Redeemed struct {
	ReplayOf string
}
