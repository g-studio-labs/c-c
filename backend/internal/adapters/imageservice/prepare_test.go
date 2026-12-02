package imageservice

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"net/http"
	"net/http/httptest"
	"os"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// Los dos ficheros de testdata son sintéticos, hechos aquí: una JPEG de 64×32
// (franja azul a la izquierda, el resto rojo) con un EXIF de mentira
// —orientación 6, una descripción «cac-629-gps-marker» y un GPS 19°26' N—, y
// el mismo pasado a HEIC con `heif-enc -q 60` (que lleva el EXIF y guarda el
// giro como `irot`). Bien puestos, los dos se ven de 32×64 con el azul arriba.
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

// Un HEIC sale en PNG, derecho y sin el EXIF (ni el GPS).
//
// Roturas que atrapa: no convertirlo; decodificar sin aplicar el giro; dejar
// pasar sus metadatos.
func TestAHEICBecomesAnUprightPNGWithoutItsMetadata(t *testing.T) {
	data := fixture(t, "tiny.heic")
	if !bytes.Contains(data, []byte(gpsMarker)) {
		t.Fatal("the fixture lost its metadata: the test would prove nothing")
	}
	if got := domain.SniffImage(data); got != domain.ImageHEIC {
		t.Fatalf("sniffed %q", got)
	}
	out, ct, converted, err := Prepare(data, domain.ImageHEIC, 2048)
	if err != nil || ct != domain.ImagePNG || !converted {
		t.Fatalf("%q %v %v", ct, converted, err)
	}
	uprightAndClean(t, out)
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
	out, ct, converted, err := Prepare(data, domain.ImageJPEG, 2048)
	if err != nil || ct != domain.ImagePNG || !converted {
		t.Fatalf("%q %v %v", ct, converted, err)
	}
	uprightAndClean(t, out)
}

// Una JPEG derecha, una PNG o una WebP no se tocan aquí: las recodifica
// image-service, que les quita los metadatos al pasarlas a píxeles.
func TestAnUprightImageIsSentAsItCame(t *testing.T) {
	var buf bytes.Buffer
	_ = jpeg.Encode(&buf, image.NewRGBA(image.Rect(0, 0, 8, 8)), nil)
	for kind, data := range map[string][]byte{domain.ImageJPEG: buf.Bytes(), domain.ImagePNG: []byte("\x89PNG\r\n\x1a\n-png-")} {
		out, ct, converted, err := Prepare(data, kind, 2048)
		if err != nil || converted || ct != kind || !bytes.Equal(out, data) {
			t.Errorf("%s: %q %v %v", kind, ct, converted, err)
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

// Una foto que pasa del tope de píxeles no se decodifica aquí.
//
// Rotura que atrapa: quitar la comprobación con el tamaño de la cabecera.
func TestAPhotoOverThePixelCapIsNotDecoded(t *testing.T) {
	old := maxPixels
	maxPixels = 32*64 - 1
	defer func() { maxPixels = old }()
	if _, _, _, err := Prepare(fixture(t, "tiny.heic"), domain.ImageHEIC, 2048); !errors.Is(err, ErrTooManyPixels) {
		t.Fatalf("err %v", err)
	}
}

// Leer la orientación de algo que sube cualquiera no revienta, por roto que
// venga.
func TestReadingTheOrientationOfABrokenJPEGDoesNotPanic(t *testing.T) {
	data := fixture(t, "rot6.jpg")
	for n := 0; n <= len(data); n++ {
		_ = JPEGOrientation(data[:n])
	}
	for i := 0; i < len(data); i++ {
		broken := append([]byte{}, data...)
		broken[i] ^= 0xFF
		_ = JPEGOrientation(broken)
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
