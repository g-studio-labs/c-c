package domain

import (
	"crypto/sha256"
	"encoding/base64"
	"strings"
	"time"
	"unicode"
)

// Entrar en la app nativa con el navegador (command-and-control-632).
//
// Los campos de la nativa los pinta GPUI y 1Password no los ve; en la web sí.
// La app abre la página de autorizar con un pedido, la persona escribe allí su
// usuario y su contraseña (que 1Password rellena), y la sesión vuelve a la app
// por `http://127.0.0.1:<puerto>/callback` con un código de un solo uso, que
// sólo canjea quien tiene el `code_verifier` (PKCE, RFC 7636 con S256).
//
// Sólo se guardan hashes del id del pedido y del código, como en AccountLink:
// quien lea la base no puede aprobar un pedido vivo ni canjear un código.

const (
	// DesktopSignInTTL: lo que tiene la persona para aprobar en el navegador.
	DesktopSignInTTL = 10 * time.Minute
	// DesktopCodeTTL: lo que tiene la app para canjear el código. La vuelta es
	// inmediata; un código que sobrevive minutos sólo le sirve a quien lo robó.
	DesktopCodeTTL = 60 * time.Second
	// PKCEMethodS256: el único método. `plain` deja el verifier en el
	// navegador, que es justo lo que PKCE quiere evitar.
	PKCEMethodS256 = "S256"
)

// DesktopSignInRequest: un pedido de entrar desde la app nativa.
//
// Puerto, `state`, challenge y equipo se fijan al empezar y no se aceptan de
// nuevo al aprobar: la redirección se arma con lo guardado, así que no hay
// forma de mandar el código a otro sitio.
type DesktopSignInRequest struct {
	ID             string    `gorm:"primaryKey;type:varchar(36)"`
	RequestHash    []byte    `gorm:"type:bytea;uniqueIndex;not null"`
	CodeChallenge  string    `gorm:"type:varchar(64);not null"`
	State          string    `gorm:"type:varchar(64);not null"`
	Port           int       `gorm:"not null"`
	DeviceName     string    `gorm:"type:varchar(64)"`
	DeviceOS       string    `gorm:"type:varchar(16)"`
	AppVersion     string    `gorm:"type:varchar(32)"`
	RequestIP      string    `gorm:"type:varchar(64)"`
	ExpiresAt      time.Time `gorm:"index;not null"`
	ApprovedAt     *time.Time
	ApprovedUserID string `gorm:"type:varchar(36)"`
	// CodeHash: nulo hasta aprobar. Único, porque el canje busca por él.
	CodeHash      []byte `gorm:"type:bytea;uniqueIndex"`
	CodeExpiresAt *time.Time
	ExchangedAt   *time.Time
	// RefreshID: la familia de refresh de la sesión que salió del código. Si
	// el código se vuelve a presentar, alguien más lo tiene: se revoca.
	RefreshID string `gorm:"type:varchar(36)"`
	CreatedAt time.Time
}

// StartDesktopSignInRequest: lo que manda la app al empezar.
type StartDesktopSignInRequest struct {
	CodeChallenge       string `json:"codeChallenge"       validate:"required,len=43"`
	CodeChallengeMethod string `json:"codeChallengeMethod"`
	State               string `json:"state"               validate:"required,min=16,max=64"`
	Port                int    `json:"port"                validate:"min=1024,max=65535"`
	DeviceName          string `json:"deviceName"          validate:"max=512"`
	DeviceOS            string `json:"deviceOs"            validate:"required,oneof=linux macos windows"`
	AppVersion          string `json:"appVersion"          validate:"max=256"`
}

type StartDesktopSignInResponse struct {
	RequestID    string    `json:"requestId"`
	AuthorizeURL string    `json:"authorizeUrl"`
	ExpiresAt    time.Time `json:"expiresAt"`
}

type DesktopSignInRequestRef struct {
	RequestID string `json:"requestId" validate:"required,max=200"`
}

const (
	DesktopSignInPending  = "pending"
	DesktopSignInApproved = "approved"
	DesktopSignInExpired  = "expired"
)

// DesktopSignInInfo: lo que la página enseña antes de pedir la contraseña,
// para que la persona sepa a qué equipo le está dando acceso.
type DesktopSignInInfo struct {
	DeviceName string    `json:"deviceName"`
	DeviceOS   string    `json:"deviceOs"`
	AppVersion string    `json:"appVersion"`
	CreatedAt  time.Time `json:"createdAt"`
	ExpiresAt  time.Time `json:"expiresAt"`
	Status     string    `json:"status"`
}

// ApproveDesktopSignInRequest: sin puerto ni redirección, a propósito.
type ApproveDesktopSignInRequest struct {
	RequestID string `json:"requestId" validate:"required,max=200"`
	Username  string `json:"username"  validate:"required,max=255"`
	Password  string `json:"password"  validate:"required,max=200"`
}

type ApproveDesktopSignInResponse struct {
	Redirect string `json:"redirect"`
}

type ExchangeDesktopCodeRequest struct {
	Code         string `json:"code"         validate:"required,max=200"`
	CodeVerifier string `json:"codeVerifier" validate:"required,max=200"`
}

// PKCEChallengeS256: BASE64URL(SHA256(verifier)), sin relleno (RFC 7636 §4.2).
func PKCEChallengeS256(verifier string) string {
	sum := sha256.Sum256([]byte(verifier))
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

// ValidPKCEVerifier: de 43 a 128 caracteres de `[A-Za-z0-9-._~]` (RFC 7636 §4.1).
func ValidPKCEVerifier(v string) bool {
	if len(v) < 43 || len(v) > 128 {
		return false
	}
	for _, c := range v {
		switch {
		case c >= 'A' && c <= 'Z', c >= 'a' && c <= 'z', c >= '0' && c <= '9',
			c == '-', c == '.', c == '_', c == '~':
		default:
			return false
		}
	}
	return true
}

// CleanDeviceText: lo que dice la app de sí misma lo enseña la web como texto,
// pero un salto de línea o un carácter de control en el nombre del equipo
// podría disfrazar el aviso. Fuera los de control, y como mucho `max` runas.
func CleanDeviceText(s string, max int) string {
	s = strings.Map(func(r rune) rune {
		// Cf: los de formato, como U+202E, que da la vuelta al texto.
		if unicode.IsControl(r) || unicode.Is(unicode.Cf, r) || r == unicode.ReplacementChar {
			return -1
		}
		return r
	}, s)
	s = strings.TrimSpace(s)
	if r := []rune(s); len(r) > max {
		s = strings.TrimSpace(string(r[:max]))
	}
	return s
}
