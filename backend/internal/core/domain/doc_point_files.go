package domain

import (
	"bytes"
	"path"
	"strings"
	"unicode"
)

// Los ficheros de una respuesta (command-and-control-577, P13). Los sube
// alguien sin cuenta, así que el tipo lo dicen los bytes y nunca la extensión
// ni el Content-Type del navegador, y el nombre que llega sólo se enseña,
// limpio: en el almacén va con una llave aleatoria.
const (
	// MaxAnswerFiles: cuántos ficheros caben en una respuesta (Casa Yáax pide
	// cuatro portadas en un punto; ocho deja aire).
	MaxAnswerFiles = 8
	// MaxAnswerFileBytes: el de un fichero, el mismo de siempre.
	MaxAnswerFileBytes = 30 << 20
	// MaxAnswerFilesBytes: todos los de una respuesta juntos.
	MaxAnswerFilesBytes = 50 << 20
)

// answerFileTypes: la lista cerrada, con la extensión que se le pone. Nunca
// SVG, HTML, XML, JS, ejecutables ni comprimidos. Una foto se guarda
// recodificada a WebP (command-and-control-629). HEIC entra porque es lo que
// mandan un iPhone y un Mac: la web lo convierte a JPEG antes de subir, y si
// llega crudo se guarda tal cual, como un PDF, sin decodificarlo
// (decisión adc0b687).
var answerFileTypes = map[string]string{
	ImagePNG:          ".png",
	ImageJPEG:         ".jpg",
	ImageWebP:         ".webp",
	ImageHEIC:         ".heic",
	"application/pdf": ".pdf",
}

// SniffAnswerFile: el tipo de un fichero por sus primeros bytes, o "" si no
// es de la lista.
func SniffAnswerFile(data []byte) string {
	if kind := SniffImage(data); kind != "" {
		return kind
	}
	if bytes.HasPrefix(data, []byte("%PDF-")) {
		return "application/pdf"
	}
	return ""
}

// AnswerFileExt: la extensión de un tipo de la lista.
func AnswerFileExt(contentType string) string { return answerFileTypes[contentType] }

// CleanAnswerFileName: el nombre que se enseña de un fichero subido. Sin
// carpetas (ni de Windows), sin caracteres de control ni de formato, sin
// puntos delante, de 120 caracteres como mucho y con la extensión de su tipo
// verificado: `foto.html` con bytes de PNG se enseña `foto.png`.
func CleanAnswerFileName(name, contentType string) string {
	name = strings.ReplaceAll(name, "\\", "/")
	name = path.Base("/" + name)
	name = strings.Map(func(r rune) rune {
		if unicode.IsControl(r) || unicode.Is(unicode.Cf, r) || r == '"' || r == '/' {
			return -1
		}
		return r
	}, name)
	for strings.Contains(name, "..") {
		name = strings.ReplaceAll(name, "..", ".")
	}
	name = strings.TrimLeft(strings.TrimSpace(name), ".")
	ext := AnswerFileExt(contentType)
	stem := strings.TrimSuffix(name, path.Ext(name))
	if r := []rune(stem); len(r) > 120 {
		stem = string(r[:120])
	}
	stem = strings.TrimSpace(stem)
	if stem == "" {
		stem = "file"
	}
	return stem + ext
}
