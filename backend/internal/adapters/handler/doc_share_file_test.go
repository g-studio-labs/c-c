package handler

import (
	"bytes"
	"context"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/imageservice"
)

type recordingBin struct{ deleted []string }

func (b *recordingBin) Delete(_ context.Context, keys ...string) error {
	b.deleted = append(b.deleted, keys...)
	return nil
}

const storedKey = "docs/doc-1/responses/abc.pdf"

// fileForm: una petición de responder con fichero, ya leída como lo deja
// `readForm`.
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

func fakeImageService(t *testing.T, before func(r *http.Request)) *imageservice.Client {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if before != nil {
			before(r)
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"id":"` + storedKey + `","bytes":16,"content_type":"application/pdf"}`))
	}))
	t.Cleanup(srv.Close)
	return imageservice.New(srv.URL, "cn", "made-up-key")
}

// El fichero de una respuesta rechazada sale del almacén por su `Key`, no
// sólo de la cuenta del servicio.
//
// Rotura que atrapa: un `Discard` que no llama al almacén.
func TestARefusedAnswerDeletesItsFileFromTheStore(t *testing.T) {
	bin := &recordingBin{}
	h := &docShareHandler{images: fakeImageService(t, nil), bin: bin}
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
	stored.Discard()
	if len(bin.deleted) != 1 || bin.deleted[0] != storedKey {
		t.Fatalf("discarding deleted %v, want [%s]", bin.deleted, storedKey)
	}
}

// Quien sube corta la conexión cuando image-service ya guardó el fichero: la
// subida termina igual y trae la `Key`, que es lo que deja borrarlo.
//
// Rotura que atrapa: subir con el contexto de la petición.
func TestCuttingTheConnectionMidUploadStillYieldsTheKey(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	images := fakeImageService(t, func(r *http.Request) {
		cancel()
		// Que el cliente vea el corte antes de que llegue la respuesta: si
		// subiera con la petición, cierra y esto sale enseguida.
		select {
		case <-r.Context().Done():
		case <-time.After(200 * time.Millisecond):
		}
	})
	bin := &recordingBin{}
	h := &docShareHandler{images: images, bin: bin}
	uploads, _, ok := h.formFiles(httptest.NewRecorder(), fileForm(t, ctx))
	if !ok {
		t.Fatal("the form was refused")
	}
	stored, err := uploads[0]("doc-1")
	if err != nil {
		t.Fatalf("a cut connection lost the stored file: %v", err)
	}
	if stored.Path != storedKey {
		t.Fatalf("key %q", stored.Path)
	}
	stored.Discard()
	if len(bin.deleted) != 1 {
		t.Fatalf("deleted %v", bin.deleted)
	}
}
