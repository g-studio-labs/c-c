package domain

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"strconv"
	"strings"
	"time"
)

// A notice from the knowledge base (the cerebro) that something changed. It
// carries no content: tenant, cursors, counts per kind and the ids of specs
// that were approved. The detail is read from the knowledge base by cursor.
//
// Contract: the signature is HMAC-SHA256(secret, "<timestamp>.<raw body>") in
// X-Cerebro-Signature as `sha256=<hex>`, the timestamp (unix seconds) in
// X-Cerebro-Timestamp. The path carries the id of a space source, which is not
// a secret.

const (
	CerebroSignatureHeader = "X-Cerebro-Signature"
	CerebroTimestampHeader = "X-Cerebro-Timestamp"
	// CerebroNoticeMaxBody: a notice is a few hundred bytes.
	CerebroNoticeMaxBody = 16 * 1024
	// CerebroReplayWindow: how far the sender's clock may be from ours, either way.
	CerebroReplayWindow = 5 * time.Minute
	// CerebroPrevSecretGrace: how long the secret before a rotation still works
	// when no notice has been signed with the new one yet.
	CerebroPrevSecretGrace = 24 * time.Hour
	CerebroSecretMinLen    = 32
	CerebroSecretMaxLen    = 256
	CerebroSpecsMax        = 100
)

var (
	ErrCerebroSignature = errors.New("cerebro-bad-signature")
	ErrCerebroStale     = errors.New("cerebro-stale-timestamp")
	ErrCerebroNoSource  = errors.New("cerebro-unknown-source")
	ErrCerebroBody      = errors.New("cerebro-invalid-notice")
	ErrCerebroSecret    = errors.New("cerebro-secret-length")
)

// CerebroSpecRef: a spec that became approved. Id and version, never text.
type CerebroSpecRef struct {
	ID      string `json:"id"`
	Version int    `json:"version"`
}

// CerebroNotice is the body of a notice.
type CerebroNotice struct {
	V             int              `json:"v"`
	Tenant        string           `json:"tenant"`
	FromCursor    int64            `json:"fromCursor"`
	ToCursor      int64            `json:"toCursor"`
	Counts        map[string]int   `json:"counts"`
	SpecsApproved []CerebroSpecRef `json:"specsApproved"`
	SentAt        time.Time        `json:"sentAt"`
}

// CerebroChangeKinds: the kinds of change that are counted.
var CerebroChangeKinds = map[string]bool{"document": true, "proposal": true, "retraction": true}

// Validate says whether the notice is well formed for a source whose ref is `tenant`.
func (n CerebroNotice) Validate(tenant string) error {
	if n.V != 1 || n.Tenant == "" || n.Tenant != tenant {
		return ErrCerebroBody
	}
	if n.FromCursor < 1 || n.ToCursor < n.FromCursor {
		return ErrCerebroBody
	}
	if len(n.SpecsApproved) > CerebroSpecsMax {
		return ErrCerebroBody
	}
	for kind, c := range n.Counts {
		if !CerebroChangeKinds[kind] || c < 0 {
			return ErrCerebroBody
		}
	}
	for _, s := range n.SpecsApproved {
		if s.ID == "" || len(s.ID) > 100 || s.Version < 1 {
			return ErrCerebroBody
		}
	}
	return nil
}

// SignCerebroNotice: the value of X-Cerebro-Signature.
func SignCerebroNotice(secret, timestamp string, body []byte) string {
	mac := hmac.New(sha256.New, []byte(secret))
	mac.Write([]byte(timestamp))
	mac.Write([]byte{'.'})
	mac.Write(body)
	return "sha256=" + hex.EncodeToString(mac.Sum(nil))
}

// CheckCerebroTimestamp: the sender's clock must be within the replay window.
func CheckCerebroTimestamp(raw string, now time.Time) error {
	secs, err := strconv.ParseInt(strings.TrimSpace(raw), 10, 64)
	if err != nil {
		return ErrCerebroStale
	}
	d := now.Sub(time.Unix(secs, 0))
	if d < 0 {
		d = -d
	}
	if d > CerebroReplayWindow {
		return ErrCerebroStale
	}
	return nil
}

// VerifyCerebroSignature compares in constant time.
func VerifyCerebroSignature(secret, timestamp string, body []byte, got string) bool {
	want := SignCerebroNotice(secret, timestamp, body)
	return hmac.Equal([]byte(want), []byte(strings.TrimSpace(got)))
}

// CerebroHook holds the sealed secret of a cerebro source.
type CerebroHook struct {
	SourceID   string `gorm:"type:varchar(36);primaryKey"`
	Secret     []byte `gorm:"not null"`
	PrevSecret []byte
	PrevUntil  *time.Time
	UpdatedAt  time.Time
}

func (CerebroHook) TableName() string { return "cerebro_hooks" }

// CerebroSecretRequest sets or rotates the secret of a source.
type CerebroSecretRequest struct {
	Secret string `json:"secret"`
}
