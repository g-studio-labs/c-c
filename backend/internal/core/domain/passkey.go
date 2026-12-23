package domain

import (
	"encoding/json"
	"time"
)

// Passkey is one WebAuthn credential of a person. Only public material is kept.
type Passkey struct {
	ID           string `gorm:"type:varchar(36);primaryKey"`
	UserID       string `gorm:"type:varchar(36);index;not null"`
	CredentialID []byte `gorm:"type:bytea;uniqueIndex;not null"`
	PublicKey    []byte `gorm:"type:bytea;not null"`
	Name         string `gorm:"type:varchar(64);not null;default:''"`
	SignCount    int64  `gorm:"not null;default:0"`
	// Flags is the authenticator flags octet; the library refuses a sign-in whose
	// backup eligibility differs from the one stored.
	Flags      int16  `gorm:"not null;default:0"`
	Transports string `gorm:"type:varchar(64);not null;default:''"`
	AAGUID     []byte `gorm:"column:aaguid;type:bytea"`
	CreatedAt  time.Time
	LastUsedAt *time.Time
}

// What a ceremony was opened for: an answer to one kind never completes another.
const (
	PasskeyForSignIn   = "login"
	PasskeyForDesktop  = "desktop"
	PasskeyForRegister = "register"
	PasskeyForProof    = "proof"
)

// PasskeyCeremony holds a challenge between the two steps. It is deleted by the
// first answer that names it, good or bad.
type PasskeyCeremony struct {
	ID      string `gorm:"type:varchar(36);primaryKey"`
	Purpose string `gorm:"type:varchar(16);not null"`
	// UserID is empty while signing in: nobody has said who they are yet.
	UserID string `gorm:"type:varchar(36);not null;default:''"`
	// Binding ties a desktop approval to the request it was asked for.
	Binding   string    `gorm:"type:varchar(64);not null;default:''"`
	Session   []byte    `gorm:"type:bytea;not null"`
	ExpiresAt time.Time `gorm:"not null;index"`
}

const (
	PasskeyCeremonyTTL = 5 * time.Minute
	MaxPasskeys        = 20
)

type PasskeyInfo struct {
	ID         string     `json:"id"`
	Name       string     `json:"name"`
	CreatedAt  time.Time  `json:"createdAt"`
	LastUsedAt *time.Time `json:"lastUsedAt,omitempty"`
}

// PasskeyChallenge is the first step: the options go to navigator.credentials.
type PasskeyChallenge struct {
	CeremonyID string `json:"ceremonyId"`
	Options    any    `json:"options"`
}

// PasskeyAnswer is what the browser got back for a ceremony.
type PasskeyAnswer struct {
	CeremonyID string          `json:"ceremonyId"`
	Credential json.RawMessage `json:"credential"`
}

type PasskeyLoginRequest struct {
	PasskeyAnswer
	// Client and Device: see LoginRequest.
	Client string      `json:"client" validate:"omitempty,oneof=web desktop"`
	Device *DeviceInfo `json:"device,omitempty"`
}

// PasskeyProof is what adding or removing a passkey asks for on top of the
// session: the password, or an assertion from one of the person's passkeys.
type PasskeyProof struct {
	Password string `json:"password,omitempty"`
	PasskeyAnswer
}

type AddPasskeyRequest struct {
	PasskeyAnswer
	Name string `json:"name"`
}

type RenamePasskeyRequest struct {
	Name string `json:"name" validate:"notblank,max=64"`
}

type DesktopPasskeyApproveRequest struct {
	RequestID string `json:"requestId" validate:"required"`
	PasskeyAnswer
}
