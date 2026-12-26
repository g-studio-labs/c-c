package domain

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"strings"
	"time"
)

// «Source-checked» (command-and-control-779): the sources were searched, the
// answer is not there, and another session checked it. It is computed, never
// stored as a mark: a new comment on the thread, a changed page or a changed
// text takes it away. It does not change who decides.

type RequestSource struct {
	// Kind: thread, hub, cerebro or cac.
	Kind  string `json:"kind"`
	Name  string `json:"name"`
	URL   string `json:"url,omitempty"`
	Date  string `json:"date,omitempty"`
	Found string `json:"found,omitempty"`
}

const maxRequestSources = 20

const (
	SourcesPass = "PASA"
	SourcesFail = "FALLA"
)

type SourceCheck struct {
	Verdict string    `json:"verdict"`
	What    string    `json:"what"`
	Session string    `json:"session"`
	ByID    string    `json:"byId,omitempty"`
	At      time.Time `json:"at"`
	// TextHash: of the text, destination and sources that were read.
	TextHash string `json:"textHash"`
	// Change: what arrived afterwards, kept so that a later comment on the
	// thread (ours, when publishing) cannot hide it.
	Change *RequestChange `json:"change,omitempty"`
}

const (
	SealPending = "pending" // sources given, nobody has checked them
	SealChecked = "checked"
	SealFailed  = "failed"
	SealStale   = "stale" // checked, and something changed since
)

type RequestSeal struct {
	State   string          `json:"state"`
	Sources []RequestSource `json:"sources,omitempty"`
	Check   *SourceCheck    `json:"check,omitempty"`
	Change  *RequestChange  `json:"change,omitempty"`
}

// RequestChange: what arrived after the check.
type RequestChange struct {
	// Kind: comment or page.
	Kind    string    `json:"kind"`
	Who     string    `json:"who,omitempty"`
	Title   string    `json:"title,omitempty"`
	URL     string    `json:"url,omitempty"`
	Excerpt string    `json:"excerpt,omitempty"`
	At      time.Time `json:"at"`
}

type SourceCheckRequest struct {
	Verdict string `json:"verdict" validate:"required"`
	What    string `json:"what" validate:"required,max=2000"`
	Session string `json:"session" validate:"required,max=80"`
}

var (
	ErrSourcesMissing = errors.New("request-sources-missing")
	ErrSourceInvalid  = errors.New("request-source-invalid")
	ErrSourceCheckOwn = errors.New("source-check-own")
	ErrSealStale      = errors.New("source-check-stale")
)

func NormalizeSources(in []RequestSource) ([]RequestSource, error) {
	if len(in) > maxRequestSources {
		return nil, ErrSourceInvalid
	}
	t := strings.TrimSpace
	out := []RequestSource{}
	for _, x := range in {
		x = RequestSource{Kind: strings.ToLower(t(x.Kind)), Name: t(x.Name), URL: t(x.URL), Date: t(x.Date), Found: t(x.Found)}
		switch x.Kind {
		case "thread", "hub", "cerebro", "cac":
		default:
			return nil, ErrSourceInvalid
		}
		if x.Name == "" {
			return nil, ErrSourceInvalid
		}
		if x.URL != "" {
			clean, err := ValidatePublishedURL(x.URL)
			if err != nil {
				return nil, ErrSourceInvalid
			}
			x.URL = clean
		}
		out = append(out, x)
	}
	return out, nil
}

// SealHash is what a check is valid for.
func SealHash(kind RequestKind, b RequestBody, sources []RequestSource) string {
	raw, _ := json.Marshal([]any{kind, b.Draft, b.Destination, b.DestinationURL, b.Question, b.Options, b.What, b.From, sources})
	sum := sha256.Sum256(raw)
	return hex.EncodeToString(sum[:])
}

// AsksAClient: a message that leaves towards a client and asks something.
func AsksAClient(kind RequestKind, b RequestBody, surface string) bool {
	if kind != RequestApproveMessage || !strings.ContainsAny(b.Draft, "?\u00bf") {
		return false
	}
	return IsOutward(surface) || SafeBasecampURL(b.DestinationURL) != ""
}
