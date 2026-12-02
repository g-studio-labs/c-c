package imageservice

import (
	"bytes"
	"encoding/binary"
	"errors"
	"fmt"
	"image"
	"image/jpeg"
	"image/png"

	"github.com/gen2brain/heic"
	"golang.org/x/image/draw"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// image-service decodifica con el crate `image` de Rust sin HEIF y sin mirar
// la orientación EXIF (comprobado en su `src/processing/image.rs`, 02-12-2026):
// un HEIC lo rechaza, y una foto vertical de un iPhone, que guarda los píxeles
// en horizontal con «orientación 6», saldría tumbada. Esas dos se pasan aquí a
// píxeles derechos, ya del ancho final, y se mandan como PNG: así la única
// pérdida es la del WebP, y lo que llega no lleva ningún metadato.

// maxPixels: lo más grande que se decodifica aquí. Una foto de 48 MP de un
// iPhone cabe; más, en un pod de 1 GiB, no se arriesga.
var maxPixels = 50_000_000

// pixelSlot: una sola foto en píxeles a la vez. Ocho fotos de una respuesta a
// la vez serían más de un giga.
var pixelSlot = make(chan struct{}, 1)

// ErrTooManyPixels: la imagen pasa de maxPixels.
var ErrTooManyPixels = errors.New("image is too large to convert")

func init() {
	// Siempre el decodificador embebido (WASM), también donde haya un libheif
	// instalado: el mismo en la máquina de quien prueba que en el pod.
	heic.ForceWasmMode = true
}

// Prepare: lo que hay que mandar a recodificar en lugar de `data`, de tipo
// `kind` (el de domain.SniffImage). Un HEIC, o una JPEG con orientación, salen
// en PNG, derechos y de `maxWidth` de ancho como mucho; lo demás sale tal cual.
// `converted` dice si se tocó.
func Prepare(data []byte, kind string, maxWidth int) (out []byte, outType string, converted bool, err error) {
	switch kind {
	case domain.ImageHEIC:
		cfg, err := heic.DecodeConfig(bytes.NewReader(data))
		if err != nil {
			return nil, "", false, fmt.Errorf("heic: %w", err)
		}
		if cfg.Width*cfg.Height > maxPixels {
			return nil, "", false, ErrTooManyPixels
		}
		pixelSlot <- struct{}{}
		defer func() { <-pixelSlot }()
		// El decodificador ya aplica el giro y el espejo del fichero (`irot`,
		// `imir`).
		img, err := heic.Decode(bytes.NewReader(data))
		if err != nil {
			return nil, "", false, fmt.Errorf("heic: %w", err)
		}
		out, err := encodePNG(orientAndFit(img, 1, maxWidth))
		return out, domain.ImagePNG, true, err
	case domain.ImageJPEG:
		orientation := JPEGOrientation(data)
		if orientation < 2 || orientation > 8 {
			return data, kind, false, nil
		}
		cfg, err := jpeg.DecodeConfig(bytes.NewReader(data))
		if err != nil || cfg.Width*cfg.Height > maxPixels {
			// Que la vea image-service: si la puede leer, mejor tumbada que
			// perdida.
			return data, kind, false, nil
		}
		pixelSlot <- struct{}{}
		defer func() { <-pixelSlot }()
		img, err := jpeg.Decode(bytes.NewReader(data))
		if err != nil {
			return data, kind, false, nil
		}
		out, err := encodePNG(orientAndFit(img, orientation, maxWidth))
		return out, domain.ImagePNG, true, err
	}
	return data, kind, false, nil
}

func encodePNG(img image.Image) ([]byte, error) {
	var buf bytes.Buffer
	enc := png.Encoder{CompressionLevel: png.BestSpeed}
	if err := enc.Encode(&buf, img); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

// orientAndFit reduce primero (sobre la imagen sin girar, que es la grande) y
// gira después la pequeña. `orientation` es la EXIF: 1 tal cual, 2–8 los
// espejos y giros.
func orientAndFit(src image.Image, orientation, maxWidth int) *image.NRGBA {
	b := src.Bounds()
	sw, sh := b.Dx(), b.Dy()
	swapped := orientation >= 5
	shownW := sw
	if swapped {
		shownW = sh
	}
	tw, th := sw, sh
	if maxWidth > 0 && shownW > maxWidth {
		scale := float64(maxWidth) / float64(shownW)
		tw = max(1, int(float64(sw)*scale+0.5))
		th = max(1, int(float64(sh)*scale+0.5))
	}
	scaled := image.NewNRGBA(image.Rect(0, 0, tw, th))
	if tw == sw && th == sh {
		draw.Draw(scaled, scaled.Bounds(), src, b.Min, draw.Src)
	} else {
		draw.CatmullRom.Scale(scaled, scaled.Bounds(), src, b, draw.Src, nil)
	}
	if orientation < 2 || orientation > 8 {
		return scaled
	}
	w, h := tw, th
	if swapped {
		w, h = th, tw
	}
	dst := image.NewNRGBA(image.Rect(0, 0, w, h))
	for y := 0; y < h; y++ {
		for x := 0; x < w; x++ {
			var sx, sy int
			switch orientation {
			case 2:
				sx, sy = tw-1-x, y
			case 3:
				sx, sy = tw-1-x, th-1-y
			case 4:
				sx, sy = x, th-1-y
			case 5:
				sx, sy = y, x
			case 6:
				sx, sy = y, th-1-x
			case 7:
				sx, sy = tw-1-y, th-1-x
			case 8:
				sx, sy = tw-1-y, x
			}
			si := scaled.PixOffset(sx, sy)
			di := dst.PixOffset(x, y)
			copy(dst.Pix[di:di+4], scaled.Pix[si:si+4])
		}
	}
	return dst
}

// JPEGOrientation: la orientación EXIF de una JPEG (1–8), o 0 si no la dice o
// no se puede leer. Lo sube cualquiera, también desde un enlace público: cada
// longitud se comprueba antes de leer.
func JPEGOrientation(data []byte) int {
	if len(data) < 4 || data[0] != 0xFF || data[1] != 0xD8 {
		return 0
	}
	at := 2
	for at+4 <= len(data) {
		if data[at] != 0xFF {
			return 0
		}
		marker := data[at+1]
		if marker == 0xD8 || marker == 0x01 || (marker >= 0xD0 && marker <= 0xD7) {
			at += 2
			continue
		}
		if marker == 0xDA || marker == 0xD9 {
			// Empiezan los datos de la imagen: el EXIF va antes o no está.
			return 0
		}
		size := int(binary.BigEndian.Uint16(data[at+2 : at+4]))
		if size < 2 || at+2+size > len(data) {
			return 0
		}
		segment := data[at+4 : at+2+size]
		if marker == 0xE1 && len(segment) >= 6 && bytes.Equal(segment[:6], []byte("Exif\x00\x00")) {
			return tiffOrientation(segment[6:])
		}
		at += 2 + size
	}
	return 0
}

// tiffOrientation busca la etiqueta 0x0112 en el primer IFD de una cabecera
// TIFF.
func tiffOrientation(t []byte) int {
	if len(t) < 8 {
		return 0
	}
	var order binary.ByteOrder
	switch string(t[:2]) {
	case "II":
		order = binary.LittleEndian
	case "MM":
		order = binary.BigEndian
	default:
		return 0
	}
	ifd := int(order.Uint32(t[4:8]))
	if ifd < 8 || ifd+2 > len(t) {
		return 0
	}
	n := int(order.Uint16(t[ifd : ifd+2]))
	for i := 0; i < n; i++ {
		e := ifd + 2 + i*12
		if e+12 > len(t) {
			return 0
		}
		if order.Uint16(t[e:e+2]) != 0x0112 {
			continue
		}
		// SHORT, un valor: va en los dos primeros bytes del campo.
		if order.Uint16(t[e+2:e+4]) != 3 {
			return 0
		}
		v := int(order.Uint16(t[e+8 : e+10]))
		if v < 1 || v > 8 {
			return 0
		}
		return v
	}
	return 0
}
