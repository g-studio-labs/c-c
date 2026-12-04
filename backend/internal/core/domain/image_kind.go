package domain

import (
	"bytes"
	"encoding/binary"
)

// Las imágenes que se reconocen al subirlas (command-and-control-629): PNG,
// JPEG y WebP salen a WebP. GIF (puede ser animado) y SVG (es texto) no están:
// se guardan tal cual, como un PDF, un Excel o un CSV.
const (
	ImagePNG  = "image/png"
	ImageJPEG = "image/jpeg"
	ImageWebP = "image/webp"
	// ImageHEIC: lo que sacan el iPhone y el Mac. Se reconoce, pero nadie en
	// el servidor lo decodifica (decisión adc0b687): lo pasan a JPEG la web y
	// la app, y si llega crudo se guarda como fichero.
	ImageHEIC = "image/heic"
)

// heicBrands: las marcas de un `ftyp` que son HEVC dentro de HEIF. `mif1` y
// `msf1` solas no bastan: también las lleva un AVIF.
var heicBrands = map[string]bool{"heic": true, "heix": true, "hevc": true, "hevx": true, "heim": true, "heis": true}

// SniffImage: el tipo de una imagen que se recodifica, por sus bytes y nunca
// por el nombre ni por lo que diga el navegador; "" si no es una de ellas.
func SniffImage(data []byte) string {
	switch {
	case bytes.HasPrefix(data, []byte("\x89PNG\r\n\x1a\n")):
		return ImagePNG
	case bytes.HasPrefix(data, []byte{0xFF, 0xD8, 0xFF}):
		return ImageJPEG
	case len(data) >= 12 && bytes.Equal(data[:4], []byte("RIFF")) && bytes.Equal(data[8:12], []byte("WEBP")):
		return ImageWebP
	case isHEIC(data):
		return ImageHEIC
	}
	return ""
}

// isHEIC lee la caja `ftyp` del principio: su marca mayor, o, si es la
// genérica de HEIF (`mif1`, `msf1`), una de HEVC entre las compatibles.
func isHEIC(data []byte) bool {
	if len(data) < 16 || !bytes.Equal(data[4:8], []byte("ftyp")) {
		return false
	}
	major := string(data[8:12])
	if heicBrands[major] {
		return true
	}
	if major != "mif1" && major != "msf1" {
		return false
	}
	size := int(binary.BigEndian.Uint32(data[:4]))
	if size > len(data) {
		size = len(data)
	}
	for at := 16; at+4 <= size; at += 4 {
		if heicBrands[string(data[at:at+4])] {
			return true
		}
	}
	return false
}
