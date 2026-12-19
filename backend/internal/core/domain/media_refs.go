package domain

import (
	"net/url"
	"regexp"
	"strings"
	"time"
)

// DefaultMediaSweepPrefixes are the S3 prefixes in the shared reports-media
// bucket whose attachment lifecycle belongs to cac (command-and-control-4).
var DefaultMediaSweepPrefixes = []string{"tasks/", "docs/", "notes/", "chat/"}

// DefaultMediaSweepGrace protects recently uploaded blobs that have not yet
// been saved into a body or attachment row.
const DefaultMediaSweepGrace = 30 * 24 * time.Hour

// MediaAttachmentRef is one row from any attachment table.
type MediaAttachmentRef struct {
	ID   string
	Path string
	URL  string
}

// Key resolves the S3 object key from Path or, for pre-proxy rows, the bucket URL.
func (a MediaAttachmentRef) Key() string {
	if k := strings.TrimPrefix(strings.TrimSpace(a.Path), "/"); k != "" {
		return k
	}
	return KeyFromBucketURL(a.URL)
}

// MediaReferenceSnapshot holds every database source that can keep an S3 media
// object alive across attachment tables, current bodies, and retained history.
type MediaReferenceSnapshot struct {
	LiveAttachments    []MediaAttachmentRef
	AllAttachmentsByID map[string]string
	Bodies             []string
	RevisionBodies     []string
}

var proxyAttachmentCitationRe = regexp.MustCompile(
	`/api/v1/(?:(?:tasks/[^/\s)"'<>]+|docs/[^/\s)"'<>]+|notes/[^/\s)"'<>]+|task-spaces/[^/\s)"'<>]+/chat|dm/[^/\s)"'<>]+|posts)/attachments/([^/\s)"'<>]+)/raw|shared-docs/attachments/([^/\s)"'<>\]\\?#\x60]+))`,
)

var bucketURLPattern = regexp.MustCompile(`(?i)https?://[^\s)"'<>\]\\]*amazonaws\.com/([^\s)"'<>\]\\?#]+)`)

// KeyFromBucketURL extracts the object key from an S3 bucket URL.
func KeyFromBucketURL(raw string) string {
	lower := strings.ToLower(raw)
	i := strings.Index(lower, "amazonaws.com/")
	if i < 0 {
		return ""
	}
	rest := raw[i+len("amazonaws.com/"):]
	if cut := strings.IndexAny(rest, "?#"); cut >= 0 {
		rest = rest[:cut]
	}
	rest = strings.TrimPrefix(rest, "/")
	if unescaped, err := url.PathUnescape(rest); err == nil && unescaped != "" {
		return unescaped
	}
	return rest
}

// ExtractMediaCitationIDs returns deduplicated attachment IDs cited via any
// cac attachment proxy route inside markdown or text.
func ExtractMediaCitationIDs(text string) []string {
	if text == "" {
		return nil
	}
	matches := proxyAttachmentCitationRe.FindAllStringSubmatch(text, -1)
	if len(matches) == 0 {
		return nil
	}
	seen := make(map[string]struct{}, len(matches))
	out := make([]string, 0, len(matches))
	for _, m := range matches {
		id := m[1]
		if id == "" {
			id = m[2]
		}
		if id == "" {
			continue
		}
		if _, ok := seen[id]; ok {
			continue
		}
		seen[id] = struct{}{}
		out = append(out, id)
	}
	return out
}

// ExtractMediaKeys returns deduplicated S3 object keys referenced directly in
// text via bucket URLs or raw storage keys under any of the given prefixes.
func ExtractMediaKeys(text string, prefixes []string) []string {
	if text == "" {
		return nil
	}
	seen := make(map[string]struct{})
	var out []string
	add := func(raw string) {
		k := strings.TrimPrefix(strings.TrimSpace(raw), "/")
		if k == "" {
			return
		}
		if _, ok := seen[k]; !ok {
			seen[k] = struct{}{}
			out = append(out, k)
		}
		if strings.Contains(k, "%") {
			if unescaped, err := url.PathUnescape(k); err == nil && unescaped != "" && unescaped != k {
				if _, ok := seen[unescaped]; !ok {
					seen[unescaped] = struct{}{}
					out = append(out, unescaped)
				}
			}
		}
	}

	for _, m := range bucketURLPattern.FindAllStringSubmatch(text, -1) {
		add(m[1])
	}

	if re := buildPrefixKeyRegex(prefixes); re != nil {
		for _, m := range re.FindAllStringSubmatch(text, -1) {
			add(m[1])
		}
	}
	return out
}

func buildPrefixKeyRegex(prefixes []string) *regexp.Regexp {
	var parts []string
	for _, p := range prefixes {
		p = strings.TrimSpace(p)
		if p == "" {
			continue
		}
		if !strings.HasSuffix(p, "/") {
			p += "/"
		}
		parts = append(parts, regexp.QuoteMeta(p))
	}
	if len(parts) == 0 {
		return nil
	}
	return regexp.MustCompile(`(?:^|[\s("'<\[=:,\x60])((?:` + strings.Join(parts, "|") + `)[^\s)"'<>\]\\?#]+)`)
}
