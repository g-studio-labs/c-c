package handler

import (
	"context"
	"errors"
	"path"
	"strings"

	"github.com/guz-studio/cac/backend/internal/adapters/imageservice"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
)

// Todo adjunto que sube una persona pasa por aquí (command-and-control-629):
// una foto (JPG, PNG, WebP) se recodifica a WebP con la calidad y el ancho del
// entorno, y lo demás —PDF, Excel, CSV, GIF, SVG— se guarda byte a byte.
// Recodificar también tira los metadatos, el GPS incluido. El tipo lo dicen
// los bytes, nunca la extensión ni el navegador.
//
// Un HEIC no se decodifica en el servidor (decisión adc0b687): la web y la app
// lo pasan a JPEG antes de subir, y si llega crudo (el MCP, un cliente viejo)
// se guarda como fichero, con su nombre y su tipo, igual que un PDF.

// attachmentUpload: un fichero tal como llegó.
type attachmentUpload struct {
	// Name: el nombre que le puso quien lo sube; se enseña, con la extensión
	// de lo que se guarda.
	Name   string
	Data   []byte
	Folder string
	// Untrusted: llega de un enlace público (command-and-control-577). Una
	// «foto» que image-service no puede leer no se guarda cruda: puede ser un
	// polyglot con cabecera PNG.
	Untrusted bool
}

// storedAttachment: lo que quedó en el almacén.
type storedAttachment struct {
	Key         string
	FileName    string
	ContentType string
	Bytes       int64
	// Compressed: salió recodificado a WebP.
	Compressed bool
}

// errImageUnreadable: una foto de un enlace público que image-service no supo
// leer.
var errImageUnreadable = errors.New("the image could not be read")

func storeAttachment(ctx context.Context, images *imageservice.Client, up attachmentUpload) (storedAttachment, error) {
	kind := domain.SniffImage(up.Data)
	if kind == "" {
		return storeIntact(ctx, images, up.Name, "", up.Data, up.Folder)
	}

	if kind == domain.ImageHEIC {
		return storeIntact(ctx, images, up.Name, kind, up.Data, up.Folder)
	}

	payload, payloadType, converted := imageservice.Prepare(ctx, up.Data, kind, images.Encoding().MaxWidth)

	res, err := images.UploadImage(ctx, renameTo(up.Name, payloadType), payloadType, payload, up.Folder)
	if err == nil {
		// WebP porque es lo que se pidió; el `format` de la respuesta no se
		// usa como tipo.
		return storedAttachment{
			Key: res.Key, FileName: renameTo(up.Name, domain.ImageWebP), ContentType: domain.ImageWebP,
			Bytes: res.CompressedBytes, Compressed: true,
		}, nil
	}
	if up.Untrusted && imageservice.Refused(err) {
		lg.Warn("attachment: image-service refused an image from a public link: " + err.Error())
		return storedAttachment{}, errImageUnreadable
	}
	// Que no se pierda la subida: se guarda como antes, sin comprimir (si se
	// enderezó, el PNG ya derecho).
	lg.Warn("attachment: could not compress an image, storing it as it came: " + err.Error())
	name := up.Name
	if converted {
		name = renameTo(up.Name, payloadType)
	}
	return storeIntact(ctx, images, name, payloadType, payload, up.Folder)
}

// storeIntact guarda sin tocar. `knownType`, el de los bytes si lo sabemos;
// si no, el que diga image-service.
func storeIntact(ctx context.Context, images *imageservice.Client, name, knownType string, data []byte, folder string) (storedAttachment, error) {
	res, err := images.UploadFile(ctx, name, knownType, data, folder)
	if err != nil {
		return storedAttachment{}, err
	}
	ct := knownType
	if ct == "" {
		ct = res.ContentType
	}
	return storedAttachment{Key: res.Key, FileName: name, ContentType: ct, Bytes: int64(len(data))}, nil
}

var imageExt = map[string]string{
	domain.ImagePNG:  ".png",
	domain.ImageJPEG: ".jpg",
	domain.ImageWebP: ".webp",
}

// renameTo: el mismo nombre con la extensión del tipo. `IMG_0042.JPG` se
// guarda en WebP y se enseña `IMG_0042.webp`.
func renameTo(name, contentType string) string {
	ext, ok := imageExt[contentType]
	if !ok {
		return name
	}
	stem := strings.TrimSuffix(name, path.Ext(name))
	if strings.TrimSpace(stem) == "" {
		stem = "image"
	}
	return stem + ext
}
