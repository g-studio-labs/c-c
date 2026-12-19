package handler

import (
	"bytes"
	"context"
	"errors"
	"io"
	"net/http"
	"path"
	"strings"

	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/adapters/imageservice"
	"github.com/guz-studio/cac/backend/internal/adapters/mediacore"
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

// ImageCompressor compresses images via media-core.
type ImageCompressor interface {
	Enabled() bool
	Encoding() mediacore.Encoding
	Image(ctx context.Context, file io.Reader, opts mediacore.ImageOptions) (*mediacore.ImageResult, error)
}

// ObjectPutter writes uploaded attachment bytes to S3.
type ObjectPutter interface {
	Enabled() bool
	Put(ctx context.Context, key, contentType string, data []byte) error
}

// attachmentUpload: un fichero tal como llegó.
type attachmentUpload struct {
	// Name: el nombre que le puso quien lo sube; se enseña, con la extensión
	// de lo que se guarda.
	Name   string
	Data   []byte
	Folder string
	// Untrusted: uploaded via a public share link (command-and-control-577). An
	// image that media-core rejects is never stored raw because it may be a
	// polyglot with a PNG header.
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

// errImageUnreadable is returned when an untrusted photo from a public link is
// rejected by media-core.
var errImageUnreadable = errors.New("the image could not be read")

func buildAttachmentKey(folder, ext string) string {
	prefix := strings.TrimRight(folder, "/")
	ext = strings.TrimPrefix(strings.ToLower(strings.TrimSpace(ext)), ".")
	name := uuid.NewString()
	if ext != "" {
		name += "." + ext
	}
	if prefix == "" {
		return name
	}
	return prefix + "/" + name
}

func storeAttachment(ctx context.Context, media ImageCompressor, store ObjectPutter, up attachmentUpload) (storedAttachment, error) {
	if store == nil || !store.Enabled() {
		return storedAttachment{}, errors.New("attachment storage unavailable")
	}

	kind := domain.SniffImage(up.Data)
	if kind == "" {
		return storeIntact(ctx, store, up.Name, "", up.Data, up.Folder)
	}

	if kind == domain.ImageHEIC {
		return storeIntact(ctx, store, up.Name, kind, up.Data, up.Folder)
	}

	enc := mediacore.DefaultEncoding
	if media != nil {
		enc = media.Encoding()
	}
	payload, payloadType, converted := imageservice.Prepare(ctx, up.Data, kind, enc.MaxWidth)

	if media != nil && media.Enabled() {
		res, err := media.Image(ctx, bytes.NewReader(payload), mediacore.ImageOptions{
			Quality:  enc.Quality,
			MaxWidth: enc.MaxWidth,
			Format:   "webp",
		})
		if err == nil {
			ext := res.Extension
			if ext == "" {
				ext = "webp"
			}
			ct := res.MIME
			if ct == "" {
				ct = domain.ImageWebP
			}
			key := buildAttachmentKey(up.Folder, ext)
			if putErr := store.Put(ctx, key, ct, res.Data); putErr != nil {
				return storedAttachment{}, putErr
			}
			return storedAttachment{
				Key: key, FileName: renameTo(up.Name, ct), ContentType: ct,
				Bytes: int64(len(res.Data)), Compressed: true,
			}, nil
		}
		if up.Untrusted && mediacore.Refused(err) {
			lg.Warn("attachment: media-core refused an image from a public link: " + err.Error())
			return storedAttachment{}, errImageUnreadable
		}
		lg.Warn("attachment: could not compress an image, storing it as it came: " + err.Error())
	} else {
		lg.Warn("attachment: media-core disabled, storing image without re-encoding")
	}

	// Keep the upload when compression is disabled or temporarily unavailable
	// (using the upright PNG if EXIF orientation was corrected).
	name := up.Name
	if converted {
		name = renameTo(up.Name, payloadType)
	}
	return storeIntact(ctx, store, name, payloadType, payload, up.Folder)
}

func storeIntact(ctx context.Context, store ObjectPutter, name, knownType string, data []byte, folder string) (storedAttachment, error) {
	ct := knownType
	if ct == "" {
		ct = http.DetectContentType(data)
	}
	key := buildAttachmentKey(folder, path.Ext(name))
	if err := store.Put(ctx, key, ct, data); err != nil {
		return storedAttachment{}, err
	}
	return storedAttachment{Key: key, FileName: name, ContentType: ct, Bytes: int64(len(data))}, nil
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
