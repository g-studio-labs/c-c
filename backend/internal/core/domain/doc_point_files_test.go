package domain

import (
	"strings"
	"testing"
)

// El tipo lo dicen los bytes: una lista cerrada de imágenes y PDF, y nada de
// lo que un navegador ejecutaría o descomprimiría, se llame como se llame.
//
// Roturas que atrapa: fiarse de la extensión o del Content-Type; aceptar un
// SVG, un HTML, un zip o un ejecutable; aceptar un RIFF que no es WebP.
func TestTheFileTypeIsDecidedByTheBytes(t *testing.T) {
	for _, c := range []struct {
		what, data, want string
	}{
		{"png", "\x89PNG\r\n\x1a\nrest", "image/png"},
		{"jpeg", "\xff\xd8\xff\xe0rest", "image/jpeg"},
		{"webp", "RIFF\x10\x00\x00\x00WEBPVP8 ", "image/webp"},
		{"pdf", "%PDF-1.7\n", "application/pdf"},
		{"svg", `<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>`, ""},
		{"html", "<!doctype html><script>alert(1)</script>", ""},
		{"xml", `<?xml version="1.0"?>`, ""},
		{"js", "alert(1)", ""},
		{"zip", "PK\x03\x04rest", ""},
		{"exe", "MZ\x90\x00rest", ""},
		{"elf", "\x7fELFrest", ""},
		{"wav (riff, not webp)", "RIFF\x10\x00\x00\x00WAVEfmt ", ""},
		{"gif", "GIF89a", ""},
		{"empty", "", ""},
	} {
		if got := SniffAnswerFile([]byte(c.data)); got != c.want {
			t.Errorf("%s: %q, want %q", c.what, got, c.want)
		}
	}
}

// El nombre que se enseña sale limpio: sin carpetas, sin `..`, sin
// caracteres de control ni de formato, corto, y con la extensión del tipo de
// sus bytes.
//
// Roturas que atrapa: dejar pasar una ruta (de Unix o de Windows), `..`, un
// salto de línea o una comilla (cabeceras), un RLO que disfraza la extensión,
// o la extensión que mandó el navegador.
func TestTheShownFileNameIsClean(t *testing.T) {
	for _, c := range []struct{ in, ct, want string }{
		{"portada.jpg", "image/jpeg", "portada.jpg"},
		{"../../etc/passwd", "image/png", "passwd.png"},
		{`C:\Users\ana\fotos\faro.JPG`, "image/jpeg", "faro.jpg"},
		{"foto.html", "image/png", "foto.png"},
		{"a\r\nSet-Cookie: x.pdf", "application/pdf", "aSet-Cookie: x.pdf"},
		{"gnp\u202e.exe", "image/png", "gnp.png"},
		{`co"mi"lla.webp`, "image/webp", "comilla.webp"},
		{"..", "image/png", "file.png"},
		{"", "application/pdf", "file.pdf"},
		{".hidden", "image/jpeg", "hidden.jpg"},
		{"a....b.png", "image/png", "a.b.png"},
	} {
		if got := CleanAnswerFileName(c.in, c.ct); got != c.want {
			t.Errorf("%q: %q, want %q", c.in, got, c.want)
		}
	}
	long := CleanAnswerFileName(strings.Repeat("ñ", 400)+".jpg", "image/jpeg")
	if r := []rune(long); len(r) != 124 || !strings.HasSuffix(long, ".jpg") {
		t.Errorf("a long name: %d runes", len(r))
	}
}

// Un mensaje de antes de P13 (el fichero en sus columnas) y uno de ahora
// (los ficheros en su tabla) se leen igual, en orden de posición.
func TestAttachedFilesReadsTheOldColumnAndTheTable(t *testing.T) {
	path, name := "docs/d/responses/old", "old.pdf"
	m := DocPointMessage{AttachmentPath: &path, AttachmentName: &name, AttachmentBytes: 3,
		Files: []DocPointMessageFile{{Path: "b", Position: 2}, {Path: "a", Position: 1}}}
	got := m.AttachedFiles()
	if len(got) != 3 || got[0].Path != path || got[0].FileName != name || got[1].Path != "a" || got[2].Path != "b" {
		t.Fatalf("%+v", got)
	}
	if len((DocPointMessage{}).AttachedFiles()) != 0 {
		t.Fatal("a message without files has some")
	}
}
