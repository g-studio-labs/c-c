package embedder

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"testing"
)

func vectors(n, dims int) [][]float32 {
	out := make([][]float32, n)
	for i := range out {
		out[i] = make([]float32, dims)
		out[i][0] = 1
	}
	return out
}

func fakeService(t *testing.T, dims int, got *embedRequest) *httptest.Server {
	t.Helper()
	return fakeServiceSaying(t, dims, dims, got)
}

// fakeServiceSaying answers `said` in the dims field and vectors of `width`.
func fakeServiceSaying(t *testing.T, said, width int, got *embedRequest) *httptest.Server {
	t.Helper()
	dims := said
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/healthz":
			json.NewEncoder(w).Encode(map[string]any{"ok": true, "model": "fake@1", "dims": dims})
		case "/embed":
			if r.Method != http.MethodPost {
				http.Error(w, "method", http.StatusMethodNotAllowed)
				return
			}
			var req embedRequest
			if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
				http.Error(w, "bad", http.StatusBadRequest)
				return
			}
			*got = req
			json.NewEncoder(w).Encode(map[string]any{"model": "fake@1", "dims": dims, "embeddings": vectors(len(req.Texts), width)})
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(srv.Close)
	return srv
}

// The request follows the contract of 687 (kind + texts, no prefixes added
// here), and the model comes from the answer.
//
// Breakages caught: sending the prefix from this side; renaming kind/texts;
// taking the model from anywhere but the answer.
func TestEmbedFollowsTheContract(t *testing.T) {
	var got embedRequest
	c := New(fakeService(t, 384, &got).URL + "/")
	model, vecs, err := c.Embed(context.Background(), "passage", []string{"uno", "dos"})
	if err != nil {
		t.Fatal(err)
	}
	if model != "fake@1" || len(vecs) != 2 || len(vecs[0]) != 384 {
		t.Fatalf("model %q, %d vectors", model, len(vecs))
	}
	if got.Kind != "passage" || len(got.Texts) != 2 || got.Texts[0] != "uno" {
		t.Fatalf("request %+v", got)
	}
	if m, err := c.Model(context.Background()); err != nil || m != "fake@1" {
		t.Fatalf("Model() = %q, %v", m, err)
	}
}

// A service answering another width is down for us: those vectors do not fit
// the halfvec(384) column, and another model needs another table.
//
// Breakage caught: not checking dims (the 1024 vectors are returned).
func TestEmbedderDimsMismatchIsAnOutage(t *testing.T) {
	var got embedRequest
	c := New(fakeService(t, 1024, &got).URL)
	if _, vecs, err := c.Embed(context.Background(), "query", []string{"x"}); !errors.Is(err, ErrDims) || vecs != nil {
		t.Fatalf("Embed with dims 1024: %v, %d vectors", err, len(vecs))
	}
	if _, err := c.Model(context.Background()); !errors.Is(err, ErrDims) {
		t.Fatalf("Model with dims 1024: %v", err)
	}
}

// The dims field and the vectors themselves are checked apart: an answer that
// says one width and carries another is not trusted either way.
//
// Breakages caught: dropping the dims-field check, or the per-vector one.
func TestEmbedderThatContradictsItselfIsAnOutage(t *testing.T) {
	for _, c := range []struct{ said, width int }{{1024, 384}, {384, 1024}} {
		var got embedRequest
		cl := New(fakeServiceSaying(t, c.said, c.width, &got).URL)
		if _, _, err := cl.Embed(context.Background(), "query", []string{"x"}); !errors.Is(err, ErrDims) {
			t.Errorf("dims %d with vectors of %d: %v", c.said, c.width, err)
		}
	}
}

func TestNoURLNoClient(t *testing.T) {
	if New("  ") != nil {
		t.Fatal("a client without a URL")
	}
}

func TestTooManyTextsAreRefusedBeforeCalling(t *testing.T) {
	var got embedRequest
	c := New(fakeService(t, 384, &got).URL)
	if _, _, err := c.Embed(context.Background(), "passage", make([]string, MaxTexts+1)); err == nil {
		t.Fatal("17 texts accepted")
	}
	if got.Kind != "" {
		t.Fatal("the service was called")
	}
}
