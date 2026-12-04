package handler

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/json"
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

	"github.com/guz-studio/cac/backend/internal/adapters/imageservice"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// sentFile: lo que le llegó a image-service.
type sentFile struct {
	endpoint string // "/upload" (recodifica) o "/upload/file" (tal cual)
	name     string
	data     []byte
	options  string
}

// imageServiceDouble: image-service de mentira. Apunta cada fichero y contesta
// como el de verdad; `/upload` puede fallar con `imageStatus`. El tipo que
// contesta es falso a propósito: nunca debe acabar guardado.
type imageServiceDouble struct {
	mu          sync.Mutex
	sent        []sentFile
	imageStatus int
}

func (d *imageServiceDouble) start(t *testing.T) *imageservice.Client {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		file, header, err := r.FormFile("file")
		if err != nil {
			http.Error(w, "no file", http.StatusBadRequest)
			return
		}
		data, _ := io.ReadAll(file)
		d.mu.Lock()
		d.sent = append(d.sent, sentFile{endpoint: r.URL.Path, name: header.Filename, data: data, options: r.FormValue("options")})
		d.mu.Unlock()
		if r.URL.Path == "/upload" {
			if d.imageStatus != 0 {
				http.Error(w, "cannot decode", d.imageStatus)
				return
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"id": "k.webp", "format": "text/html", "original_bytes": len(data), "compressed_bytes": len(data) / 3})
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"id": "k-intact", "bytes": len(data), "content_type": "text/html"})
	}))
	t.Cleanup(srv.Close)
	return imageservice.New(srv.URL, "cn", "key")
}

func (d *imageServiceDouble) only(t *testing.T) sentFile {
	t.Helper()
	if len(d.sent) != 1 {
		t.Fatalf("image-service got %d files, want 1", len(d.sent))
	}
	return d.sent[0]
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

// Una foto va a recodificar, con la calidad del servidor, y se guarda en WebP
// con el tamaño que contestó image-service y el nombre de quien la subió.
//
// Roturas que atrapa: guardar la foto tal cual; quedarse con el tamaño o el
// tipo de antes; perder el nombre.
func TestAPhotoIsStoredAsASmallerWebP(t *testing.T) {
	d := &imageServiceDouble{}
	res, err := storeAttachment(context.Background(), d.start(t), attachmentUpload{Name: "portada final.PNG", Data: pngPhoto, Folder: "tasks/t"})
	if err != nil {
		t.Fatal(err)
	}
	sent := d.only(t)
	if sent.endpoint != "/upload" || !bytes.Equal(sent.data, pngPhoto) || !strings.Contains(sent.options, `"quality":90`) || !strings.Contains(sent.options, `"format":"webp"`) {
		t.Fatalf("sent %+v", sent)
	}
	if !res.Compressed || res.ContentType != domain.ImageWebP || res.FileName != "portada final.webp" || res.Key != "k.webp" ||
		res.Bytes != int64(len(pngPhoto)/3) {
		t.Fatalf("stored %+v", res)
	}
}

// Un PDF, un Excel y un CSV se guardan byte a byte: un PDF firmado queda
// idéntico. Igual un GIF (puede ser animado) y un SVG.
//
// Rotura que atrapa: mandar a recodificar algo que no es una foto.
func TestDocumentsGIFAndSVGAreStoredByteForByte(t *testing.T) {
	gif := append([]byte("GIF89a"), bytes.Repeat([]byte{1}, 40)...)
	for name, data := range map[string][]byte{
		"firmado.pdf": []byte("%PDF-1.7\n%signed\n" + strings.Repeat("x", 200)),
		"tabla.xlsx":  []byte("PK\x03\x04-xlsx-"),
		"datos.csv":   []byte("a,b\n1,2\n"),
		"gato.gif":    gif,
		"logo.svg":    []byte(`<svg xmlns="http://www.w3.org/2000/svg"/>`),
	} {
		d := &imageServiceDouble{}
		res, err := storeAttachment(context.Background(), d.start(t), attachmentUpload{Name: name, Data: data, Folder: "docs/d"})
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		sent := d.only(t)
		if sent.endpoint != "/upload/file" || sha256.Sum256(sent.data) != sha256.Sum256(data) || sent.name != name {
			t.Errorf("%s went to %s as %q", name, sent.endpoint, sent.name)
		}
		if res.Compressed || res.FileName != name || res.Bytes != int64(len(data)) {
			t.Errorf("%s stored as %+v", name, res)
		}
	}
}

// Un HEIC que llega crudo (el MCP, un cliente viejo) se guarda como fichero,
// igual que un PDF: byte a byte, con su nombre y su tipo, sin decodificarlo y
// sin pasar por image-service para recodificar (decisión adc0b687). También
// una secuencia y uno de 7000×7000, los que tumbaban al decodificador.
//
// Roturas que atrapa: volver a decodificar HEIC en el servidor (la secuencia
// y la grande dejarían de guardarse tal cual); mandarlo a recodificar;
// cambiarle el nombre o el tipo.
func TestARawHEICIsStoredAsAFileWithoutDecoding(t *testing.T) {
	for _, name := range []string{"tiny.heic", "sequence.heic", "large.heic"} {
		data := testdata(t, name)
		if domain.SniffImage(data) != domain.ImageHEIC {
			t.Fatalf("%s is not sniffed as heic: the test would prove nothing", name)
		}
		d := &imageServiceDouble{}
		res, err := storeAttachment(context.Background(), d.start(t), attachmentUpload{Name: "IMG_0042.HEIC", Data: data, Folder: "dm/x"})
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		sent := d.only(t)
		if sent.endpoint != "/upload/file" || sha256.Sum256(sent.data) != sha256.Sum256(data) || sent.name != "IMG_0042.HEIC" {
			t.Errorf("%s went to %s as %q", name, sent.endpoint, sent.name)
		}
		if res.Compressed || res.ContentType != domain.ImageHEIC || res.FileName != "IMG_0042.HEIC" || res.Bytes != int64(len(data)) {
			t.Errorf("%s stored as %+v", name, res)
		}
	}
}

// Si image-service no puede recodificar, la subida no se pierde: se guarda el
// original, como antes. Una JPEG tumbada, ya enderezada en PNG.
//
// Rotura que atrapa: devolver el error en vez de guardar.
func TestWhenCompressingFailsTheOriginalIsKept(t *testing.T) {
	d := &imageServiceDouble{imageStatus: http.StatusServiceUnavailable}
	res, err := storeAttachment(context.Background(), d.start(t), attachmentUpload{Name: "foto.png", Data: pngPhoto, Folder: "notes/n"})
	if err != nil {
		t.Fatal(err)
	}
	if len(d.sent) != 2 || d.sent[1].endpoint != "/upload/file" || !bytes.Equal(d.sent[1].data, pngPhoto) {
		t.Fatalf("sent %+v", d.sent)
	}
	if res.Compressed || res.ContentType != domain.ImagePNG || res.FileName != "foto.png" || res.Key != "k-intact" {
		t.Fatalf("stored %+v", res)
	}

	d = &imageServiceDouble{imageStatus: http.StatusInternalServerError}
	res, err = storeAttachment(context.Background(), d.start(t), attachmentUpload{Name: "IMG.JPG", Data: testdata(t, "rot6.jpg"), Folder: "f"})
	if err != nil || res.ContentType != domain.ImagePNG || res.FileName != "IMG.png" || domain.SniffImage(d.sent[1].data) != domain.ImagePNG {
		t.Fatalf("a turned jpeg kept as %+v (%v)", res, err)
	}
}

// Desde un enlace público, una «foto» que image-service no sabe leer no se
// guarda cruda: puede ser un polyglot con cabecera PNG. Si el servicio está
// caído, sí, como en cualquier otro sitio.
//
// Rotura que atrapa: guardar sin recodificar lo que el servicio rechazó.
func TestAPublicPhotoThatCannotBeReadIsRefused(t *testing.T) {
	polyglot := append(append([]byte{}, pngPhoto...), "<html><script>alert(1)</script>"...)
	d := &imageServiceDouble{imageStatus: http.StatusUnprocessableEntity}
	if _, err := storeAttachment(context.Background(), d.start(t), attachmentUpload{Name: "a.png", Data: polyglot, Folder: "f", Untrusted: true}); err == nil {
		t.Fatal("a public photo image-service refused was stored")
	}
	if len(d.sent) != 1 {
		t.Fatalf("it still reached the store: %+v", d.sent)
	}
	d = &imageServiceDouble{imageStatus: http.StatusUnprocessableEntity}
	if _, err := storeAttachment(context.Background(), d.start(t), attachmentUpload{Name: "a.png", Data: polyglot, Folder: "f"}); err != nil {
		t.Fatalf("inside cac the original is kept: %v", err)
	}
	d = &imageServiceDouble{imageStatus: http.StatusBadGateway}
	if _, err := storeAttachment(context.Background(), d.start(t), attachmentUpload{Name: "a.png", Data: pngPhoto, Folder: "f", Untrusted: true}); err != nil {
		t.Fatalf("a public photo was lost because image-service was down: %v", err)
	}
}

// Los siete puntos de subida guardan por storeAttachment, y nadie más en el
// paquete llama a UploadFile ni a UploadImage.
//
// Rotura que atrapa: un punto de subida nuevo, o uno de estos, que vuelve a
// guardar las fotos tal cual.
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
					if fun.Sel.Name == "UploadFile" || fun.Sel.Name == "UploadImage" {
						t.Errorf("%s %s calls %s directly", file, name, fun.Sel.Name)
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

// Por un enlace público (command-and-control-577) un HEIC entra, se comprueba
// por sus bytes como lo demás y se guarda como fichero, tal cual y sin
// decodificar, con el nombre que puso quien lo mandó y la extensión de su
// tipo; el tipo guardado nunca es el que contesta image-service.
//
// Roturas que atrapa: no aceptar HEIC; decodificarlo o mandarlo a recodificar;
// fiarse del tipo que dice el servicio.
func TestAPublicLinkTakesARawHEICAsAFile(t *testing.T) {
	d := &imageServiceDouble{}
	h := &docShareHandler{limiter: newIngestLimiter(), images: d.start(t)}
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
	if d.sent[0].endpoint != "/upload/file" || !bytes.Equal(d.sent[0].data, heic) {
		t.Fatalf("sent %s %q", d.sent[0].endpoint, d.sent[0].name)
	}
	doc, err := ups[1]("doc-1")
	if err != nil {
		t.Fatal(err)
	}
	if doc.ContentType != "application/pdf" || doc.FileName != "cotizacion.pdf" || !bytes.Equal(d.sent[1].data, pdf) {
		t.Fatalf("the pdf was stored as %q %q", doc.ContentType, doc.FileName)
	}
}
