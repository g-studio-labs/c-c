package handler

import (
	"archive/zip"
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

const (
	// Slightly above the 30 MB upload limit so valid uploads always inspect.
	maxZipCompressedBytes        int64  = 32 << 20
	maxZipEntries                       = 500
	maxZipTotalUncompressedBytes int64  = 256 << 20
	maxZipEntryBytes             int64  = 32 << 20
	maxZipCompressionRatio       int64  = 100
	// Minimum thresholds avoid false-positive ratio rejections on small repetitive text/CSV files.
	zipEntryRatioThresholdBytes int64 = 256 << 10
	zipTotalRatioThresholdBytes int64 = 1 << 20
	// Empty deflate streams are 2 bytes; a larger compressed stream claiming 0 uncompressed bytes is forged.
	maxEmptyDeflateCompressedBytes uint64 = 16
	maxZipTextPreviewBytes         int64  = 256 << 10
	zipRangeChunkBytes             int64  = 256 << 10
	zipMaxCachedChunks                    = 8
	// Cap total in-flight buffered entry bytes across requests well below GOMEMLIMIT=700MiB.
	maxZipInFlightEntryBytes int64         = 96 << 20
	zipInFlightWaitTimeout   time.Duration = 15 * time.Second
)

type zipLimits struct {
	MaxCompressedBytes        int64
	MaxEntries                int
	MaxTotalUncompressedBytes int64
	MaxEntryBytes             int64
	MaxCompressionRatio       int64
	RatioThresholdBytes       int64
	TotalRatioThresholdBytes  int64
	MaxTextPreviewBytes       int64
}

var defaultZipLimits = zipLimits{
	MaxCompressedBytes:        maxZipCompressedBytes,
	MaxEntries:                maxZipEntries,
	MaxTotalUncompressedBytes: maxZipTotalUncompressedBytes,
	MaxEntryBytes:             maxZipEntryBytes,
	MaxCompressionRatio:       maxZipCompressionRatio,
	RatioThresholdBytes:       zipEntryRatioThresholdBytes,
	TotalRatioThresholdBytes:  zipTotalRatioThresholdBytes,
	MaxTextPreviewBytes:       maxZipTextPreviewBytes,
}

// Bounds concurrent entry buffering so rapid gallery stepping cannot OOM the pod.
type zipMemoryBudget struct {
	mu       sync.Mutex
	capacity int64
	used     int64
	notify   chan struct{}
}

func newZipMemoryBudget(capacity int64) *zipMemoryBudget {
	return &zipMemoryBudget{
		capacity: capacity,
		notify:   make(chan struct{}),
	}
}

func (b *zipMemoryBudget) acquire(ctx context.Context, bytes int64) bool {
	if bytes <= 0 {
		return true
	}
	if bytes > b.capacity {
		return false
	}
	for {
		b.mu.Lock()
		if b.used+bytes <= b.capacity {
			b.used += bytes
			b.mu.Unlock()
			return true
		}
		ch := b.notify
		b.mu.Unlock()

		select {
		case <-ch:
		case <-ctx.Done():
			return false
		}
	}
}

func (b *zipMemoryBudget) release(bytes int64) {
	if bytes <= 0 {
		return
	}
	b.mu.Lock()
	b.used -= bytes
	if b.used < 0 {
		b.used = 0
	}
	close(b.notify)
	b.notify = make(chan struct{})
	b.mu.Unlock()
}

var zipEntryMemory = newZipMemoryBudget(maxZipInFlightEntryBytes)

type zipObjectStore interface {
	Enabled() bool
	Get(ctx context.Context, key string) (*mediastore.Object, error)
	GetRange(ctx context.Context, key, rng string) (*mediastore.Object, error)
}

type ZipEntry struct {
	Index             int    `json:"index"`
	RawPath           string `json:"rawPath"`
	Folder            string `json:"folder"`
	Name              string `json:"name"`
	UncompressedBytes int64  `json:"uncompressedBytes"`
	CompressedBytes   int64  `json:"compressedBytes"`
	Kind              string `json:"kind"`
	ActiveBlocked     bool   `json:"activeBlocked,omitempty"`
	ContentType       string `json:"contentType"`
}

type ZipListing struct {
	FileName          string     `json:"fileName"`
	CompressedBytes   int64      `json:"compressedBytes"`
	UncompressedBytes int64      `json:"uncompressedBytes"`
	EntryCount        int        `json:"entryCount"`
	Entries           []ZipEntry `json:"entries"`
}

type zipRefusalError struct {
	code    string
	message string
}

func (e *zipRefusalError) Error() string { return e.message }

var (
	errZipTooLarge = &zipRefusalError{
		code:    "zip-too-large",
		message: "This ZIP archive exceeds the size limit (32 MB) and cannot be opened in-app.",
	}
	errZipTooManyEntries = &zipRefusalError{
		code:    "zip-too-many-entries",
		message: "This ZIP archive contains more than 500 entries and cannot be opened in-app.",
	}
	errZipUncompressedLimit = &zipRefusalError{
		code:    "zip-uncompressed-limit",
		message: "This ZIP archive exceeds the uncompressed size limit (256 MB) and cannot be opened in-app.",
	}
	errZipRatioLimit = &zipRefusalError{
		code:    "zip-ratio-limit",
		message: "This ZIP archive has an unsafe compression ratio and cannot be opened in-app.",
	}
	errZipSizeMismatch = &zipRefusalError{
		code:    "zip-size-mismatch",
		message: "This ZIP entry expands beyond its declared size and cannot be opened in-app.",
	}
	errZipEncrypted = &zipRefusalError{
		code:    "zip-encrypted",
		message: "This ZIP archive is encrypted and cannot be opened in-app.",
	}
	errZipCorrupt = &zipRefusalError{
		code:    "zip-corrupt",
		message: "This ZIP archive is invalid or corrupted and cannot be opened in-app.",
	}
)

var zipRasterContentTypes = map[string]string{
	".png":  domain.ImagePNG,
	".jpg":  domain.ImageJPEG,
	".jpeg": domain.ImageJPEG,
	".webp": domain.ImageWebP,
	".gif":  "image/gif",
}

var zipActiveSourceExts = map[string]bool{
	".html":  true,
	".htm":   true,
	".svg":   true,
	".js":    true,
	".mjs":   true,
	".cjs":   true,
	".jsx":   true,
	".xhtml": true,
	".xml":   true,
	".xsl":   true,
	".xslt":  true,
}

var zipTextExts = map[string]bool{
	".md": true, ".markdown": true, ".txt": true, ".csv": true, ".tsv": true,
	".json": true, ".log": true, ".yml": true, ".yaml": true, ".toml": true,
	".ini": true, ".conf": true, ".env": true, ".css": true, ".sql": true,
	".go": true, ".ts": true, ".tsx": true, ".py": true, ".rs": true,
	".sh": true, ".rb": true, ".java": true, ".c": true, ".cpp": true, ".h": true,
}

// Active extensions (html, svg, js, xml) stay plain-text-only so browsers never execute them.
func classifyZipEntry(rawName string) (kind string, activeBlocked bool, contentType string) {
	ext := strings.ToLower(rawExt(rawName))
	if ct, ok := zipRasterContentTypes[ext]; ok {
		return "image", false, ct
	}
	if ext == ".pdf" {
		return "pdf", false, "application/pdf"
	}
	if zipActiveSourceExts[ext] {
		return "text", true, "text/plain; charset=utf-8"
	}
	if zipTextExts[ext] {
		return "text", false, "text/plain; charset=utf-8"
	}
	return "binary", false, "application/octet-stream"
}

// Shared normalization for extension checks and download names so replaced control chars and trailing Unicode space/dots cannot diverge.
func normalizeZipEntryName(raw string) string {
	_, name := splitRawZipPath(raw)
	replaced := strings.NewReplacer("\"", "_", "\r", "_", "\n", "_", "\x00", "_").Replace(name)
	return strings.TrimRightFunc(replaced, func(r rune) bool {
		return r == '.' || unicode.IsSpace(r)
	})
}

func rawExt(raw string) string {
	normalized := normalizeZipEntryName(raw)
	dot := strings.LastIndexByte(normalized, '.')
	if dot < 0 {
		return ""
	}
	return normalized[dot:]
}

// Keep raw header paths literal without cleaning `..` or leading slashes.
func splitRawZipPath(raw string) (folder, name string) {
	idx := strings.LastIndexAny(raw, `/\`)
	if idx < 0 {
		return "", raw
	}
	return raw[:idx], raw[idx+1:]
}

func safeZipDownloadName(raw string) string {
	cleaned := normalizeZipEntryName(raw)
	cleaned = strings.TrimLeftFunc(cleaned, func(r rune) bool {
		return r == '.' || unicode.IsSpace(r)
	})
	if cleaned == "" {
		return "file"
	}
	return cleaned
}

func serveZipListing(w http.ResponseWriter, r *http.Request, store zipObjectStore, key, fileName string, limits zipLimits) {
	if store == nil || !store.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachment storage unavailable", "store-disabled")
		return
	}
	if key == "" {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "no-key")
		return
	}

	zr, size, err := openZipReader(r.Context(), store, key, limits)
	if err != nil {
		sendZipError(w, err)
		return
	}

	listing, err := buildZipListing(zr, fileName, size, limits)
	if err != nil {
		sendZipError(w, err)
		return
	}

	w.Header().Set("Cache-Control", "private, no-store")
	SendResult(w, http.StatusOK, domain.APIResponse[*ZipListing]{Success: true, Data: listing})
}

func serveZipEntry(w http.ResponseWriter, r *http.Request, store zipObjectStore, key string, limits zipLimits) {
	serveZipEntryWithBudget(w, r, store, key, limits, zipEntryMemory)
}

func serveZipEntryWithBudget(w http.ResponseWriter, r *http.Request, store zipObjectStore, key string, limits zipLimits, budget *zipMemoryBudget) {
	if store == nil || !store.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachment storage unavailable", "store-disabled")
		return
	}
	if key == "" {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "no-key")
		return
	}

	idxStr := r.URL.Query().Get("index")
	idx, err := strconv.Atoi(idxStr)
	if err != nil || idx < 0 {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid entry index", "invalid-index")
		return
	}

	zr, size, err := openZipReader(r.Context(), store, key, limits)
	if err != nil {
		sendZipError(w, err)
		return
	}

	if _, err := buildZipListing(zr, "", size, limits); err != nil {
		sendZipError(w, err)
		return
	}
	if idx >= len(zr.File) {
		SendErrorResponse(w, http.StatusNotFound, "Entry not found", "not-found")
		return
	}

	f := zr.File[idx]
	if f.FileInfo().IsDir() {
		SendErrorResponse(w, http.StatusNotFound, "Entry not found", "not-found")
		return
	}
	if f.Flags&0x1 != 0 {
		sendZipError(w, errZipEncrypted)
		return
	}

	download := r.URL.Query().Get("download") == "1"
	preview := r.URL.Query().Get("preview") == "1"
	kind, _, _ := classifyZipEntry(f.Name)
	safeName := safeZipDownloadName(f.Name)
	readCap := entryReadCap(f, limits)

	isTextPreview := preview && kind == "text" && limits.MaxTextPreviewBytes > 0 && readCap > limits.MaxTextPreviewBytes
	reserve := readCap + 1
	if isTextPreview {
		reserve = limits.MaxTextPreviewBytes
	}

	if budget != nil {
		waitCtx, cancel := context.WithTimeout(r.Context(), zipInFlightWaitTimeout)
		defer cancel()
		if !budget.acquire(waitCtx, reserve) {
			SendErrorResponse(w, http.StatusServiceUnavailable, "Too many archive extractions in progress", "zip-busy")
			return
		}
		defer budget.release(reserve)
	}

	rc, err := f.Open()
	if err != nil {
		sendZipError(w, errZipCorrupt)
		return
	}
	defer rc.Close()

	if isTextPreview {
		buf := make([]byte, limits.MaxTextPreviewBytes)
		_, readErr := io.ReadFull(rc, buf)
		// readCap > MaxTextPreviewBytes guarantees a valid entry has >256 KB; early EOF means forged metadata.
		if readErr != nil {
			if errors.Is(readErr, zip.ErrFormat) || readErr == io.EOF || readErr == io.ErrUnexpectedEOF {
				sendZipError(w, errZipSizeMismatch)
				return
			}
			sendZipError(w, errZipCorrupt)
			return
		}
		payload := trimInvalidUTF8Tail(buf)
		w.Header().Set("Cache-Control", "private, no-store")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		writeZipPayload(w, "text/plain; charset=utf-8", fmt.Sprintf("inline; filename=%q", safeName), "default-src 'none'; sandbox", payload)
		return
	}

	// Read up to readCap+1 in bounded steps before committing 200 OK so forged headers fail with 422 without slice-doubling past MaxEntryBytes.
	data, readErr := readBoundedExact(rc, readCap)
	if readErr != nil {
		if errors.Is(readErr, zip.ErrFormat) {
			sendZipError(w, errZipSizeMismatch)
			return
		}
		sendZipError(w, errZipCorrupt)
		return
	}
	if int64(len(data)) > readCap {
		sendZipError(w, errZipSizeMismatch)
		return
	}

	peek := data
	if len(peek) > 512 {
		peek = peek[:512]
	}

	w.Header().Set("Cache-Control", "private, no-store")
	w.Header().Set("X-Content-Type-Options", "nosniff")

	if download || kind == "binary" {
		writeZipPayload(w, "application/octet-stream", fmt.Sprintf("attachment; filename=%q", safeName), "default-src 'none'; sandbox", data)
		return
	}

	switch kind {
	case "text":
		writeZipPayload(w, "text/plain; charset=utf-8", fmt.Sprintf("inline; filename=%q", safeName), "default-src 'none'; sandbox", data)
	case "image":
		ct := verifyRasterBytes(peek)
		if ct == "" {
			// Disguised HTML/SVG polyglots named .png must never be served inline as images.
			writeZipPayload(w, "application/octet-stream", fmt.Sprintf("attachment; filename=%q", safeName), "default-src 'none'; sandbox", data)
			return
		}
		setFileHeaders(w, ct, safeName)
		w.Header().Set("Content-Length", strconv.Itoa(len(data)))
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write(data)
	case "pdf":
		if !bytes.HasPrefix(peek, []byte("%PDF-")) && http.DetectContentType(peek) != "application/pdf" {
			writeZipPayload(w, "application/octet-stream", fmt.Sprintf("attachment; filename=%q", safeName), "default-src 'none'; sandbox", data)
			return
		}
		setFileHeaders(w, "application/pdf", safeName)
		w.Header().Set("Content-Length", strconv.Itoa(len(data)))
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write(data)
	}
}

// Grows the buffer up to maxBytes+1 without io.ReadAll's unbounded capacity doubling past maxBytes.
func readBoundedExact(r io.Reader, maxBytes int64) ([]byte, error) {
	capLimit := int(maxBytes) + 1
	initCap := capLimit
	if initCap > 64<<10 {
		initCap = 64 << 10
	}
	buf := make([]byte, 0, initCap)
	for {
		if len(buf) == cap(buf) {
			if cap(buf) >= capLimit {
				return buf, nil
			}
			nextCap := cap(buf) * 2
			if nextCap > capLimit {
				nextCap = capLimit
			}
			grown := make([]byte, len(buf), nextCap)
			copy(grown, buf)
			buf = grown
		}
		n, err := r.Read(buf[len(buf):cap(buf)])
		buf = buf[:len(buf)+n]
		if err != nil {
			if err == io.EOF {
				return buf, nil
			}
			return buf, err
		}
	}
}

func writeZipPayload(w http.ResponseWriter, contentType, disposition, csp string, data []byte) {
	w.Header().Set("Content-Type", contentType)
	w.Header().Set("Content-Disposition", disposition)
	w.Header().Set("Content-Security-Policy", csp)
	w.Header().Set("Content-Length", strconv.Itoa(len(data)))
	w.WriteHeader(http.StatusOK)
	_, _ = w.Write(data)
}

func verifyRasterBytes(peek []byte) string {
	if len(peek) == 0 {
		return ""
	}
	trimmed := strings.ToLower(strings.TrimSpace(string(peek)))
	if strings.HasPrefix(trimmed, "<svg") || strings.HasPrefix(trimmed, "<?xml") ||
		strings.HasPrefix(trimmed, "<!doctype") || strings.HasPrefix(trimmed, "<html") {
		return ""
	}
	if sniffed := domain.SniffImage(peek); sniffed != "" && sniffed != domain.ImageHEIC {
		return sniffed
	}
	if http.DetectContentType(peek) == "image/gif" {
		return "image/gif"
	}
	return ""
}

// Central Directory UncompressedSize64 is mandatory in valid ZIPs; never grant ratio headroom when it is 0.
func entryReadCap(f *zip.File, limits zipLimits) int64 {
	if f.UncompressedSize64 > uint64(limits.MaxEntryBytes) {
		return limits.MaxEntryBytes
	}
	return int64(f.UncompressedSize64)
}

func trimInvalidUTF8Tail(b []byte) []byte {
	// Stepping back up to 3 bytes avoids splitting a multi-byte UTF-8 rune at the preview cap.
	for i := 0; i < 3 && len(b) > 0; i++ {
		if utf8.Valid(b) {
			return b
		}
		b = b[:len(b)-1]
	}
	return b
}

func buildZipListing(zr *zip.Reader, fileName string, compressedSize int64, limits zipLimits) (*ZipListing, error) {
	if len(zr.File) > limits.MaxEntries {
		return nil, errZipTooManyEntries
	}

	var totalUncompressed int64
	var totalCompressed int64
	entries := make([]ZipEntry, 0, len(zr.File))

	for idx, f := range zr.File {
		if f.UncompressedSize64 > uint64(limits.MaxEntryBytes) || f.UncompressedSize64 > uint64(limits.MaxTotalUncompressedBytes) {
			return nil, errZipUncompressedLimit
		}
		uncomp := int64(f.UncompressedSize64)
		if totalUncompressed > limits.MaxTotalUncompressedBytes-uncomp {
			return nil, errZipUncompressedLimit
		}
		totalUncompressed += uncomp

		if compressedSize < 0 || f.CompressedSize64 > uint64(compressedSize) || f.CompressedSize64 > uint64(math.MaxInt64) {
			return nil, errZipCorrupt
		}
		comp := int64(f.CompressedSize64)
		if comp > math.MaxInt64-totalCompressed {
			return nil, errZipCorrupt
		}
		totalCompressed += comp

		if !f.FileInfo().IsDir() && f.Method == zip.Store && f.CompressedSize64 != f.UncompressedSize64 {
			return nil, errZipSizeMismatch
		}
		if !f.FileInfo().IsDir() && f.UncompressedSize64 == 0 && f.Method != zip.Store && f.CompressedSize64 > maxEmptyDeflateCompressedBytes {
			return nil, errZipSizeMismatch
		}

		if uncomp > limits.RatioThresholdBytes {
			if comp == 0 || uncomp/comp > limits.MaxCompressionRatio {
				return nil, errZipRatioLimit
			}
		}

		if f.FileInfo().IsDir() {
			continue
		}
		if f.Flags&0x1 != 0 {
			return nil, errZipEncrypted
		}

		folder, name := splitRawZipPath(f.Name)
		kind, activeBlocked, ct := classifyZipEntry(f.Name)
		entries = append(entries, ZipEntry{
			Index:             idx,
			RawPath:           f.Name,
			Folder:            folder,
			Name:              name,
			UncompressedBytes: uncomp,
			CompressedBytes:   comp,
			Kind:              kind,
			ActiveBlocked:     activeBlocked,
			ContentType:       ct,
		})
	}

	// Bound denominator by min(totalCompressed, compressedSize) so neither outer junk nor forged directory compressed sizes dilute the ratio.
	if totalUncompressed > limits.TotalRatioThresholdBytes {
		denom := totalCompressed
		if compressedSize < denom {
			denom = compressedSize
		}
		if denom <= 0 || totalUncompressed/denom > limits.MaxCompressionRatio {
			return nil, errZipRatioLimit
		}
	}

	return &ZipListing{
		FileName:          fileName,
		CompressedBytes:   compressedSize,
		UncompressedBytes: totalUncompressed,
		EntryCount:        len(entries),
		Entries:           entries,
	}, nil
}

func sendZipError(w http.ResponseWriter, err error) {
	var ref *zipRefusalError
	if errors.As(err, &ref) {
		SendErrorResponse(w, http.StatusUnprocessableEntity, ref.message, ref.code)
		return
	}
	SendErrorResponse(w, http.StatusBadGateway, "Failed to read attachment", err.Error())
}

func openZipReader(ctx context.Context, store zipObjectStore, key string, limits zipLimits) (*zip.Reader, int64, error) {
	ra, size, err := openZipReaderAt(ctx, store, key, limits)
	if err != nil {
		return nil, 0, err
	}
	zr, err := zip.NewReader(ra, size)
	if err != nil {
		return nil, 0, errZipCorrupt
	}
	return zr, size, nil
}

func openZipReaderAt(ctx context.Context, store zipObjectStore, key string, limits zipLimits) (io.ReaderAt, int64, error) {
	probeEnd := zipRangeChunkBytes - 1
	if limits.MaxCompressedBytes > 0 && limits.MaxCompressedBytes < probeEnd {
		probeEnd = limits.MaxCompressedBytes
	}
	obj, err := store.GetRange(ctx, key, fmt.Sprintf("bytes=0-%d", probeEnd))
	if err == nil && obj != nil {
		data, readErr := io.ReadAll(io.LimitReader(obj.Body, limits.MaxCompressedBytes+1))
		_ = obj.Body.Close()
		if readErr != nil {
			return nil, 0, readErr
		}
		if totalSize, ok := parseTotalFromContentRange(obj.ContentRange); ok {
			if totalSize > limits.MaxCompressedBytes {
				return nil, 0, errZipTooLarge
			}
			if int64(len(data)) >= totalSize {
				return bytes.NewReader(data[:totalSize]), totalSize, nil
			}
			return newS3RangeReaderAt(ctx, store, key, totalSize, limits.MaxCompressedBytes, data), totalSize, nil
		}
		if obj.Size > limits.MaxCompressedBytes || int64(len(data)) > limits.MaxCompressedBytes {
			return nil, 0, errZipTooLarge
		}
		return bytes.NewReader(data), int64(len(data)), nil
	}
	if obj != nil && obj.Body != nil {
		_ = obj.Body.Close()
	}

	full, getErr := store.Get(ctx, key)
	if getErr != nil {
		return nil, 0, getErr
	}
	defer full.Body.Close()
	if full.Size > limits.MaxCompressedBytes {
		return nil, 0, errZipTooLarge
	}
	data, readErr := io.ReadAll(io.LimitReader(full.Body, limits.MaxCompressedBytes+1))
	if readErr != nil {
		return nil, 0, readErr
	}
	if int64(len(data)) > limits.MaxCompressedBytes {
		return nil, 0, errZipTooLarge
	}
	return bytes.NewReader(data), int64(len(data)), nil
}

func parseTotalFromContentRange(cr string) (int64, bool) {
	slash := strings.LastIndexByte(cr, '/')
	if slash < 0 {
		return 0, false
	}
	totalStr := strings.TrimSpace(cr[slash+1:])
	if totalStr == "" || totalStr == "*" {
		return 0, false
	}
	total, err := strconv.ParseInt(totalStr, 10, 64)
	if err != nil || total < 0 {
		return 0, false
	}
	return total, true
}

// Streams Central Directory and single entries via bounded S3 range chunks so listing does not download the full archive.
type s3RangeReaderAt struct {
	ctx        context.Context
	store      zipObjectStore
	key        string
	size       int64
	maxFetch   int64
	fetched    int64
	chunks     map[int64][]byte
	chunkOrder []int64
}

func newS3RangeReaderAt(ctx context.Context, store zipObjectStore, key string, size, maxCompressed int64, firstChunk []byte) *s3RangeReaderAt {
	r := &s3RangeReaderAt{
		ctx:      ctx,
		store:    store,
		key:      key,
		size:     size,
		maxFetch: maxCompressed + (2 << 20),
		chunks:   make(map[int64][]byte),
	}
	if len(firstChunk) > 0 {
		r.fetched += int64(len(firstChunk))
		r.putChunk(0, firstChunk)
	}
	return r
}

func (r *s3RangeReaderAt) putChunk(idx int64, data []byte) {
	if _, exists := r.chunks[idx]; exists {
		r.chunks[idx] = data
		return
	}
	if len(r.chunkOrder) >= zipMaxCachedChunks {
		oldest := r.chunkOrder[0]
		r.chunkOrder = r.chunkOrder[1:]
		delete(r.chunks, oldest)
	}
	r.chunks[idx] = data
	r.chunkOrder = append(r.chunkOrder, idx)
}

func (r *s3RangeReaderAt) ReadAt(p []byte, off int64) (int, error) {
	if off < 0 {
		return 0, errors.New("negative offset")
	}
	if off >= r.size {
		return 0, io.EOF
	}
	want := len(p)
	if int64(want) > r.size-off {
		want = int(r.size - off)
	}
	copied := 0
	for copied < want {
		pos := off + int64(copied)
		chunkIdx := pos / zipRangeChunkBytes
		chunk, err := r.loadChunk(chunkIdx)
		if err != nil {
			return copied, err
		}
		inChunk := int(pos % zipRangeChunkBytes)
		if inChunk >= len(chunk) {
			return copied, io.EOF
		}
		n := copy(p[copied:want], chunk[inChunk:])
		copied += n
	}
	if copied < len(p) {
		return copied, io.EOF
	}
	return copied, nil
}

func (r *s3RangeReaderAt) loadChunk(chunkIdx int64) ([]byte, error) {
	if c, ok := r.chunks[chunkIdx]; ok {
		return c, nil
	}
	start := chunkIdx * zipRangeChunkBytes
	end := start + zipRangeChunkBytes - 1
	if end >= r.size {
		end = r.size - 1
	}
	expected := end - start + 1
	if r.fetched+expected > r.maxFetch {
		return nil, errZipTooLarge
	}
	obj, err := r.store.GetRange(r.ctx, r.key, fmt.Sprintf("bytes=%d-%d", start, end))
	if err != nil {
		return nil, err
	}
	defer obj.Body.Close()
	data, err := io.ReadAll(io.LimitReader(obj.Body, expected+1))
	if err != nil {
		return nil, err
	}
	if int64(len(data)) > expected {
		// In-memory test stores without Range support may return the whole buffer.
		if int64(len(data)) == r.size {
			slice := data[start : end+1]
			r.fetched += int64(len(slice))
			r.putChunk(chunkIdx, slice)
			return slice, nil
		}
		data = data[:expected]
	}
	r.fetched += int64(len(data))
	r.putChunk(chunkIdx, data)
	return data, nil
}
