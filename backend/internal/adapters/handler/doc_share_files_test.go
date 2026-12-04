package handler

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"net/textproto"
	"strings"
	"sync"
	"testing"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/adapters/imageservice"
	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

var (
	pngBytes = []byte("\x89PNG\r\n\x1a\n-png-")
	pdfBytes = []byte("%PDF-1.7\n-pdf-")
)

type answerPart struct {
	name, contentType string
	data              []byte
}

func filesRequest(t *testing.T, files ...answerPart) *http.Request {
	t.Helper()
	var body bytes.Buffer
	w := multipart.NewWriter(&body)
	_ = w.WriteField("name", "Ana")
	for _, f := range files {
		h := textproto.MIMEHeader{}
		h.Set("Content-Disposition", `form-data; name="file"; filename="`+f.name+`"`)
		h.Set("Content-Type", f.contentType)
		part, err := w.CreatePart(h)
		if err != nil {
			t.Fatal(err)
		}
		part.Write(f.data)
	}
	w.Close()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/shared-docs/messages", &body)
	req.Header.Set("Content-Type", w.FormDataContentType())
	return req
}

// readFiles: el formulario leído y sus ficheros comprobados, como en
// PublicRespond después de CanAnswer.
func readFiles(h *docShareHandler, req *http.Request) ([]service.Uploader, int64, *httptest.ResponseRecorder) {
	rec := httptest.NewRecorder()
	if !h.readForm(rec, req) {
		return nil, 0, rec
	}
	ups, total, _ := h.formFiles(rec, req)
	return ups, total, rec
}

// recordingImageService: image-service de mentira. Apunta con qué nombre y tipo le
// llegó cada fichero, y contesta un tipo falso para ver que no se usa.
type recordingImageService struct {
	mu    sync.Mutex
	names []string
}

func (f *recordingImageService) start(t *testing.T) *imageservice.Client {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		file, header, err := r.FormFile("file")
		if err != nil {
			http.Error(w, "no file", http.StatusBadRequest)
			return
		}
		data, _ := io.ReadAll(file)
		f.mu.Lock()
		f.names = append(f.names, header.Filename)
		f.mu.Unlock()
		json.NewEncoder(w).Encode(map[string]any{
			"id": "docs/d/responses/" + header.Filename, "bytes": len(data), "content_type": "text/html",
		})
	}))
	t.Cleanup(srv.Close)
	return imageservice.New(srv.URL, "test", "key")
}

// Lo que no es de la lista se rechaza por sus bytes, se llame como se llame
// y diga el navegador lo que diga, y sin subir nada; más de ocho ficheros, un
// fichero de más de 30 MB o todos por encima de 50 MB, 413.
//
// Roturas que atrapa: fiarse del Content-Type o de la extensión; quitar el
// tope de ficheros, el de uno o el de todos juntos.
func TestOnlyCheckedFilesWithinTheCapsGetThrough(t *testing.T) {
	images := &recordingImageService{}
	h := &docShareHandler{limiter: newIngestLimiter(), images: images.start(t)}
	for what, data := range map[string][]byte{
		"html":       []byte("<!doctype html><script>alert(1)</script>"),
		"svg":        []byte(`<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>`),
		"zip":        []byte("PK\x03\x04-zip-"),
		"exe":        []byte("MZ\x90\x00-exe-"),
		"javascript": []byte("alert(document.cookie)"),
	} {
		_, _, rec := readFiles(h, filesRequest(t, answerPart{"ok.png", "image/png", pngBytes}, answerPart{"foto.png", "image/png", data}))
		if rec.Code != http.StatusUnsupportedMediaType || !strings.Contains(rec.Body.String(), "file-type") {
			t.Errorf("%s disguised as a png: %d %s", what, rec.Code, rec.Body)
		}
	}
	nine := make([]answerPart, domain.MaxAnswerFiles+1)
	for i := range nine {
		nine[i] = answerPart{"a.png", "image/png", pngBytes}
	}
	if _, _, rec := readFiles(h, filesRequest(t, nine...)); rec.Code != http.StatusRequestEntityTooLarge || !strings.Contains(rec.Body.String(), "too-many-files") {
		t.Errorf("nine files: %d %s", rec.Code, rec.Body)
	}
	big := append(append([]byte{}, pngBytes...), bytes.Repeat([]byte{0}, domain.MaxAnswerFileBytes)...)
	if _, _, rec := readFiles(h, filesRequest(t, answerPart{"big.png", "image/png", big})); rec.Code != http.StatusRequestEntityTooLarge {
		t.Errorf("a file over 30 MB: %d %s", rec.Code, rec.Body)
	}
	// El tope de todos juntos vive en dos sitios, y cada uno se prueba solo:
	// al leer, un cuerpo que pasa de 50 MB ni se termina de leer; y ya leídos,
	// unos ficheros que juntos pasan de 50 MB por menos de lo que deja el
	// lector (que da aire al resto del formulario) tampoco entran.
	half := append(append([]byte{}, pngBytes...), bytes.Repeat([]byte{0}, 26<<20)...)
	if h.readForm(httptest.NewRecorder(), filesRequest(t, answerPart{"a.png", "image/png", half}, answerPart{"b.png", "image/png", half})) {
		t.Errorf("a 52 MB form was read whole")
	}
	edge := append(append([]byte{}, pngBytes...), bytes.Repeat([]byte{0}, 25<<20+4<<10)...)
	if _, _, rec := readFiles(h, filesRequest(t, answerPart{"a.png", "image/png", edge}, answerPart{"b.png", "image/png", edge})); rec.Code != http.StatusRequestEntityTooLarge ||
		!strings.Contains(rec.Body.String(), "together") {
		t.Errorf("two files a few KB over 50 MB together: %d %s", rec.Code, rec.Body)
	}
	if _, _, rec := readFiles(h, filesRequest(t)); rec.Code != http.StatusBadRequest {
		t.Errorf("a form without files: %d %s", rec.Code, rec.Body)
	}
	if len(images.names) != 0 {
		t.Fatalf("refused files reached the store: %v", images.names)
	}
}

// Lo que pasa: un PDF que el navegador llama `.html` y manda como texto, y un
// PNG con una ruta por nombre. Al almacén van con una llave aleatoria y el
// tipo de sus bytes (la foto, ya en WebP: command-and-control-629); el nombre
// que se enseña sale limpio; y el tipo que diga image-service no se cree.
//
// Roturas que atrapa: subir con el nombre que llega; guardar el Content-Type
// del navegador o el de image-service; enseñar la ruta.
func TestAcceptedFilesAreStoredUnderARandomKeyWithTheirCheckedType(t *testing.T) {
	images := &recordingImageService{}
	h := &docShareHandler{limiter: newIngestLimiter(), images: images.start(t)}
	ups, total, rec := readFiles(h, filesRequest(t,
		answerPart{"informe.html", "text/html", pdfBytes},
		answerPart{"../../../etc/portada.png", "application/octet-stream", pngBytes}))
	if rec.Code != http.StatusOK || len(ups) != 2 || total != int64(len(pdfBytes)+len(pngBytes)) {
		t.Fatalf("two good files: %d %s (%d uploads, %d bytes)", rec.Code, rec.Body, len(ups), total)
	}
	var stored []*service.StoredFile
	for _, up := range ups {
		f, err := up("d")
		if err != nil {
			t.Fatal(err)
		}
		stored = append(stored, f)
	}
	if stored[0].FileName != "informe.pdf" || stored[0].ContentType != "application/pdf" ||
		stored[1].FileName != "portada.webp" || stored[1].ContentType != "image/webp" {
		t.Errorf("what is shown: %+v %+v", stored[0], stored[1])
	}
	for i, name := range images.names {
		if strings.Contains(name, "informe") || strings.Contains(name, "portada") || strings.Contains(name, "/") || len(name) < 36 {
			t.Errorf("file %d went to the store as %q", i, name)
		}
	}
}

type fakeFiles struct{ contentType string }

func (f fakeFiles) Get(context.Context, string) (*mediastore.Object, error) {
	return &mediastore.Object{Body: io.NopCloser(strings.NewReader("x")), ContentType: f.contentType, Size: 1}, nil
}

// Un fichero de fuera se sirve con el tipo que dijeron sus bytes al subir,
// no con el que tenga el almacén; como descarga, sin olfatear y en caja de
// arena. Una imagen y un PDF conservan su tipo.
//
// Rotura que atrapa: servir el tipo del almacén (que pudo poner quien subió).
func TestAnOutsideFileIsServedWithItsCheckedType(t *testing.T) {
	h := &docShareHandler{src: fakeFiles{contentType: "text/html"}}
	for _, ct := range []string{"image/png", "application/pdf"} {
		rec := httptest.NewRecorder()
		h.serveStored(rec, httptest.NewRequest(http.MethodGet, "/x", nil), "k", ct, "a.png", true)
		hd := rec.Header()
		if hd.Get("Content-Type") != ct || hd.Get("X-Content-Type-Options") != "nosniff" ||
			!strings.HasPrefix(hd.Get("Content-Disposition"), "attachment;") || !strings.Contains(hd.Get("Content-Security-Policy"), "sandbox") {
			t.Errorf("%s: %v", ct, hd)
		}
	}
}

// `{n}` es un número y nada más: «01», «-1» o «x» no abren el primero.
func TestTheFileIndexIsANumber(t *testing.T) {
	for raw, want := range map[string]int{"": 0, "0": 0, "3": 3, "01": -1, "-1": -1, "x": -1, "1e2": -1} {
		rctx := chi.NewRouteContext()
		if raw != "" {
			rctx.URLParams.Add("n", raw)
		}
		req := httptest.NewRequest(http.MethodGet, "/x", nil)
		req = req.WithContext(context.WithValue(req.Context(), chi.RouteCtxKey, rctx))
		if got := fileIndex(req); got != want {
			t.Errorf("%q: %d, want %d", raw, got, want)
		}
	}
}
