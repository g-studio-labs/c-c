package handler

import (
	"archive/zip"
	"bytes"
	"compress/flate"
	"context"
	"crypto/rand"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

type memoryZipStore struct {
	data       []byte
	rangeCalls int
	getCalls   int
	noRange    bool
}

func (m *memoryZipStore) Enabled() bool { return true }

func (m *memoryZipStore) Get(_ context.Context, _ string) (*mediastore.Object, error) {
	m.getCalls++
	return &mediastore.Object{
		Body: io.NopCloser(bytes.NewReader(m.data)),
		Size: int64(len(m.data)),
	}, nil
}

func (m *memoryZipStore) GetRange(_ context.Context, _ string, rng string) (*mediastore.Object, error) {
	m.rangeCalls++
	if m.noRange {
		return nil, io.EOF
	}
	spec := strings.TrimPrefix(rng, "bytes=")
	parts := strings.SplitN(spec, "-", 2)
	if len(parts) != 2 {
		return nil, io.EOF
	}
	var start, end int64
	_, _ = fmt.Sscanf(parts[0], "%d", &start)
	_, _ = fmt.Sscanf(parts[1], "%d", &end)
	total := int64(len(m.data))
	if start >= total {
		return nil, io.EOF
	}
	if end >= total {
		end = total - 1
	}
	slice := m.data[start : end+1]
	return &mediastore.Object{
		Body:         io.NopCloser(bytes.NewReader(slice)),
		Size:         int64(len(slice)),
		ContentRange: fmt.Sprintf("bytes %d-%d/%d", start, end, total),
	}, nil
}

type zipFixtureEntry struct {
	name  string
	body  []byte
	dir   bool
	store bool
}

func buildZipBytes(t *testing.T, entries []zipFixtureEntry) []byte {
	t.Helper()
	var buf bytes.Buffer
	zw := zip.NewWriter(&buf)
	for _, e := range entries {
		if e.dir {
			_, err := zw.Create(strings.TrimSuffix(e.name, "/") + "/")
			if err != nil {
				t.Fatal(err)
			}
			continue
		}
		hdr := &zip.FileHeader{
			Name:   e.name,
			Method: zip.Deflate,
		}
		if e.store {
			hdr.Method = zip.Store
		}
		w, err := zw.CreateHeader(hdr)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := w.Write(e.body); err != nil {
			t.Fatal(err)
		}
	}
	if err := zw.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

// Rewrites 32-bit uncompressed size in both local and central headers so tests can simulate forged metadata.
func spoofZipUncompressedSize(raw []byte, size uint32) []byte {
	out := append([]byte(nil), raw...)
	for i := 0; i < len(out)-30; i++ {
		if bytes.Equal(out[i:i+4], []byte("PK\x03\x04")) {
			binary.LittleEndian.PutUint32(out[i+22:i+26], size)
		}
		if bytes.Equal(out[i:i+4], []byte("PK\x01\x02")) {
			binary.LittleEndian.PutUint32(out[i+24:i+28], size)
		}
	}
	return out
}

// Rewrites 32-bit compressed size on the first matching central directory entry.
func spoofFirstCentralCompressedSize(raw []byte, size uint32) []byte {
	out := append([]byte(nil), raw...)
	for i := 0; i < len(out)-30; i++ {
		if bytes.Equal(out[i:i+4], []byte("PK\x01\x02")) {
			binary.LittleEndian.PutUint32(out[i+20:i+24], size)
			break
		}
	}
	return out
}

// Flips a bit in the central directory CRC32 to simulate a corrupted entry payload.
func corruptFirstCentralCRC32(raw []byte) []byte {
	out := append([]byte(nil), raw...)
	for i := 0; i < len(out)-30; i++ {
		if bytes.Equal(out[i:i+4], []byte("PK\x01\x02")) {
			out[i+16] ^= 0xff
			break
		}
		if bytes.Equal(out[i:i+4], []byte("PK\x03\x04")) {
			out[i+14] ^= 0xff
		}
		if bytes.Equal(out[i:i+4], []byte("PK\x07\x08")) {
			out[i+4] ^= 0xff
		}
	}
	return out
}

var tinyPNG = []byte{0x89, 'P', 'N', 'G', '\r', '\n', 0x1a, '\n', 0, 0, 0, 0}

func TestZipListing90ImagesAndRangeReader(t *testing.T) {
	entries := make([]zipFixtureEntry, 0, 92)
	entries = append(entries, zipFixtureEntry{name: "screenshots", dir: true})
	// Exceeds one 256 KB range chunk so listing proves it uses range reads without fetching the full archive.
	pad := bytes.Repeat([]byte{0x89, 'P', 'N', 'G', '\r', '\n', 0x1a, '\n', 1, 2, 3, 4}, 350)
	for i := 0; i < 90; i++ {
		entries = append(entries, zipFixtureEntry{
			name: fmt.Sprintf("screenshots/shot-%02d.png", i+1),
			body: pad,
		})
	}
	rawZip := buildZipBytes(t, entries)
	store := &memoryZipStore{data: rawZip}

	req := httptest.NewRequest(http.MethodGet, "/api/v1/dm/c1/attachments/a1/zip", nil)
	rec := httptest.NewRecorder()
	serveZipListing(rec, req, store, "dm/c1/a1.zip", "captures.zip", defaultZipLimits)

	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, body = %s", rec.Code, rec.Body.String())
	}
	var resp domain.APIResponse[ZipListing]
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatal(err)
	}
	if resp.Data.EntryCount != 90 || len(resp.Data.Entries) != 90 {
		t.Fatalf("expected 90 image entries, got %d", resp.Data.EntryCount)
	}
	first := resp.Data.Entries[0]
	if first.Folder != "screenshots" || first.Name != "shot-01.png" || first.Kind != "image" || first.ActiveBlocked {
		t.Fatalf("unexpected first entry: %+v", first)
	}
	if store.getCalls != 0 {
		t.Fatalf("expected range reads only, got %d full Get calls", store.getCalls)
	}

	// Stream a single screenshot from the middle by entry index.
	entryReq := httptest.NewRequest(http.MethodGet, fmt.Sprintf("/api/v1/dm/c1/attachments/a1/zip/entry?index=%d", resp.Data.Entries[45].Index), nil)
	entryRec := httptest.NewRecorder()
	serveZipEntry(entryRec, entryReq, store, "dm/c1/a1.zip", defaultZipLimits)
	if entryRec.Code != http.StatusOK {
		t.Fatalf("entry status = %d, body = %s", entryRec.Code, entryRec.Body.String())
	}
	if entryRec.Header().Get("Content-Type") != "image/png" {
		t.Fatalf("content-type = %q", entryRec.Header().Get("Content-Type"))
	}
	if !strings.Contains(entryRec.Header().Get("Content-Security-Policy"), "sandbox") {
		t.Fatalf("missing sandbox CSP: %q", entryRec.Header().Get("Content-Security-Policy"))
	}
	if !bytes.Equal(entryRec.Body.Bytes(), pad) {
		t.Fatalf("extracted entry bytes mismatch (got %d, want %d)", entryRec.Body.Len(), len(pad))
	}
}

func TestZipBlocksActiveContentAndPolyglots(t *testing.T) {
	rawZip := buildZipBytes(t, []zipFixtureEntry{
		{name: "index.html", body: []byte("<html><script>alert(1)</script></html>")},
		{name: "icon.svg", body: []byte(`<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"></svg>`)},
		{name: "app.js", body: []byte("fetch('/api/v1/auth/me')")},
		{name: "fake.png", body: []byte("<svg onload=alert(1)></svg>")},
		{name: "doc.pdf", body: []byte("%PDF-1.4\n%test")},
		{name: "notes.md", body: []byte("# Hello\n")},
		{name: "evil.html ", body: []byte("<script>alert(2)</script>")},
		{name: "evil.SVG.", body: []byte("<svg onload=alert(2)></svg>")},
		{name: "evil.html\u00a0", body: []byte("<script>alert(3)</script>")},
		{name: "evil.SVG.\u00a0", body: []byte("<svg onload=alert(3)></svg>")},
		{name: "evil.html\"", body: []byte("<script>alert(4)</script>")},
		{name: "evil.ht\x00ml", body: []byte("<script>alert(5)</script>")},
	})
	store := &memoryZipStore{data: rawZip}

	rec := httptest.NewRecorder()
	serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "mix.zip", defaultZipLimits)
	if rec.Code != http.StatusOK {
		t.Fatalf("listing status = %d", rec.Code)
	}
	var resp domain.APIResponse[ZipListing]
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatal(err)
	}
	for _, idx := range []int{0, 1, 2, 6, 7, 8, 9} {
		e := resp.Data.Entries[idx]
		if e.Kind != "text" || !e.ActiveBlocked {
			t.Fatalf("expected activeBlocked text for %q, got %+v", e.Name, e)
		}
	}

	// Active files (including trailing-dot and Unicode whitespace variants) must never be served with executable MIME types.
	for _, idx := range []int{0, 1, 2, 6, 7, 8, 9} {
		er := httptest.NewRecorder()
		serveZipEntry(er, httptest.NewRequest(http.MethodGet, fmt.Sprintf("/zip/entry?index=%d", idx), nil), store, "k", defaultZipLimits)
		if er.Code != http.StatusOK {
			t.Fatalf("entry %d status = %d", idx, er.Code)
		}
		if ct := er.Header().Get("Content-Type"); ct != "text/plain; charset=utf-8" {
			t.Fatalf("entry %d served as %q instead of text/plain", idx, ct)
		}
		if er.Header().Get("X-Content-Type-Options") != "nosniff" {
			t.Fatalf("entry %d missing nosniff", idx)
		}
		if !strings.Contains(er.Header().Get("Content-Security-Policy"), "sandbox") {
			t.Fatalf("entry %d missing sandbox CSP", idx)
		}
	}

	// Obfuscated control chars/quotes are replaced with '_' in both classification and download names, never becoming .html.
	for idx, wantName := range map[int]string{10: "evil.html_", 11: "evil.ht_ml"} {
		e := resp.Data.Entries[idx]
		if e.Kind != "binary" || e.ActiveBlocked {
			t.Fatalf("expected binary for %q, got %+v", e.Name, e)
		}
		er := httptest.NewRecorder()
		serveZipEntry(er, httptest.NewRequest(http.MethodGet, fmt.Sprintf("/zip/entry?index=%d&download=1", idx), nil), store, "k", defaultZipLimits)
		if er.Header().Get("Content-Disposition") != fmt.Sprintf("attachment; filename=%q", wantName) {
			t.Fatalf("obfuscated disposition = %q, want %q", er.Header().Get("Content-Disposition"), wantName)
		}
	}

	// An SVG disguised with a .png extension must be forced to binary download instead of inline image.
	poly := httptest.NewRecorder()
	serveZipEntry(poly, httptest.NewRequest(http.MethodGet, "/zip/entry?index=3", nil), store, "k", defaultZipLimits)
	if poly.Header().Get("Content-Type") != "application/octet-stream" {
		t.Fatalf("polyglot served as %q", poly.Header().Get("Content-Type"))
	}
	if !strings.HasPrefix(poly.Header().Get("Content-Disposition"), "attachment;") {
		t.Fatalf("polyglot disposition = %q", poly.Header().Get("Content-Disposition"))
	}

	// Single-file explicit download uses attachment disposition and octet-stream.
	dl := httptest.NewRecorder()
	serveZipEntry(dl, httptest.NewRequest(http.MethodGet, "/zip/entry?index=5&download=1", nil), store, "k", defaultZipLimits)
	if dl.Header().Get("Content-Type") != "application/octet-stream" {
		t.Fatalf("download ct = %q", dl.Header().Get("Content-Type"))
	}
	if dl.Header().Get("Content-Disposition") != `attachment; filename="notes.md"` {
		t.Fatalf("download disposition = %q", dl.Header().Get("Content-Disposition"))
	}

	// Trailing dots and Unicode spaces are stripped together so download filenames never preserve trailing dots.
	for idx, wantName := range map[int]string{7: "evil.SVG", 8: "evil.html", 9: "evil.SVG"} {
		dlTrail := httptest.NewRecorder()
		serveZipEntry(dlTrail, httptest.NewRequest(http.MethodGet, fmt.Sprintf("/zip/entry?index=%d&download=1", idx), nil), store, "k", defaultZipLimits)
		if dlTrail.Header().Get("Content-Disposition") != fmt.Sprintf("attachment; filename=%q", wantName) {
			t.Fatalf("trailing dot/space disposition = %q, want %q", dlTrail.Header().Get("Content-Disposition"), wantName)
		}
	}
}

func TestZipPreservesLiteralTraversalPaths(t *testing.T) {
	rawZip := buildZipBytes(t, []zipFixtureEntry{
		{name: "../../etc/passwd", body: []byte("root:x:0:0")},
		{name: "/abs/secret.txt", body: []byte("abs")},
	})
	store := &memoryZipStore{data: rawZip}

	rec := httptest.NewRecorder()
	serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "trav.zip", defaultZipLimits)
	var resp domain.APIResponse[ZipListing]
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatal(err)
	}
	e0 := resp.Data.Entries[0]
	if e0.RawPath != "../../etc/passwd" || e0.Folder != "../../etc" || e0.Name != "passwd" {
		t.Fatalf("traversal path mutated: %+v", e0)
	}
	e1 := resp.Data.Entries[1]
	if e1.RawPath != "/abs/secret.txt" || e1.Folder != "/abs" || e1.Name != "secret.txt" {
		t.Fatalf("absolute path mutated: %+v", e1)
	}

	// Disk downloads must sanitize the filename to its safe basename only.
	dl := httptest.NewRecorder()
	serveZipEntry(dl, httptest.NewRequest(http.MethodGet, "/zip/entry?index=0&download=1", nil), store, "k", defaultZipLimits)
	if dl.Header().Get("Content-Disposition") != `attachment; filename="passwd"` {
		t.Fatalf("unsafe Content-Disposition: %q", dl.Header().Get("Content-Disposition"))
	}
}

func TestZipBombAndLimitGuards(t *testing.T) {
	t.Run("too many entries", func(t *testing.T) {
		entries := make([]zipFixtureEntry, 5)
		for i := range entries {
			entries[i] = zipFixtureEntry{name: fmt.Sprintf("f%d.txt", i), body: []byte("a")}
		}
		limits := defaultZipLimits
		limits.MaxEntries = 4
		store := &memoryZipStore{data: buildZipBytes(t, entries)}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "many.zip", limits)
		assertZipRefusal(t, rec, "zip-too-many-entries")
	})

	t.Run("compressed size exceeds cap before full download", func(t *testing.T) {
		limits := defaultZipLimits
		limits.MaxCompressedBytes = 50
		store := &memoryZipStore{data: buildZipBytes(t, []zipFixtureEntry{{name: "a.png", body: tinyPNG}})}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "big.zip", limits)
		assertZipRefusal(t, rec, "zip-too-large")
	})

	t.Run("uncompressed size cap", func(t *testing.T) {
		limits := defaultZipLimits
		limits.MaxTotalUncompressedBytes = 100
		store := &memoryZipStore{data: buildZipBytes(t, []zipFixtureEntry{{name: "big.txt", body: bytes.Repeat([]byte("A"), 200)}})}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "uncomp.zip", limits)
		assertZipRefusal(t, rec, "zip-uncompressed-limit")
	})

	t.Run("compression ratio zip bomb", func(t *testing.T) {
		limits := defaultZipLimits
		limits.RatioThresholdBytes = 1024
		limits.MaxCompressionRatio = 10
		store := &memoryZipStore{data: buildZipBytes(t, []zipFixtureEntry{{name: "bomb.txt", body: bytes.Repeat([]byte("0"), 200_000)}})}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "bomb.zip", limits)
		assertZipRefusal(t, rec, "zip-ratio-limit")
	})

	t.Run("spoofed zero uncompressed size rejected in listing when compressed stream exceeds empty deflate", func(t *testing.T) {
		raw := buildZipBytes(t, []zipFixtureEntry{{name: "bomb.txt", body: bytes.Repeat([]byte("A"), 100_000)}})
		spoofed := spoofZipUncompressedSize(raw, 0)
		store := &memoryZipStore{data: spoofed}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "spoof0.zip", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-size-mismatch")
	})

	t.Run("spoofed zero uncompressed size with small deflate stream rejected on entry extraction", func(t *testing.T) {
		// Compresses to <= 16 bytes so it clears listing check, then must fail at byte 1 on entry extraction.
		raw := buildZipBytes(t, []zipFixtureEntry{{name: "small.txt", body: bytes.Repeat([]byte("0"), 64)}})
		spoofed := spoofZipUncompressedSize(raw, 0)
		store := &memoryZipStore{data: spoofed}
		rec := httptest.NewRecorder()
		serveZipEntry(rec, httptest.NewRequest(http.MethodGet, "/zip/entry?index=0", nil), store, "k", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-size-mismatch")
	})

	t.Run("spoofed 1024 uncompressed size backed by multi-block stream returns 422 instead of 200 truncated", func(t *testing.T) {
		incompressible := make([]byte, 128<<10)
		for i := range incompressible {
			incompressible[i] = byte((i*73 + i>>7) & 0xff)
		}
		raw := buildZipBytes(t, []zipFixtureEntry{{name: "oversize.txt", body: incompressible}})
		spoofed := spoofZipUncompressedSize(raw, 1024)
		store := &memoryZipStore{data: spoofed}
		rec := httptest.NewRecorder()
		serveZipEntry(rec, httptest.NewRequest(http.MethodGet, "/zip/entry?index=0", nil), store, "k", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-size-mismatch")
	})

	t.Run("trailing archive padding cannot dilute 250 small high-ratio entries", func(t *testing.T) {
		var buf bytes.Buffer
		const padding = 3 << 20
		buf.Write(bytes.Repeat([]byte{0x00}, padding))
		zw := zip.NewWriter(&buf)
		zw.SetOffset(padding)
		payload := bytes.Repeat([]byte("0"), 200<<10) // 200 KB (< 256 KB per-entry floor), ~200 B compressed (~1000x)
		for i := 0; i < 250; i++ {
			w, err := zw.Create(fmt.Sprintf("chunk-%03d.txt", i))
			if err != nil {
				t.Fatal(err)
			}
			if _, err := w.Write(payload); err != nil {
				t.Fatal(err)
			}
		}
		if err := zw.Close(); err != nil {
			t.Fatal(err)
		}
		store := &memoryZipStore{data: buf.Bytes()}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "padded-bomb.zip", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-ratio-limit")
	})

	t.Run("forged compressed size in central directory cannot dilute ratio", func(t *testing.T) {
		entries := []zipFixtureEntry{{name: "pad", dir: true}}
		payload := bytes.Repeat([]byte("0"), 200<<10)
		for i := 0; i < 250; i++ {
			entries = append(entries, zipFixtureEntry{name: fmt.Sprintf("chunk-%03d.txt", i), body: payload})
		}
		spoofed := spoofFirstCentralCompressedSize(buildZipBytes(t, entries), 10_000_000)
		store := &memoryZipStore{data: spoofed}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "forged-comp.zip", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-corrupt")
	})

	t.Run("store entry with mismatched compressed and uncompressed sizes rejected", func(t *testing.T) {
		raw := buildZipBytes(t, []zipFixtureEntry{{name: "store.txt", body: []byte("hello world"), store: true}})
		spoofed := spoofFirstCentralCompressedSize(raw, 5)
		store := &memoryZipStore{data: spoofed}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "bad-store.zip", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-size-mismatch")
	})

	t.Run("preview=1 with forged uncompressed size > 256KB over short stream returns 422", func(t *testing.T) {
		// Random bytes keep compressed size ~16 KB (ratio ~32x <= 100) so listing passes and preview=1 hits early EOF.
		shortBody := make([]byte, 16<<10)
		if _, err := rand.Read(shortBody); err != nil {
			t.Fatal(err)
		}
		raw := buildZipBytes(t, []zipFixtureEntry{{name: "short.txt", body: shortBody}})
		spoofed := spoofZipUncompressedSize(raw, 512<<10)
		store := &memoryZipStore{data: spoofed}
		rec := httptest.NewRecorder()
		serveZipEntry(rec, httptest.NewRequest(http.MethodGet, "/zip/entry?index=0&preview=1", nil), store, "k", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-size-mismatch")
	})

	t.Run("bad CRC32 triggers zip.ErrChecksum and returns 422", func(t *testing.T) {
		raw := buildZipBytes(t, []zipFixtureEntry{{name: "badcrc.txt", body: []byte("hello crc check")}})
		corrupted := corruptFirstCentralCRC32(raw)
		store := &memoryZipStore{data: corrupted}
		rec := httptest.NewRecorder()
		serveZipEntry(rec, httptest.NewRequest(http.MethodGet, "/zip/entry?index=0", nil), store, "k", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-corrupt")
	})

	t.Run("memory budget rejects concurrent extraction when exhausted", func(t *testing.T) {
		store := &memoryZipStore{data: buildZipBytes(t, []zipFixtureEntry{{name: "small.txt", body: []byte("ok")}})}
		tinyBudget := newZipMemoryBudget(2)
		ctx, cancel := context.WithCancel(context.Background())
		cancel()
		req := httptest.NewRequest(http.MethodGet, "/zip/entry?index=0", nil).WithContext(ctx)
		rec := httptest.NewRecorder()
		serveZipEntryWithBudget(rec, req, store, "k", defaultZipLimits, tinyBudget)
		if rec.Code != http.StatusServiceUnavailable {
			t.Fatalf("status = %d, want 503", rec.Code)
		}
	})

	t.Run("encrypted zip refused", func(t *testing.T) {
		raw := buildZipBytes(t, []zipFixtureEntry{{name: "secret.txt", body: []byte("abc")}})
		// Set bit 0 (encrypted flag) in both local and central directory headers.
		for i := 0; i < len(raw)-8; i++ {
			if bytes.Equal(raw[i:i+4], []byte("PK\x03\x04")) {
				flags := binary.LittleEndian.Uint16(raw[i+6 : i+8])
				binary.LittleEndian.PutUint16(raw[i+6:i+8], flags|0x1)
			}
			if bytes.Equal(raw[i:i+4], []byte("PK\x01\x02")) {
				flags := binary.LittleEndian.Uint16(raw[i+8 : i+10])
				binary.LittleEndian.PutUint16(raw[i+8:i+10], flags|0x1)
			}
		}
		store := &memoryZipStore{data: raw}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "enc.zip", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-encrypted")
	})

	t.Run("corrupt zip refused", func(t *testing.T) {
		store := &memoryZipStore{data: []byte("not a zip archive at all")}
		rec := httptest.NewRecorder()
		serveZipListing(rec, httptest.NewRequest(http.MethodGet, "/zip", nil), store, "k", "bad.zip", defaultZipLimits)
		assertZipRefusal(t, rec, "zip-corrupt")
	})

	t.Run("preview truncates large text cleanly", func(t *testing.T) {
		limits := defaultZipLimits
		limits.MaxTextPreviewBytes = 10
		store := &memoryZipStore{data: buildZipBytes(t, []zipFixtureEntry{{name: "log.txt", body: []byte("0123456789abcdef")}})}
		rec := httptest.NewRecorder()
		serveZipEntry(rec, httptest.NewRequest(http.MethodGet, "/zip/entry?index=0&preview=1", nil), store, "k", limits)
		if rec.Code != http.StatusOK || rec.Body.String() != "0123456789" {
			t.Fatalf("got %d %q", rec.Code, rec.Body.String())
		}
	})
}

func assertZipRefusal(t *testing.T, rec *httptest.ResponseRecorder, wantCode string) {
	t.Helper()
	if rec.Code != http.StatusUnprocessableEntity {
		t.Fatalf("status = %d, want 422, body = %s", rec.Code, rec.Body.String())
	}
	var resp domain.APIResponse[any]
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatal(err)
	}
	if resp.Error != wantCode {
		t.Fatalf("error code = %q, want %q", resp.Error, wantCode)
	}
}

var _ = flate.BestCompression
