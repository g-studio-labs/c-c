// Package imageservice is a thin client for the image-service (upload-only).
// The backend proxies report screenshots so the secret API key and the storage
// bucket stay server-side — the web client/widget never touches image-service
// or S3. The returned `id` is the storage Key (canonical); build retrieval from
// it. Calcado del cliente de marvi (pkg/media).
package imageservice

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"mime/multipart"
	"net/http"
	"os"
	"strconv"
	"time"
)

type Client struct {
	baseURL  string
	certCN   string
	apiKey   string
	encoding Encoding
	http     *http.Client
}

// New builds a client. When apiKey is empty the client is disabled (Enabled()
// reports false and uploads return ErrDisabled). La calidad y el ancho salen
// del entorno; un valor malo ya paró el arranque (`main`), así que aquí sólo
// puede faltar, y entonces vale el de siempre.
func New(baseURL, certCN, apiKey string) *Client {
	enc, err := EncodingFromEnv(os.Getenv)
	if err != nil {
		enc = DefaultEncoding
	}
	return &Client{
		baseURL:  baseURL,
		certCN:   certCN,
		apiKey:   apiKey,
		encoding: enc,
		http:     &http.Client{Timeout: 60 * time.Second},
	}
}

// Encoding: cómo se recodifica una imagen (command-and-control-629).
type Encoding struct {
	Quality  int
	MaxWidth int
}

// DefaultEncoding: calidad 90 (la 85 de antes se notaba en las fotos que se
// mandan para revisar) y 2048 de ancho.
var DefaultEncoding = Encoding{Quality: 90, MaxWidth: 2048}

const (
	minMaxWidth = 64
	maxMaxWidth = 8192
)

// EncodingFromEnv lee IMAGE_QUALITY (1–100) e IMAGE_MAX_WIDTH (64–8192). Lo
// que no está vale el de por defecto; lo que está y no sirve es un error, para
// que el servidor no arranque comprimiendo con un valor que nadie pidió.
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

// Encoding: la que usa este cliente.
func (c *Client) Encoding() Encoding { return c.encoding }

// StatusError: image-service contestó, y dijo que no.
type StatusError struct {
	Code int
	Body string
}

func (e *StatusError) Error() string { return fmt.Sprintf("image-service %d: %s", e.Code, e.Body) }

// Refused: el servicio vio el fichero y no lo quiso (un 4xx: no lo pudo leer,
// no es de su lista). Lo contrario de no haber podido preguntarle.
func Refused(err error) bool {
	var se *StatusError
	return errors.As(err, &se) && se.Code >= 400 && se.Code < 500
}

func (c *Client) Enabled() bool { return c != nil && c.apiKey != "" }

var ErrDisabled = fmt.Errorf("image service not configured")

// Result is the upload response. Key (== id) is the canonical storage key that
// gets persisted as report_images.path.
type Result struct {
	Key             string `json:"id"`
	URL             string `json:"url"`
	Format          string `json:"format"`
	OriginalBytes   int64  `json:"original_bytes"`
	CompressedBytes int64  `json:"compressed_bytes"`
}

type uploadOptions struct {
	Folder   string `json:"folder,omitempty"`
	Format   string `json:"format,omitempty"`
	Quality  int    `json:"quality,omitempty"`
	MaxWidth int    `json:"max_width,omitempty"`
}

// UploadImage sends one image to POST /upload under folder, transcoded to webp.
func (c *Client) UploadImage(ctx context.Context, filename, contentType string, data []byte, folder string) (Result, error) {
	if !c.Enabled() {
		return Result{}, ErrDisabled
	}

	var body bytes.Buffer
	w := multipart.NewWriter(&body)

	part, err := w.CreateFormFile("file", filename)
	if err != nil {
		return Result{}, err
	}
	if _, err := part.Write(data); err != nil {
		return Result{}, err
	}

	opts, _ := json.Marshal(uploadOptions{Folder: folder, Format: "webp", Quality: c.encoding.Quality, MaxWidth: c.encoding.MaxWidth})
	if err := w.WriteField("options", string(opts)); err != nil {
		return Result{}, err
	}
	if err := w.Close(); err != nil {
		return Result{}, err
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.baseURL+"/upload", &body)
	if err != nil {
		return Result{}, err
	}
	req.Header.Set("Content-Type", w.FormDataContentType())
	req.Header.Set("X-Client-Cert-CN", c.certCN)
	req.Header.Set("X-API-Key", c.apiKey)

	resp, err := c.http.Do(req)
	if err != nil {
		return Result{}, err
	}
	defer resp.Body.Close()

	raw, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if resp.StatusCode != http.StatusOK {
		return Result{}, &StatusError{Code: resp.StatusCode, Body: string(raw)}
	}
	var out Result
	if err := json.Unmarshal(raw, &out); err != nil {
		return Result{}, fmt.Errorf("image-service: bad response: %w", err)
	}
	return out, nil
}

// FileResult is the /upload/file response: the byte stream is stored intact
// (no transcoding), so a signed PDF stays byte-identical.
type FileResult struct {
	Key         string `json:"id"`
	URL         string `json:"url"`
	Bytes       int64  `json:"bytes"`
	ContentType string `json:"content_type"`
	Format      string `json:"format"`
}

// UploadFile sends one file to POST /upload/file, stored as-is. image-service
// enforces its own allowlist (pdf/png/jpg/webp today) and returns 4xx for
// anything else — we surface that message rather than guessing here, so the
// rule lives in one place.
func (c *Client) UploadFile(ctx context.Context, filename, contentType string, data []byte, folder string) (FileResult, error) {
	if !c.Enabled() {
		return FileResult{}, ErrDisabled
	}

	var body bytes.Buffer
	w := multipart.NewWriter(&body)

	part, err := w.CreateFormFile("file", filename)
	if err != nil {
		return FileResult{}, err
	}
	if _, err := part.Write(data); err != nil {
		return FileResult{}, err
	}
	opts, _ := json.Marshal(uploadOptions{Folder: folder})
	if err := w.WriteField("options", string(opts)); err != nil {
		return FileResult{}, err
	}
	if err := w.Close(); err != nil {
		return FileResult{}, err
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.baseURL+"/upload/file", &body)
	if err != nil {
		return FileResult{}, err
	}
	req.Header.Set("Content-Type", w.FormDataContentType())
	req.Header.Set("X-Client-Cert-CN", c.certCN)
	req.Header.Set("X-API-Key", c.apiKey)

	resp, err := c.http.Do(req)
	if err != nil {
		return FileResult{}, err
	}
	defer resp.Body.Close()

	raw, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if resp.StatusCode != http.StatusOK {
		return FileResult{}, &StatusError{Code: resp.StatusCode, Body: string(raw)}
	}
	var out FileResult
	if err := json.Unmarshal(raw, &out); err != nil {
		return FileResult{}, fmt.Errorf("image-service: bad response: %w", err)
	}
	return out, nil
}
