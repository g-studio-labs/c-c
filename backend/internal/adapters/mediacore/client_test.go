package mediacore

import (
	"bytes"
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestImageSendsExactV02QueryAndReadsMediaHeaders(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || r.URL.Path != "/v1/image" {
			t.Fatalf("unexpected method/path %s %s", r.Method, r.URL.Path)
		}
		if got := r.Header.Get("Content-Type"); got != "application/octet-stream" {
			t.Fatalf("Content-Type = %q, want application/octet-stream", got)
		}
		q := r.URL.Query()
		if q.Get("quality") != "85" || q.Get("max_width") != "2048" || q.Get("format") != "webp" || q.Get("profile") != "max" || q.Get("allow_original") != "false" {
			t.Fatalf("unexpected query params: %v", q)
		}
		body, err := io.ReadAll(r.Body)
		if err != nil || string(body) != "raw-png" {
			t.Fatalf("body = %q, err = %v", body, err)
		}
		w.Header().Set("Content-Type", "image/webp")
		w.Header().Set("X-Media-Extension", "webp")
		w.Header().Set("X-Media-Original-Bytes", "512")
		w.Header().Set("X-Media-Compressed-Bytes", "10")
		w.Header().Set("X-Media-Original-Kept", "false")
		w.Header().Set("X-Media-Width", "1280")
		w.Header().Set("X-Media-Height", "720")
		w.Header().Set("X-Media-Lossless", "true")
		_, _ = w.Write([]byte("webp-bytes"))
	}))
	defer srv.Close()

	client := New(srv.URL)
	if !client.Enabled() {
		t.Fatal("client should be enabled when URL is set")
	}
	res, err := client.Image(context.Background(), bytes.NewReader([]byte("raw-png")), ImageOptions{
		Quality:       85,
		MaxWidth:      2048,
		Format:        "webp",
		Profile:       "max",
		RequireFormat: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if string(res.Data) != "webp-bytes" || res.MIME != "image/webp" || res.Extension != "webp" ||
		res.OriginalBytes != 512 || res.CompressedBytes != 10 || res.OriginalKept ||
		res.Width != 1280 || res.Height != 720 || !res.Lossless {
		t.Fatalf("unexpected result: %+v", res)
	}
}

func TestImageErrorsDistinguishRefusedAndRetryable(t *testing.T) {
	for _, tc := range []struct {
		status    int
		body      string
		retryable bool
		refused   bool
		wantMsg   string
	}{
		{http.StatusBadRequest, `{"error":"corrupt image"}`, false, true, "corrupt image"},
		{http.StatusUnprocessableEntity, `{"error":"unsupported"}`, false, true, "unsupported"},
		{http.StatusTooManyRequests, `{"error":"busy: retry later"}`, true, false, "busy: retry later"},
		{http.StatusServiceUnavailable, `{"error":"shutting down"}`, true, false, "shutting down"},
		{http.StatusInternalServerError, `not-json`, false, false, "Internal Server Error"},
	} {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			w.WriteHeader(tc.status)
			_, _ = w.Write([]byte(tc.body))
		}))
		_, err := New(srv.URL).Image(context.Background(), bytes.NewReader([]byte("x")), ImageOptions{})
		srv.Close()

		var se *StatusError
		if !errors.As(err, &se) {
			t.Fatalf("status %d: expected StatusError, got %v", tc.status, err)
		}
		if se.Status != tc.status || se.Message != tc.wantMsg || se.Retryable() != tc.retryable || Refused(err) != tc.refused {
			t.Fatalf("status %d: got %+v (retryable=%v refused=%v)", tc.status, se, se.Retryable(), Refused(err))
		}
	}
}

func TestDisabledClientRefusesRequests(t *testing.T) {
	var nilClient *Client
	if nilClient.Enabled() {
		t.Fatal("nil client must be disabled")
	}
	c := New("")
	if c.Enabled() {
		t.Fatal("empty URL client must be disabled")
	}
	if _, err := c.Image(context.Background(), bytes.NewReader([]byte("x")), ImageOptions{}); !errors.Is(err, ErrDisabled) {
		t.Fatalf("got %v, want ErrDisabled", err)
	}
	if _, err := c.Health(context.Background()); !errors.Is(err, ErrDisabled) {
		t.Fatalf("got %v, want ErrDisabled", err)
	}
}

func TestHealthParsesJSON(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet || r.URL.Path != "/healthz" {
			t.Fatalf("unexpected request %s %s", r.Method, r.URL.Path)
		}
		_, _ = w.Write([]byte(`{"status":"ok","version":"0.2.0","image":true,"pdf":false,"video":false,"audio":false,"hdr":false}`))
	}))
	defer srv.Close()

	h, err := New(srv.URL).Health(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if h.Status != "ok" || h.Version != "0.2.0" || !h.Image || h.PDF {
		t.Fatalf("unexpected health: %+v", h)
	}
}

func TestEncodingFromEnv(t *testing.T) {
	env := func(kv map[string]string) func(string) string {
		return func(k string) string { return kv[k] }
	}
	if enc, err := EncodingFromEnv(env(nil)); err != nil || enc != (Encoding{Quality: 90, MaxWidth: 2048}) {
		t.Fatalf("defaults: %+v %v", enc, err)
	}
	if enc, err := EncodingFromEnv(env(map[string]string{"IMAGE_QUALITY": "85", "IMAGE_MAX_WIDTH": "1200"})); err != nil || enc != (Encoding{Quality: 85, MaxWidth: 1200}) {
		t.Fatalf("custom: %+v %v", enc, err)
	}
	for _, bad := range []map[string]string{
		{"IMAGE_QUALITY": "0"}, {"IMAGE_QUALITY": "101"}, {"IMAGE_QUALITY": "high"},
		{"IMAGE_MAX_WIDTH": "63"}, {"IMAGE_MAX_WIDTH": "8193"}, {"IMAGE_MAX_WIDTH": "2048px"},
	} {
		if _, err := EncodingFromEnv(env(bad)); err == nil {
			t.Errorf("%v should have failed", bad)
		}
	}
}
