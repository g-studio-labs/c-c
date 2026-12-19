package service

import (
	"bytes"
	"context"
	"errors"
	"image/png"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"

	"github.com/guz-studio/cac/backend/internal/adapters/mediacore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

type putRecord struct {
	key         string
	contentType string
	data        []byte
}

type fakeObjectStore struct {
	mu      sync.Mutex
	enabled bool
	err     error
	puts    []putRecord
}

func (f *fakeObjectStore) Enabled() bool { return f != nil && f.enabled }

func (f *fakeObjectStore) Put(_ context.Context, key, contentType string, data []byte) error {
	if f.err != nil {
		return f.err
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	f.puts = append(f.puts, putRecord{key: key, contentType: contentType, data: append([]byte(nil), data...)})
	return nil
}

func TestReportServiceUploadImagesCompressesViaMediaCoreAndUploadsToS3(t *testing.T) {
	var gotPath, gotFormat, gotQuality, gotMaxWidth string
	var gotBody []byte
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotPath = r.URL.Path
		gotFormat = r.URL.Query().Get("format")
		gotQuality = r.URL.Query().Get("quality")
		gotMaxWidth = r.URL.Query().Get("max_width")
		gotBody, _ = io.ReadAll(r.Body)
		w.Header().Set("Content-Type", "image/webp")
		w.Header().Set("X-Media-Extension", "webp")
		_, _ = w.Write([]byte("compressed-webp"))
	}))
	defer srv.Close()

	t.Setenv("IMAGE_QUALITY", "85")
	t.Setenv("IMAGE_MAX_WIDTH", "2048")

	store := &fakeObjectStore{enabled: true}
	svc := NewReportService(nil, nil, nil, mediacore.New(srv.URL), store, nil)
	if !svc.imagesReady() {
		t.Fatal("imagesReady must be true when store is enabled")
	}

	folder := "org/acme/project/portal/rep-123"
	commentID := "cmt-1"
	persisted, err := svc.uploadImages(context.Background(), "rep-123", &commentID, []domain.IngestImage{
		{FileName: "shot.png", ContentType: "image/png", Data: []byte("\x89PNG\r\n\x1a\n-raw")},
		{FileName: "export.csv", ContentType: "text/csv", Data: []byte("a,b\n1,2\n")},
	}, folder)
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if gotPath != "/v1/image" || gotFormat != "webp" || gotQuality != "85" || gotMaxWidth != "2048" {
		t.Fatalf("media-core request: path=%q format=%q quality=%q max_width=%q", gotPath, gotFormat, gotQuality, gotMaxWidth)
	}
	if string(gotBody) != "\x89PNG\r\n\x1a\n-raw" {
		t.Fatalf("media-core received %q", gotBody)
	}
	if len(persisted) != 2 || len(store.puts) != 2 {
		t.Fatalf("persisted=%d puts=%d", len(persisted), len(store.puts))
	}

	imgRow := persisted[0]
	if !strings.HasPrefix(imgRow.Path, folder+"/") || !strings.HasSuffix(imgRow.Path, ".webp") {
		t.Fatalf("unexpected S3 key format for image: %q", imgRow.Path)
	}
	if imgRow.ContentType != "image/webp" || imgRow.Bytes != int64(len("compressed-webp")) || imgRow.CommentID == nil || *imgRow.CommentID != commentID {
		t.Fatalf("unexpected image row: %+v", imgRow)
	}
	if string(store.puts[0].data) != "compressed-webp" || store.puts[0].contentType != "image/webp" || store.puts[0].key != imgRow.Path {
		t.Fatalf("unexpected S3 put for image: %+v", store.puts[0])
	}

	docRow := persisted[1]
	if !strings.HasPrefix(docRow.Path, folder+"/") || !strings.HasSuffix(docRow.Path, ".csv") {
		t.Fatalf("unexpected S3 key format for document: %q", docRow.Path)
	}
	if docRow.ContentType != "text/csv" || docRow.Bytes != int64(len("a,b\n1,2\n")) {
		t.Fatalf("unexpected document row: %+v", docRow)
	}
	if !bytes.Equal(store.puts[1].data, []byte("a,b\n1,2\n")) {
		t.Fatalf("document bytes altered: %q", store.puts[1].data)
	}
}

func TestReportServiceUploadImagesPreparesSidewaysJPEG(t *testing.T) {
	rot6, err := os.ReadFile(filepath.Join("..", "..", "adapters", "imageservice", "testdata", "rot6.jpg"))
	if err != nil {
		t.Fatal(err)
	}
	var gotBody []byte
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotBody, _ = io.ReadAll(r.Body)
		w.Header().Set("Content-Type", "image/webp")
		w.Header().Set("X-Media-Extension", "webp")
		_, _ = w.Write([]byte("webp"))
	}))
	defer srv.Close()

	store := &fakeObjectStore{enabled: true}
	svc := NewReportService(nil, nil, nil, mediacore.New(srv.URL), store, nil)
	persisted, err := svc.uploadImages(context.Background(), "rep-rot", nil, []domain.IngestImage{
		{FileName: "photo.jpg", ContentType: "image/jpeg", Data: rot6},
	}, "org/acme/project/portal/rep-rot")
	if err != nil || len(persisted) != 1 {
		t.Fatalf("persisted=%d err=%v", len(persisted), err)
	}
	if domain.SniffImage(gotBody) != domain.ImagePNG {
		t.Fatalf("expected upright PNG sent to media-core, got %q", domain.SniffImage(gotBody))
	}
	img, err := png.Decode(bytes.NewReader(gotBody))
	if err != nil || img.Bounds().Dx() != 32 || img.Bounds().Dy() != 64 {
		t.Fatalf("expected upright 32x64 PNG, got %v (err=%v)", img, err)
	}
}

func TestReportServiceUploadImagesFallsBackWhenMediaCoreDisabledOrUnavailableAndRejectsRefused(t *testing.T) {
	rot6, err := os.ReadFile(filepath.Join("..", "..", "adapters", "imageservice", "testdata", "rot6.jpg"))
	if err != nil {
		t.Fatal(err)
	}

	if NewReportService(nil, nil, nil, nil, nil, nil).imagesReady() {
		t.Fatal("nil store must not report ready")
	}
	if NewReportService(nil, nil, nil, nil, &fakeObjectStore{enabled: false}, nil).imagesReady() {
		t.Fatal("disabled store must not report ready")
	}
	if !NewReportService(nil, nil, nil, nil, &fakeObjectStore{enabled: true}, nil).imagesReady() {
		t.Fatal("enabled store must report ready even when media-core is nil")
	}

	// Disabled/nil media-core falls back directly to S3 with upright PNG for rotated JPEG.
	store := &fakeObjectStore{enabled: true}
	svc := NewReportService(nil, nil, nil, nil, store, nil)
	persisted, lastErr := svc.uploadImages(context.Background(), "rep-1", nil, []domain.IngestImage{
		{FileName: "rot6.jpg", ContentType: "image/jpeg", Data: rot6},
	}, "org/o/project/p/rep-1")
	if lastErr != nil || len(persisted) != 1 || len(store.puts) != 1 {
		t.Fatalf("expected fallback S3 put: persisted=%d err=%v puts=%d", len(persisted), lastErr, len(store.puts))
	}
	if persisted[0].ContentType != domain.ImagePNG || !strings.HasSuffix(persisted[0].Path, ".png") || domain.SniffImage(store.puts[0].data) != domain.ImagePNG {
		t.Fatalf("unexpected fallback upload: row=%+v put_ct=%q", persisted[0], store.puts[0].contentType)
	}

	// Transient 503 from media-core falls back to direct S3 upload.
	srv503 := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusServiceUnavailable)
		_, _ = w.Write([]byte(`{"error":"shutting down"}`))
	}))
	defer srv503.Close()

	store = &fakeObjectStore{enabled: true}
	svc = NewReportService(nil, nil, nil, mediacore.New(srv503.URL), store, nil)
	persisted, lastErr = svc.uploadImages(context.Background(), "rep-1", nil, []domain.IngestImage{
		{FileName: "shot.png", ContentType: "image/png", Data: []byte("\x89PNG\r\n\x1a\n-raw")},
	}, "org/o/project/p/rep-1")
	if lastErr != nil || len(persisted) != 1 || len(store.puts) != 1 {
		t.Fatalf("503 should fall back to S3: persisted=%d err=%v puts=%d", len(persisted), lastErr, len(store.puts))
	}
	if !strings.HasSuffix(persisted[0].Path, ".png") || persisted[0].ContentType != domain.ImagePNG {
		t.Fatalf("unexpected 503 fallback row: %+v", persisted[0])
	}

	// 422 Refused from media-core must reject instead of storing a potentially invalid/polyglot image.
	srv422 := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusUnprocessableEntity)
		_, _ = w.Write([]byte(`{"error":"corrupt image"}`))
	}))
	defer srv422.Close()

	store = &fakeObjectStore{enabled: true}
	svc = NewReportService(nil, nil, nil, mediacore.New(srv422.URL), store, nil)
	persisted, lastErr = svc.uploadImages(context.Background(), "rep-1", nil, []domain.IngestImage{
		{FileName: "bad.png", ContentType: "image/png", Data: []byte("\x89PNG\r\n\x1a\n-bad")},
	}, "org/o/project/p/rep-1")
	if len(persisted) != 0 || !mediacore.Refused(lastErr) || len(store.puts) != 0 {
		t.Fatalf("422 must refuse without storing: persisted=%d err=%v puts=%d", len(persisted), lastErr, len(store.puts))
	}

	// S3 Put failure returns lastErr and persists nothing.
	okSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "image/webp")
		w.Header().Set("X-Media-Extension", "webp")
		_, _ = w.Write([]byte("ok"))
	}))
	defer okSrv.Close()

	failStore := &fakeObjectStore{enabled: true, err: errors.New("s3 down")}
	svc = NewReportService(nil, nil, nil, mediacore.New(okSrv.URL), failStore, nil)
	persisted, lastErr = svc.uploadImages(context.Background(), "rep-1", nil, []domain.IngestImage{
		{FileName: "shot.png", ContentType: "image/png", Data: []byte("png")},
	}, "org/o/project/p/rep-1")
	if len(persisted) != 0 || lastErr == nil {
		t.Fatalf("expected S3 error: persisted=%d err=%v", len(persisted), lastErr)
	}
}
