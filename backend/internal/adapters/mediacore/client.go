// Package mediacore is an HTTP client for g-studio-labs/media-core v0.2.0.
package mediacore

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"
)

const (
	minMaxWidth = 64
	maxMaxWidth = 8192
)

// Encoding configures default image compression parameters.
type Encoding struct {
	Quality  int
	MaxWidth int
}

// DefaultEncoding targets visually lossless WebP output capped at 2048px width.
var DefaultEncoding = Encoding{Quality: 90, MaxWidth: 2048}

// EncodingFromEnv reads IMAGE_QUALITY (1-100) and IMAGE_MAX_WIDTH (64-8192).
func EncodingFromEnv(getenv func(string) string) (Encoding, error) {
	enc := DefaultEncoding
	read := func(name string, lo, hi int, into *int) error {
		raw := getenv(name)
		if raw == "" {
			return nil
		}
		n, err := strconv.Atoi(raw)
		if err != nil || n < lo || n > hi {
			return fmt.Errorf("%s must be a whole number from %d to %d, got %q", name, lo, hi, raw)
		}
		*into = n
		return nil
	}
	if err := read("IMAGE_QUALITY", 1, 100, &enc.Quality); err != nil {
		return Encoding{}, err
	}
	if err := read("IMAGE_MAX_WIDTH", minMaxWidth, maxMaxWidth, &enc.MaxWidth); err != nil {
		return Encoding{}, err
	}
	return enc, nil
}

// Client talks to media-core's internal HTTP API. An empty baseURL disables it.
type Client struct {
	baseURL  string
	encoding Encoding
	HTTP     *http.Client
}

// New builds a media-core client. An empty baseURL yields a disabled client.
func New(baseURL string) *Client {
	enc, err := EncodingFromEnv(os.Getenv)
	if err != nil {
		enc = DefaultEncoding
	}
	return &Client{
		baseURL:  strings.TrimRight(strings.TrimSpace(baseURL), "/"),
		encoding: enc,
		HTTP:     &http.Client{Timeout: 60 * time.Second},
	}
}

func (c *Client) Enabled() bool { return c != nil && c.baseURL != "" }

func (c *Client) Encoding() Encoding {
	if c == nil {
		return DefaultEncoding
	}
	return c.encoding
}

var ErrDisabled = errors.New("media-core not configured")

// StatusError captures a non-2xx JSON or HTTP error from media-core.
type StatusError struct {
	Status  int
	Message string
}

func (e *StatusError) Error() string {
	return fmt.Sprintf("media-core: %d: %s", e.Status, e.Message)
}

// Retryable reports whether the failure is transient (429 busy or 503 shutting down).
func (e *StatusError) Retryable() bool {
	return e.Status == http.StatusTooManyRequests || e.Status == http.StatusServiceUnavailable
}

// Refused reports whether media-core rejected the input itself (4xx except 429).
func Refused(err error) bool {
	var se *StatusError
	return errors.As(err, &se) && se.Status >= 400 && se.Status < 500 && se.Status != http.StatusTooManyRequests
}

type ImageOptions struct {
	Quality       int
	MaxWidth      int
	Format        string
	Profile       string
	RequireFormat bool
}

type ImageResult struct {
	Data            []byte
	MIME            string
	Extension       string
	OriginalBytes   int64
	CompressedBytes int64
	OriginalKept    bool
	Width           int
	Height          int
	Lossless        bool
}

type Health struct {
	Status  string `json:"status"`
	Version string `json:"version"`
	Image   bool   `json:"image"`
	PDF     bool   `json:"pdf"`
	Video   bool   `json:"video"`
	Audio   bool   `json:"audio"`
	HDR     bool   `json:"hdr"`
}

func (c *Client) Health(ctx context.Context) (*Health, error) {
	if !c.Enabled() {
		return nil, ErrDisabled
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, c.baseURL+"/healthz", nil)
	if err != nil {
		return nil, err
	}
	res, err := c.HTTP.Do(req)
	if err != nil {
		return nil, err
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		return nil, &StatusError{Status: res.StatusCode, Message: http.StatusText(res.StatusCode)}
	}
	var h Health
	if err := json.NewDecoder(res.Body).Decode(&h); err != nil {
		return nil, fmt.Errorf("media-core: bad healthz response: %w", err)
	}
	return &h, nil
}

// Image compresses an image via POST /v1/image.
func (c *Client) Image(ctx context.Context, file io.Reader, opts ImageOptions) (*ImageResult, error) {
	if !c.Enabled() {
		return nil, ErrDisabled
	}
	q := url.Values{}
	if opts.Quality != 0 {
		q.Set("quality", strconv.Itoa(opts.Quality))
	}
	if opts.MaxWidth != 0 {
		q.Set("max_width", strconv.Itoa(opts.MaxWidth))
	}
	if opts.Format != "" {
		q.Set("format", opts.Format)
	}
	if opts.Profile != "" {
		q.Set("profile", opts.Profile)
	}
	if opts.RequireFormat {
		q.Set("allow_original", "false")
	}

	u := c.baseURL + "/v1/image"
	if encoded := q.Encode(); encoded != "" {
		u += "?" + encoded
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, u, file)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/octet-stream")

	res, err := c.HTTP.Do(req)
	if err != nil {
		return nil, err
	}
	defer res.Body.Close()

	body, err := io.ReadAll(res.Body)
	if err != nil {
		return nil, err
	}
	if res.StatusCode/100 != 2 {
		var payload struct {
			Error string `json:"error"`
		}
		msg := http.StatusText(res.StatusCode)
		if json.Unmarshal(body, &payload) == nil && payload.Error != "" {
			msg = payload.Error
		}
		return nil, &StatusError{Status: res.StatusCode, Message: msg}
	}

	h := res.Header
	origBytes, _ := strconv.ParseInt(h.Get("X-Media-Original-Bytes"), 10, 64)
	width, _ := strconv.Atoi(h.Get("X-Media-Width"))
	height, _ := strconv.Atoi(h.Get("X-Media-Height"))
	return &ImageResult{
		Data:            body,
		MIME:            h.Get("Content-Type"),
		Extension:       h.Get("X-Media-Extension"),
		OriginalBytes:   origBytes,
		CompressedBytes: int64(len(body)),
		OriginalKept:    h.Get("X-Media-Original-Kept") == "true",
		Width:           width,
		Height:          height,
		Lossless:        h.Get("X-Media-Lossless") == "true",
	}, nil
}
