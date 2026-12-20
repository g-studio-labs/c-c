// Package embedder talks to the embedding service (embedder/ at the repo
// root). The contract is fixed in the plan of command-and-control-687:
//
//	POST /embed   {"kind":"query"|"passage","texts":[…≤16]}
//	  200 {"model":"…","dims":1024,"embeddings":[[…], …]}
//	GET  /healthz {"ok":true,"model":"…","dims":1024}
//
// The service handles any model prefixes itself, so a model change does not
// touch this side. Texts are never logged: they are as sensitive as the docs.
package embedder

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// MaxTexts is the most texts one /embed call accepts.
const MaxTexts = 16

// ErrDims: the service answered vectors of another width. It counts as the
// service being down: they cannot go into the column.
var ErrDims = errors.New("embedder: unexpected vector width")

type Client struct {
	base string
	http *http.Client
}

// New returns nil when url is empty: no service, lexical search only.
func New(url string) *Client {
	url = strings.TrimRight(strings.TrimSpace(url), "/")
	if url == "" {
		return nil
	}
	return &Client{base: url, http: &http.Client{Timeout: 30 * time.Second}}
}

// FromEnv reads EMBEDDER_URL.
func FromEnv() *Client { return New(os.Getenv("EMBEDDER_URL")) }

type embedRequest struct {
	Kind  string   `json:"kind"`
	Texts []string `json:"texts"`
}

type embedResponse struct {
	Model      string      `json:"model"`
	Dims       int         `json:"dims"`
	Embeddings [][]float32 `json:"embeddings"`
}

// Embed returns one vector per text and the model that made them.
func (c *Client) Embed(ctx context.Context, kind string, texts []string) (string, [][]float32, error) {
	if len(texts) == 0 {
		return "", nil, nil
	}
	if len(texts) > MaxTexts {
		return "", nil, fmt.Errorf("embedder: %d texts, at most %d", len(texts), MaxTexts)
	}
	body, err := json.Marshal(embedRequest{Kind: kind, Texts: texts})
	if err != nil {
		return "", nil, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.base+"/embed", bytes.NewReader(body))
	if err != nil {
		return "", nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	var out embedResponse
	if err := c.do(req, &out); err != nil {
		return "", nil, err
	}
	if out.Dims != domain.EmbeddingDims {
		return "", nil, fmt.Errorf("%w: dims %d", ErrDims, out.Dims)
	}
	if len(out.Embeddings) != len(texts) {
		return "", nil, fmt.Errorf("embedder: %d vectors for %d texts", len(out.Embeddings), len(texts))
	}
	for _, v := range out.Embeddings {
		if len(v) != domain.EmbeddingDims {
			return "", nil, fmt.Errorf("%w: a vector of %d", ErrDims, len(v))
		}
	}
	if out.Model == "" {
		return "", nil, errors.New("embedder: answer without a model")
	}
	return out.Model, out.Embeddings, nil
}

type healthResponse struct {
	OK    bool   `json:"ok"`
	Model string `json:"model"`
	Dims  int    `json:"dims"`
}

// Model asks /healthz which model the service runs.
func (c *Client) Model(ctx context.Context) (string, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, c.base+"/healthz", nil)
	if err != nil {
		return "", err
	}
	var out healthResponse
	if err := c.do(req, &out); err != nil {
		return "", err
	}
	if out.Dims != domain.EmbeddingDims {
		return "", fmt.Errorf("%w: dims %d", ErrDims, out.Dims)
	}
	if !out.OK || out.Model == "" {
		return "", errors.New("embedder: not healthy")
	}
	return out.Model, nil
}

func (c *Client) do(req *http.Request, out any) error {
	res, err := c.http.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		io.Copy(io.Discard, io.LimitReader(res.Body, 64<<10))
		return fmt.Errorf("embedder: %s %s: status %d", req.Method, req.URL.Path, res.StatusCode)
	}
	return json.NewDecoder(io.LimitReader(res.Body, 8<<20)).Decode(out)
}
