package handler

import (
	"bytes"
	"context"
	"crypto/sha256"
	"go/ast"
	"go/parser"
	"go/token"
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

type compressedReq struct {
	query string
	data  []byte
}

type storedPut struct {
	key         string
	contentType string
	data        []byte
}

type mediaCoreDouble struct {
	mu          sync.Mutex
	requests    []compressedReq
	imageStatus int
}

func (d *mediaCoreDouble) start(t *testing.T) *mediacore.Client {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		data, _ := io.ReadAll(r.Body)
		d.mu.Lock()
		d.requests = append(d.requests, compressedReq{query: r.URL.RawQuery, data: data})
		d.mu.Unlock()
		if d.imageStatus != 0 {
			w.WriteHeader(d.imageStatus)
			_, _ = w.Write([]byte(`{"error":"cannot decode"}`))
			return
		}
		w.Header().Set("Content-Type", "image/webp")
		w.Header().Set("X-Media-Extension", "webp")
		_, _ = w.Write(data[:max(1, len(data)/3)])
	}))
	t.Cleanup(srv.Close)
	return mediacore.New(srv.URL)
}

type fakeAttachmentStore struct {
	mu   sync.Mutex
	puts []storedPut
}

func (s *fakeAttachmentStore) Enabled() bool { return s != nil }

func (s *fakeAttachmentStore) Put(_ context.Context, key, contentType string, data []byte) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.puts = append(s.puts, storedPut{key: key, contentType: contentType, data: append([]byte(nil), data...)})
	return nil
}

func (s *fakeAttachmentStore) only(t *testing.T) storedPut {
	t.Helper()
	if len(s.puts) != 1 {
		t.Fatalf("store got %d puts, want 1", len(s.puts))
	}
	return s.puts[0]
}

func testdata(t *testing.T, name string) []byte {
	t.Helper()
	data, err := os.ReadFile(filepath.Join("..", "imageservice", "testdata", name))
	if err != nil {
		t.Fatal(err)
	}
	return data
}

var pngPhoto = []byte("\x89PNG\r\n\x1a\n-made-up-png-")

func TestAPhotoIsStoredAsASmallerWebP(t *testing.T) {
	mc := &mediaCoreDouble{}
	st := &fakeAttachmentStore{}
	res, err := storeAttachment(context.Background(), mc.start(t), st, attachmentUpload{Name: "portada final.PNG", Data: pngPhoto, Folder: "tasks/t"})
	if err != nil {
		t.Fatal(err)
	}
	if len(mc.requests) != 1 || !bytes.Equal(mc.requests[0].data, pngPhoto) ||
		!strings.Contains(mc.requests[0].query, "quality=90") || !strings.Contains(mc.requests[0].query, "format=webp") {
		t.Fatalf("media-core requests: %+v", mc.requests)
	}
	put := st.only(t)
	if !strings.HasPrefix(put.key, "tasks/t/") || !strings.HasSuffix(put.key, ".webp") {
		t.Fatalf("unexpected key %q", put.key)
	}
	if !res.Compressed || res.ContentType != domain.ImageWebP || res.FileName != "portada final.webp" || res.Key != put.key ||
		res.Bytes != int64(len(put.data)) {
		t.Fatalf("stored %+v", res)
	}
}

func TestWhenMediaCoreKeepsOriginalFormatItsMimeAndExtensionArePreserved(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "image/jpeg")
		w.Header().Set("X-Media-Extension", "jpg")
		w.Header().Set("X-Media-Original-Kept", "true")
		_, _ = w.Write([]byte("\xff\xd8\xff-stripped-jpg"))
	}))
	defer srv.Close()

	st := &fakeAttachmentStore{}
	res, err := storeAttachment(context.Background(), mediacore.New(srv.URL), st, attachmentUpload{
		Name: "photo.png", Data: pngPhoto, Folder: "tasks/t",
	})
	if err != nil {
		t.Fatal(err)
	}
	put := st.only(t)
	if !strings.HasSuffix(put.key, ".jpg") || put.contentType != domain.ImageJPEG {
		t.Fatalf("unexpected put: %+v", put)
	}
	if res.ContentType != domain.ImageJPEG || res.FileName != "photo.jpg" || res.Key != put.key {
		t.Fatalf("unexpected storedAttachment: %+v", res)
	}
}

func TestWhenMediaCoreIsDisabledOrNilTheOriginalIsStored(t *testing.T) {
	for _, mc := range []ImageCompressor{nil, mediacore.New("")} {
		st := &fakeAttachmentStore{}
		res, err := storeAttachment(context.Background(), mc, st, attachmentUpload{
			Name: "IMG.JPG", Data: testdata(t, "rot6.jpg"), Folder: "tasks/t",
		})
		if err != nil {
			t.Fatal(err)
		}
		put := st.only(t)
		if res.Compressed || res.ContentType != domain.ImagePNG || res.FileName != "IMG.png" ||
			domain.SniffImage(put.data) != domain.ImagePNG || !strings.HasSuffix(put.key, ".png") {
			t.Fatalf("unexpected fallback result: %+v (put=%q)", res, put.key)
		}
	}
}

func TestDocumentsGIFAndSVGAreStoredByteForByte(t *testing.T) {
	gif := append([]byte("GIF89a"), bytes.Repeat([]byte{1}, 40)...)
	for name, data := range map[string][]byte{
		"firmado.pdf": []byte("%PDF-1.7\n%signed\n" + strings.Repeat("x", 200)),
		"tabla.xlsx":  []byte("PK\x03\x04-xlsx-"),
		"datos.csv":   []byte("a,b\n1,2\n"),
		"gato.gif":    gif,
		"logo.svg":    []byte(`<svg xmlns="http://www.w3.org/2000/svg"/>`),
	} {
		mc := &mediaCoreDouble{}
		st := &fakeAttachmentStore{}
		res, err := storeAttachment(context.Background(), mc.start(t), st, attachmentUpload{Name: name, Data: data, Folder: "docs/d"})
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if len(mc.requests) != 0 {
			t.Fatalf("%s should not go to media-core", name)
		}
		put := st.only(t)
		if sha256.Sum256(put.data) != sha256.Sum256(data) || !strings.HasPrefix(put.key, "docs/d/") {
			t.Errorf("%s put mismatch: %q", name, put.key)
		}
		if res.Compressed || res.FileName != name || res.Bytes != int64(len(data)) {
			t.Errorf("%s stored as %+v", name, res)
		}
	}
}

func TestARawHEICIsStoredAsAFileWithoutDecoding(t *testing.T) {
	for _, name := range []string{"tiny.heic", "sequence.heic", "large.heic"} {
		data := testdata(t, name)
		if domain.SniffImage(data) != domain.ImageHEIC {
			t.Fatalf("%s is not sniffed as heic: the test would prove nothing", name)
		}
		mc := &mediaCoreDouble{}
		st := &fakeAttachmentStore{}
		res, err := storeAttachment(context.Background(), mc.start(t), st, attachmentUpload{Name: "IMG_0042.HEIC", Data: data, Folder: "dm/x"})
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if len(mc.requests) != 0 {
			t.Fatalf("%s should not go to media-core", name)
		}
		put := st.only(t)
		if sha256.Sum256(put.data) != sha256.Sum256(data) {
			t.Errorf("%s bytes altered", name)
		}
		if res.Compressed || res.ContentType != domain.ImageHEIC || res.FileName != "IMG_0042.HEIC" || res.Bytes != int64(len(data)) {
			t.Errorf("%s stored as %+v", name, res)
		}
	}
}

func TestWhenCompressingFailsTheOriginalIsKept(t *testing.T) {
	mc := &mediaCoreDouble{imageStatus: http.StatusServiceUnavailable}
	st := &fakeAttachmentStore{}
	res, err := storeAttachment(context.Background(), mc.start(t), st, attachmentUpload{Name: "foto.png", Data: pngPhoto, Folder: "notes/n"})
	if err != nil {
		t.Fatal(err)
	}
	put := st.only(t)
	if !bytes.Equal(put.data, pngPhoto) {
		t.Fatalf("put %+v", put)
	}
	if res.Compressed || res.ContentType != domain.ImagePNG || res.FileName != "foto.png" {
		t.Fatalf("stored %+v", res)
	}

	mc = &mediaCoreDouble{imageStatus: http.StatusInternalServerError}
	st = &fakeAttachmentStore{}
	res, err = storeAttachment(context.Background(), mc.start(t), st, attachmentUpload{Name: "IMG.JPG", Data: testdata(t, "rot6.jpg"), Folder: "f"})
	put = st.only(t)
	if err != nil || res.ContentType != domain.ImagePNG || res.FileName != "IMG.png" || domain.SniffImage(put.data) != domain.ImagePNG {
		t.Fatalf("a turned jpeg kept as %+v (%v)", res, err)
	}
}

func TestAPublicPhotoThatCannotBeReadIsRefused(t *testing.T) {
	polyglot := append(append([]byte{}, pngPhoto...), "<html><script>alert(1)</script>"...)
	mc := &mediaCoreDouble{imageStatus: http.StatusUnprocessableEntity}
	st := &fakeAttachmentStore{}
	if _, err := storeAttachment(context.Background(), mc.start(t), st, attachmentUpload{Name: "a.png", Data: polyglot, Folder: "f", Untrusted: true}); err == nil {
		t.Fatal("a public photo media-core refused was stored")
	}
	if len(st.puts) != 0 {
		t.Fatalf("it still reached the store: %+v", st.puts)
	}
	mc = &mediaCoreDouble{imageStatus: http.StatusUnprocessableEntity}
	st = &fakeAttachmentStore{}
	if _, err := storeAttachment(context.Background(), mc.start(t), st, attachmentUpload{Name: "a.png", Data: polyglot, Folder: "f"}); err != nil {
		t.Fatalf("inside cac the original is kept: %v", err)
	}
	mc = &mediaCoreDouble{imageStatus: http.StatusBadGateway}
	st = &fakeAttachmentStore{}
	if _, err := storeAttachment(context.Background(), mc.start(t), st, attachmentUpload{Name: "a.png", Data: pngPhoto, Folder: "f", Untrusted: true}); err != nil {
		t.Fatalf("a public photo was lost because media-core was down: %v", err)
	}
}

func TestEveryUploadPointStoresThroughStoreAttachment(t *testing.T) {
	points := map[string]bool{
		"task_attachment.go taskHandler.UploadAttachment": false,
		"doc.go docHandler.UploadAttachment":              false,
		"dm.go taskHandler.UploadDMAttachment":            false,
		"chat.go taskHandler.UploadChatAttachment":        false,
		"note.go noteHandler.UploadAttachment":            false,
		"post.go PostHandler.Upload":                      false,
		"doc_share.go docShareHandler.storeUpload":        false,
	}
	files, _ := filepath.Glob("*.go")
	fset := token.NewFileSet()
	for _, file := range files {
		if strings.HasSuffix(file, "_test.go") || file == "attachment_store.go" {
			continue
		}
		f, err := parser.ParseFile(fset, file, nil, 0)
		if err != nil {
			t.Fatal(err)
		}
		for _, decl := range f.Decls {
			fn, ok := decl.(*ast.FuncDecl)
			if !ok {
				continue
			}
			name := fn.Name.Name
			if fn.Recv != nil && len(fn.Recv.List) == 1 {
				recv := fn.Recv.List[0].Type
				if star, ok := recv.(*ast.StarExpr); ok {
					recv = star.X
				}
				if id, ok := recv.(*ast.Ident); ok {
					name = id.Name + "." + name
				}
			}
			ast.Inspect(fn, func(n ast.Node) bool {
				call, ok := n.(*ast.CallExpr)
				if !ok {
					return true
				}
				switch fun := call.Fun.(type) {
				case *ast.SelectorExpr:
					if fun.Sel.Name == "Put" || fun.Sel.Name == "Image" {
						if sel, ok := fun.X.(*ast.SelectorExpr); ok && (sel.Sel.Name == "media" || sel.Sel.Name == "store" || sel.Sel.Name == "putter") {
							t.Errorf("%s %s calls %s directly", file, name, fun.Sel.Name)
						}
					}
				case *ast.Ident:
					if fun.Name == "storeAttachment" {
						if _, ok := points[file+" "+name]; ok {
							points[file+" "+name] = true
						}
					}
				}
				return true
			})
		}
	}
	for point, ok := range points {
		if !ok {
			t.Errorf("%s does not store through storeAttachment", point)
		}
	}
}

func TestAPublicLinkTakesARawHEICAsAFile(t *testing.T) {
	mc := &mediaCoreDouble{}
	st := &fakeAttachmentStore{}
	h := &docShareHandler{limiter: newIngestLimiter(), media: mc.start(t), putter: st}
	pdf := []byte("%PDF-1.7 made up")
	heic := testdata(t, "sequence.heic")
	ups, _, rec := readFiles(h, filesRequest(t,
		answerPart{"IMG_0042.HEIC", "application/octet-stream", heic},
		answerPart{"cotizacion.pdf", "application/pdf", pdf},
	))
	if len(ups) != 2 {
		t.Fatalf("refused: %d %s", rec.Code, rec.Body)
	}
	photo, err := ups[0]("doc-1")
	if err != nil {
		t.Fatal(err)
	}
	if photo.ContentType != domain.ImageHEIC || photo.FileName != "IMG_0042.heic" || photo.Bytes != int64(len(heic)) {
		t.Fatalf("the photo was stored as %q %q", photo.ContentType, photo.FileName)
	}
	if len(mc.requests) != 0 || !bytes.Equal(st.puts[0].data, heic) {
		t.Fatalf("heic put mismatch: reqs=%d", len(mc.requests))
	}
	doc, err := ups[1]("doc-1")
	if err != nil {
		t.Fatal(err)
	}
	if doc.ContentType != "application/pdf" || doc.FileName != "cotizacion.pdf" || !bytes.Equal(st.puts[1].data, pdf) {
		t.Fatalf("the pdf was stored as %q %q", doc.ContentType, doc.FileName)
	}
}
