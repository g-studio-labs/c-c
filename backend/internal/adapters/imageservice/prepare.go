package imageservice

import (
	"bytes"
	"context"
	"encoding/binary"
	"image"
	"image/jpeg"
	"image/png"
	"io"
	"time"

	"golang.org/x/image/draw"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// image-service decodifica con el crate `image` de Rust sin mirar la
// orientación EXIF (comprobado en su `src/processing/image.rs`, 02-12-2026):
// una foto vertical de cámara, que guarda los píxeles en horizontal con
// «orientación 6», saldría tumbada. Esas JPEG se pasan aquí a píxeles
// derechos, ya del ancho final, y se mandan como PNG: así la única pérdida es
// la del WebP, y lo que llega no lleva ningún metadato.
//
// HEIC no se decodifica aquí (decisión adc0b687): un decodificador en el
// proceso del API lo tumbaba con una secuencia de 8 KB, y el que había era
// AGPL. Lo convierten la web y la app antes de subir; si llega crudo se guarda
// como fichero, igual que un PDF.

// maxDecodeBytes: lo más que puede costar en memoria una JPEG que se
// decodifica aquí, con su coste estimado por jpegDecodeCost. Medido en la caja
// (02-12-2026, GOMEMLIMIT=700MiB, un cuerpo de 50 MB vivo, orientación 6, con
// IMAGE_MAX_WIDTH a 8192 y a 2048), en pico de RSS sobre el del proceso:
//
//	24 MP baseline 4:2:0:        +210 / +271 MB  (≈ 11 B/px)
//	26 MP baseline 4:4:4:        +309 / +340 MB  (≈ 13 B/px)
//	26 MP baseline CMYK:         +357 / +447 MB  (≈ 17 B/px)
//	13 MP progresiva CMYK:       +438 / +468 MB  (≈ 36 B/px)
//	24 MP progresiva 4:4:4:      +568 / +587 MB  (≈ 24 B/px)
//	24 MP progresiva CMYK:       +689 / +769 MB  (≈ 32 B/px)
//	30 MP progresiva CMYK:       +641 / +976 MB  (no cabe en el pod)
//
// La progresiva guarda todos los coeficientes hasta el final: por eso cuesta
// el doble. Con 400 MB caben una baseline de 23 MP y una progresiva de 11 MP;
// la peor medida que pasa queda por debajo de 534 MB de pico en total. Lo que
// pase del tope va tal cual a image-service: tumbado, pero no perdido.
var maxDecodeBytes int64 = 400 << 20

// Bytes por píxel en el pico de decodificar, girar y pasar a PNG: lo peor de
// la tabla de arriba, redondeado hacia arriba.
const (
	baselineBytesPerPixel    = 18
	progressiveBytesPerPixel = 36
)

// decodeTimeout: lo más que se espera, cola incluida. Pasado el plazo la foto
// va tal cual; la decodificación que siga en marcha termina sola y se tira.
var decodeTimeout = 20 * time.Second

// pixelSlot: una sola foto en píxeles a la vez. Ocho fotos de una respuesta a
// la vez serían más de un giga. Lo suelta la gorrutina que decodifica, no
// quien espera: una que se abandona por el plazo sigue contando hasta acabar.
var pixelSlot = make(chan struct{}, 1)

// decodeJPEG: el decodificador; las pruebas lo cambian por uno que se retiene.
var decodeJPEG = func(r io.Reader) (image.Image, error) { return jpeg.Decode(r) }

// Prepare: lo que hay que mandar a recodificar en lugar de `data`, de tipo
// `kind` (el de domain.SniffImage). Una JPEG con orientación sale en PNG,
// derecha y de `maxWidth` de ancho como mucho; lo demás, o lo que no se pueda
// decodificar a tiempo, sale tal cual. `converted` dice si se tocó.
func Prepare(ctx context.Context, data []byte, kind string, maxWidth int) (out []byte, outType string, converted bool) {
	if kind != domain.ImageJPEG {
		return data, kind, false
	}
	orientation := JPEGOrientation(data)
	if orientation < 2 || orientation > 8 {
		return data, kind, false
	}
	if cost, ok := jpegDecodeCost(data); !ok || cost > maxDecodeBytes {
		// Que la vea image-service: si la puede leer, mejor tumbada que
		// perdida.
		return data, kind, false
	}

	ctx, cancel := context.WithTimeout(ctx, decodeTimeout)
	defer cancel()
	select {
	case pixelSlot <- struct{}{}:
	case <-ctx.Done():
		return data, kind, false
	}
	done := make(chan []byte, 1)
	go func() {
		defer func() { <-pixelSlot }()
		defer func() {
			// Una gorrutina suelta: un pánico aquí no lo recoge net/http y
			// tiraría el proceso entero.
			if recover() != nil {
				done <- nil
			}
		}()
		img, err := decodeJPEG(bytes.NewReader(data))
		if err != nil || ctx.Err() != nil {
			done <- nil
			return
		}
		out, err := encodePNG(orientAndFit(img, orientation, maxWidth))
		if err != nil {
			out = nil
		}
		done <- out
	}()
	select {
	case out := <-done:
		if out == nil {
			return data, kind, false
		}
		return out, domain.ImagePNG, true
	case <-ctx.Done():
		return data, kind, false
	}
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

// jpegDecodeCost: la memoria que costaría decodificar `data`, por el tamaño y
// el tipo de su cabecera (SOF0/SOF1 baseline, SOF2 progresiva), sin
// decodificar nada. `ok` falso si no hay cabecera o es de un tipo que el
// decodificador de Go no lee.
func jpegDecodeCost(data []byte) (cost int64, ok bool) {
	if len(data) < 4 || data[0] != 0xFF || data[1] != 0xD8 {
		return 0, false
	}
	at := 2
	for at+4 <= len(data) {
		if data[at] != 0xFF {
			return 0, false
		}
		marker := data[at+1]
		if marker == 0xFF {
			at++
			continue
		}
		if marker == 0xD8 || marker == 0x01 || (marker >= 0xD0 && marker <= 0xD7) {
			at += 2
			continue
		}
		if marker == 0xDA || marker == 0xD9 {
			return 0, false
		}
		size := int(binary.BigEndian.Uint16(data[at+2 : at+4]))
		if size < 2 || at+2+size > len(data) {
			return 0, false
		}
		if marker >= 0xC0 && marker <= 0xCF && marker != 0xC4 && marker != 0xC8 && marker != 0xCC {
			if marker > 0xC2 || size < 8 {
				return 0, false
			}
			h := int64(binary.BigEndian.Uint16(data[at+5 : at+7]))
			w := int64(binary.BigEndian.Uint16(data[at+7 : at+9]))
			if w == 0 || h == 0 {
				return 0, false
			}
			perPixel := int64(baselineBytesPerPixel)
			if marker == 0xC2 {
				perPixel = progressiveBytesPerPixel
			}
			return w * h * perPixel, true
		}
		at += 2 + size
	}
	return 0, false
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
