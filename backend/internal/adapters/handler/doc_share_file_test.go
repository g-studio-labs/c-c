package handler

import (
	"bytes"
	"context"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/mediacore"
)

type recordingBin struct{ deleted []string }

func (b *recordingBin) Delete(_ context.Context, keys ...string) error {
	b.deleted = append(b.deleted, keys...)
	return nil
}

type blockingPutter struct {
	before func()
}

func (p *blockingPutter) Enabled() bool { return true }

func (p *blockingPutter) Put(_ context.Context, _, _ string, _ []byte) error {
	if p.before != nil {
		p.before()
	}
	return nil
}

func fileForm(t *testing.T, ctx context.Context) *http.Request {
	t.Helper()
	var body bytes.Buffer
	w := multipart.NewWriter(&body)
	part, err := w.CreateFormFile("file", "cotizacion.pdf")
	if err != nil {
		t.Fatal(err)
	}
	_, _ = part.Write([]byte("%PDF-1.7 made up"))
	_ = w.Close()
	r := httptest.NewRequest(http.MethodPost, "/", &body).WithContext(ctx)
	r.Header.Set("Content-Type", w.FormDataContentType())
	if err := r.ParseMultipartForm(1 << 20); err != nil {
		t.Fatal(err)
	}
	return r
}

func fakeMediaCore(t *testing.T) *mediacore.Client {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "image/webp")
		w.Header().Set("X-Media-Extension", "webp")
		_, _ = w.Write([]byte("webp"))
	}))
	t.Cleanup(srv.Close)
	return mediacore.New(srv.URL)
}

func TestARefusedAnswerDeletesItsFileFromTheStore(t *testing.T) {
	bin := &recordingBin{}
	putter := &blockingPutter{}
	h := &docShareHandler{media: fakeMediaCore(t), putter: putter, bin: bin}
	uploads, _, ok := h.formFiles(httptest.NewRecorder(), fileForm(t, context.Background()))
	if !ok {
		t.Fatal("the form was refused")
	}
	stored, err := uploads[0]("doc-1")
	if err != nil {
		t.Fatal(err)
	}
	if len(bin.deleted) != 0 {
		t.Fatalf("uploading deleted %v", bin.deleted)
	}
	if !strings.HasPrefix(stored.Path, "docs/doc-1/responses/") {
		t.Fatalf("unexpected key %q", stored.Path)
	}
	stored.Discard()
	if len(bin.deleted) != 1 || bin.deleted[0] != stored.Path {
		t.Fatalf("discarding deleted %v, want [%s]", bin.deleted, stored.Path)
	}
}

func TestCuttingTheConnectionMidUploadStillYieldsTheKey(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	putter := &blockingPutter{before: func() {
		cancel()
		time.Sleep(5 * time.Millisecond)
	}}
	bin := &recordingBin{}
	h := &docShareHandler{media: fakeMediaCore(t), putter: putter, bin: bin}
	uploads, _, ok := h.formFiles(httptest.NewRecorder(), fileForm(t, ctx))
	if !ok {
		t.Fatal("the form was refused")
	}
	stored, err := uploads[0]("doc-1")
	if err != nil {
		t.Fatalf("a cut connection lost the stored file: %v", err)
	}
	if !strings.HasPrefix(stored.Path, "docs/doc-1/responses/") {
		t.Fatalf("key %q", stored.Path)
	}
	stored.Discard()
	if len(bin.deleted) != 1 {
		t.Fatalf("deleted %v", bin.deleted)
	}
}
