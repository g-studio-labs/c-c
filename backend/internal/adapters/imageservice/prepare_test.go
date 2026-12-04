package imageservice

import (
	"bytes"
	"context"
	"encoding/json"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// Los ficheros de testdata son sintéticos, hechos aquí y de colores planos:
// una JPEG de 64×32 (franja azul a la izquierda, el resto rojo) con un EXIF de
// mentira —orientación 6, una descripción «cac-629-gps-marker» y un GPS
// 19°26' N—, que bien puesta se ve de 32×64 con el azul arriba; y tres HEIC
// (`heif-enc`): la misma JPEG (`tiny.heic`), una secuencia de 8 fotogramas
// (`sequence.heic`, `-S`) y una de 7000×7000 (`large.heic`). Los HEIC no se
// decodifican aquí: están para probar que no.
const gpsMarker = "cac-629-gps-marker"

func fixture(t *testing.T, name string) []byte {
	t.Helper()
	data, err := os.ReadFile("testdata/" + name)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

// uprightAndClean: lo que tiene que salir de las dos, en PNG.
func uprightAndClean(t *testing.T, out []byte) {
	t.Helper()
	if bytes.Contains(out, []byte(gpsMarker)) || bytes.Contains(out, []byte("Exif")) {
		t.Fatal("the metadata survived the conversion")
	}
	img, err := png.Decode(bytes.NewReader(out))
	if err != nil {
		t.Fatalf("not a png: %v", err)
	}
	if b := img.Bounds(); b.Dx() != 32 || b.Dy() != 64 {
		t.Fatalf("size %dx%d, want 32x64 (upright)", b.Dx(), b.Dy())
	}
	top, bottom := color.NRGBAModel.Convert(img.At(16, 2)).(color.NRGBA), color.NRGBAModel.Convert(img.At(16, 60)).(color.NRGBA)
	if top.B < 200 || top.R > 60 || bottom.R < 200 || bottom.B > 60 {
		t.Fatalf("top %v bottom %v: want blue on top and red below", top, bottom)
	}
}

// Una JPEG con orientación sale derecha y sin EXIF; image-service no mira la
// orientación y la dejaría tumbada.
//
// Roturas que atrapa: no leer la orientación; leerla y no girar; girar al
// revés.
func TestASidewaysJPEGIsTurnedUpright(t *testing.T) {
	data := fixture(t, "rot6.jpg")
	if got := JPEGOrientation(data); got != 6 {
		t.Fatalf("orientation %d, want 6", got)
	}
	out, ct, converted := Prepare(context.Background(), data, domain.ImageJPEG, 2048)
	if ct != domain.ImagePNG || !converted {
		t.Fatalf("%q %v", ct, converted)
	}
	uprightAndClean(t, out)
}

// Una JPEG derecha, una PNG, una WebP o un HEIC no se tocan aquí: las recodifica
// image-service, que les quita los metadatos al pasarlas a píxeles.
func TestAnUprightImageIsSentAsItCame(t *testing.T) {
	var buf bytes.Buffer
	_ = jpeg.Encode(&buf, image.NewRGBA(image.Rect(0, 0, 8, 8)), nil)
	for kind, data := range map[string][]byte{
		domain.ImageJPEG: buf.Bytes(), domain.ImagePNG: []byte("\x89PNG\r\n\x1a\n-png-"), domain.ImageHEIC: fixture(t, "tiny.heic"),
	} {
		out, ct, converted := Prepare(context.Background(), data, kind, 2048)
		if converted || ct != kind || !bytes.Equal(out, data) {
			t.Errorf("%s: %q %v", kind, ct, converted)
		}
	}
}

// Las ocho orientaciones EXIF, sobre una imagen de 3×2 con un color por píxel.
//
// Rotura que atrapa: cualquier fórmula de giro o espejo cambiada.
func TestEveryExifOrientation(t *testing.T) {
	src := image.NewNRGBA(image.Rect(0, 0, 3, 2))
	letters := "ABCDEF"
	for i := range letters {
		src.SetNRGBA(i%3, i/3, color.NRGBA{R: letters[i], A: 255})
	}
	want := map[int][]string{
		1: {"ABC", "DEF"},
		2: {"CBA", "FED"},
		3: {"FED", "CBA"},
		4: {"DEF", "ABC"},
		5: {"AD", "BE", "CF"},
		6: {"DA", "EB", "FC"},
		7: {"FC", "EB", "DA"},
		8: {"CF", "BE", "AD"},
	}
	for o, rows := range want {
		got := orientAndFit(src, o, 0)
		var lines []string
		for y := 0; y < got.Bounds().Dy(); y++ {
			var row []byte
			for x := 0; x < got.Bounds().Dx(); x++ {
				row = append(row, got.NRGBAAt(x, y).R)
			}
			lines = append(lines, string(row))
		}
		if len(lines) != len(rows) {
			t.Errorf("orientation %d: %v, want %v", o, lines, rows)
			continue
		}
		for i := range rows {
			if lines[i] != rows[i] {
				t.Errorf("orientation %d: %v, want %v", o, lines, rows)
				break
			}
		}
	}
}

// El ancho que manda es el de la foto ya derecha.
//
// Rotura que atrapa: reducir por el ancho de los píxeles guardados, que en
// una foto vertical es el alto.
func TestTheWidthCapIsThatOfTheUprightPhoto(t *testing.T) {
	src := image.NewNRGBA(image.Rect(0, 0, 100, 400))
	if b := orientAndFit(src, 6, 200).Bounds(); b.Dx() != 200 || b.Dy() != 50 {
		t.Fatalf("%dx%d, want 200x50", b.Dx(), b.Dy())
	}
	if b := orientAndFit(src, 1, 50).Bounds(); b.Dx() != 50 || b.Dy() != 200 {
		t.Fatalf("%dx%d, want 50x200", b.Dx(), b.Dy())
	}
	if b := orientAndFit(src, 1, 2048).Bounds(); b.Dx() != 100 || b.Dy() != 400 {
		t.Fatalf("a small photo grew or shrank: %dx%d", b.Dx(), b.Dy())
	}
}

// heldDecoder: un decodificador que avisa al entrar y no termina hasta que la
// prueba lo suelta. Sin relojes: lo que pasa lo decide la prueba.
type heldDecoder struct {
	entered chan struct{}
	release chan struct{}
	calls   chan struct{}
}

func holdDecoder(t *testing.T) *heldDecoder {
	t.Helper()
	h := &heldDecoder{entered: make(chan struct{}, 8), release: make(chan struct{}), calls: make(chan struct{}, 8)}
	old := decodeJPEG
	decodeJPEG = func(r io.Reader) (image.Image, error) {
		h.calls <- struct{}{}
		h.entered <- struct{}{}
		<-h.release
		return old(r)
	}
	t.Cleanup(func() { decodeJPEG = old })
	return h
}

// Una foto que pasa del tope de memoria no se decodifica aquí: va tal cual.
//
// Rotura que atrapa: quitar la comprobación con el tamaño de la cabecera.
func TestAPhotoOverTheMemoryCapIsNotDecoded(t *testing.T) {
	data := fixture(t, "rot6.jpg")
	cost, ok := jpegDecodeCost(data)
	if !ok || cost != 64*32*baselineBytesPerPixel {
		t.Fatalf("cost %d %v", cost, ok)
	}
	old := maxDecodeBytes
	maxDecodeBytes = cost - 1
	defer func() { maxDecodeBytes = old }()
	h := holdDecoder(t)
	close(h.release)
	out, ct, converted := Prepare(context.Background(), data, domain.ImageJPEG, 2048)
	if converted || ct != domain.ImageJPEG || !bytes.Equal(out, data) || len(h.calls) != 0 {
		t.Fatalf("%q %v, decoded %d times", ct, converted, len(h.calls))
	}
	maxDecodeBytes = cost
	if _, _, converted := Prepare(context.Background(), data, domain.ImageJPEG, 2048); !converted {
		t.Fatal("a photo right at the cap was not turned")
	}
}

// Una JPEG progresiva cuesta el doble que una baseline del mismo tamaño (la
// medida está en maxDecodeBytes), y lo que no es una cabecera que lea Go no
// cuenta como barato.
//
// Roturas que atrapa: tratar la progresiva como baseline; leer el alto y el
// ancho de otro sitio; aceptar una JPEG sin cabecera de imagen.
func TestAProgressiveJPEGCostsMoreThanABaselineOne(t *testing.T) {
	frame := func(sof byte, w, h int) []byte {
		return []byte{0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, sof, 0, 17, 8, byte(h >> 8), byte(h), byte(w >> 8), byte(w), 3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xDA}
	}
	if c, ok := jpegDecodeCost(frame(0xC0, 6000, 4000)); !ok || c != 6000*4000*baselineBytesPerPixel {
		t.Errorf("baseline: %d %v", c, ok)
	}
	if c, ok := jpegDecodeCost(frame(0xC1, 300, 200)); !ok || c != 300*200*baselineBytesPerPixel {
		t.Errorf("extended: %d %v", c, ok)
	}
	if c, ok := jpegDecodeCost(frame(0xC2, 6000, 4000)); !ok || c != 6000*4000*progressiveBytesPerPixel {
		t.Errorf("progressive: %d %v", c, ok)
	}
	for _, bad := range [][]byte{frame(0xC3, 10, 10), frame(0xC0, 0, 10), {0xFF, 0xD8, 0xFF, 0xDA}, frame(0xC0, 10, 10)[:14]} {
		if _, ok := jpegDecodeCost(bad); ok {
			t.Errorf("% x was given a cost", bad)
		}
	}
}

// Quien espera turno se va cuando su contexto acaba, sin decodificar: una
// foto lenta no deja colgadas las subidas de todos.
//
// Rotura que atrapa: esperar el hueco sin mirar el contexto.
func TestTheQueueLetsGoWhenTheContextEnds(t *testing.T) {
	h := holdDecoder(t)
	defer close(h.release)
	pixelSlot <- struct{}{}
	defer func() { <-pixelSlot }()
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	data := fixture(t, "rot6.jpg")
	out, ct, converted := Prepare(ctx, data, domain.ImageJPEG, 2048)
	if converted || ct != domain.ImageJPEG || !bytes.Equal(out, data) || len(h.calls) != 0 {
		t.Fatalf("%q %v, decoded %d times", ct, converted, len(h.calls))
	}
}

// Una decodificación que no acaba a tiempo se abandona: la foto va tal cual.
// El hueco no se suelta hasta que esa decodificación termina, para que no
// haya dos fotos en píxeles a la vez.
//
// Roturas que atrapa: esperar el resultado sin mirar el contexto; soltar el
// hueco al abandonar en vez de al terminar.
func TestADecodeThatOutlivesItsContextIsLeftBehind(t *testing.T) {
	h := holdDecoder(t)
	ctx, cancel := context.WithCancel(context.Background())
	data := fixture(t, "rot6.jpg")
	type result struct {
		out       []byte
		converted bool
	}
	got := make(chan result, 1)
	go func() {
		out, _, converted := Prepare(ctx, data, domain.ImageJPEG, 2048)
		got <- result{out, converted}
	}()
	<-h.entered
	cancel()
	r := <-got
	if r.converted || !bytes.Equal(r.out, data) {
		t.Fatal("an abandoned decode still came back converted")
	}
	select {
	case pixelSlot <- struct{}{}:
		<-pixelSlot
		t.Fatal("the slot was free while a decode was still running")
	default:
	}
	close(h.release)
	pixelSlot <- struct{}{}
	<-pixelSlot
}

// Ningún decodificador de HEIC vuelve a entrar en el backend (decisión
// adc0b687): una secuencia de 8 KB llevó uno a 5 GB, y el que había era AGPL.
// HEIC lo convierte el cliente.
//
// Rotura que atrapa: añadir a go.mod cualquier módulo de HEIC o HEIF
// (gen2brain/heic, goheif, libheif…).
func TestNoHEICDecoderInTheBackend(t *testing.T) {
	for _, name := range []string{"../../../go.mod", "../../../go.sum"} {
		data, err := os.ReadFile(name)
		if err != nil {
			t.Fatal(err)
		}
		for _, line := range strings.Split(strings.ToLower(string(data)), "\n") {
			if strings.Contains(line, "heic") || strings.Contains(line, "heif") {
				t.Errorf("%s: %s", name, line)
			}
		}
	}
}

// Leer la orientación o el coste de algo que sube cualquiera no revienta, por
// roto que venga.
func TestReadingTheOrientationOfABrokenJPEGDoesNotPanic(t *testing.T) {
	data := fixture(t, "rot6.jpg")
	for n := 0; n <= len(data); n++ {
		_ = JPEGOrientation(data[:n])
		_, _ = jpegDecodeCost(data[:n])
	}
	for i := 0; i < len(data); i++ {
		broken := append([]byte{}, data...)
		broken[i] ^= 0xFF
		_ = JPEGOrientation(broken)
		_, _ = jpegDecodeCost(broken)
	}
}

// IMAGE_QUALITY e IMAGE_MAX_WIDTH: 90 y 2048 sin ellas, y un valor fuera de
// rango es un error.
func TestTheEncodingComesFromTheEnvironment(t *testing.T) {
	env := func(kv map[string]string) func(string) string { return func(k string) string { return kv[k] } }
	if enc, err := EncodingFromEnv(env(nil)); err != nil || enc != (Encoding{Quality: 90, MaxWidth: 2048}) {
		t.Fatalf("defaults: %+v %v", enc, err)
	}
	if enc, err := EncodingFromEnv(env(map[string]string{"IMAGE_QUALITY": "70", "IMAGE_MAX_WIDTH": "1200"})); err != nil || enc != (Encoding{Quality: 70, MaxWidth: 1200}) {
		t.Fatalf("set: %+v %v", enc, err)
	}
	for _, bad := range []map[string]string{
		{"IMAGE_QUALITY": "0"}, {"IMAGE_QUALITY": "101"}, {"IMAGE_QUALITY": "high"},
		{"IMAGE_MAX_WIDTH": "63"}, {"IMAGE_MAX_WIDTH": "8193"}, {"IMAGE_MAX_WIDTH": "2048px"},
	} {
		if _, err := EncodingFromEnv(env(bad)); err == nil {
			t.Errorf("%v was accepted", bad)
		}
	}
}

// Lo que se pide a image-service es la calidad y el ancho del entorno.
//
// Rotura que atrapa: volver a fijar 85 y 2048 en la petición.
func TestTheEnvironmentChangesTheQualityAskedFor(t *testing.T) {
	var got uploadOptions
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.Unmarshal([]byte(r.FormValue("options")), &got)
		_, _ = w.Write([]byte(`{"id":"k","format":"webp"}`))
	}))
	defer srv.Close()
	upload := func() uploadOptions {
		got = uploadOptions{}
		if _, err := New(srv.URL, "cn", "key").UploadImage(context.Background(), "a.png", "image/png", []byte("x"), "f"); err != nil {
			t.Fatal(err)
		}
		return got
	}
	if o := upload(); o.Quality != 90 || o.MaxWidth != 2048 || o.Format != "webp" {
		t.Fatalf("default: %+v", o)
	}
	t.Setenv("IMAGE_QUALITY", "70")
	t.Setenv("IMAGE_MAX_WIDTH", "1000")
	if o := upload(); o.Quality != 70 || o.MaxWidth != 1000 {
		t.Fatalf("from the environment: %+v", o)
	}
}

// HEIC por la caja `ftyp`: su marca, o la genérica de HEIF con una de HEVC
// entre las compatibles; un AVIF no.
func TestHEICIsSniffedByItsBrands(t *testing.T) {
	box := func(major string, compat ...string) []byte {
		b := []byte{0, 0, 0, byte(16 + 4*len(compat))}
		b = append(b, "ftyp"+major+"\x00\x00\x00\x00"...)
		for _, c := range compat {
			b = append(b, c...)
		}
		return append(b, "meta-more-bytes"...)
	}
	for _, yes := range [][]byte{box("heic"), box("heix"), box("mif1", "miaf", "heic"), box("msf1", "hevc")} {
		if domain.SniffImage(yes) != domain.ImageHEIC {
			t.Errorf("%q is a heic", yes[:24])
		}
	}
	for _, no := range [][]byte{box("avif"), box("mif1", "avif", "miaf"), box("isom", "mp41")} {
		if domain.SniffImage(no) != "" {
			t.Errorf("%q is not a heic", no[:24])
		}
	}
}
