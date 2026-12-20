package domain

import (
	"crypto/sha256"
	"encoding/hex"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"time"
)

const (
	// DefaultMaxSourceBodyChars keeps one get_task_sources response bounded so a
	// huge linked wiki page does not blow an agent's context window.
	DefaultMaxSourceBodyChars = 24_000
	MaxAllowedSourceBodyChars = 100_000

	TaskSourceDocPage = "doc_page"
	TaskSourceDocTab  = "doc_tab"
	TaskSourceRepoDoc = "repo_doc"
)

// TaskSourceOptions controls filtering, inheritance, and size bounds when
// loading a task's governing sources.
type TaskSourceOptions struct {
	Since         *time.Time
	KnownVersions map[string]string
	IncludeParent bool
	IncludeBodies bool
	MaxChars      int
}

type TaskSourceSection struct {
	ID          string        `json:"id,omitempty"`
	Heading     string        `json:"heading"`
	Level       int           `json:"level"`
	Index       int           `json:"index"`
	SectionHash string        `json:"sectionHash,omitempty"`
	Decisions   []DecisionRef `json:"decisions,omitempty"`
}

type TaskSourceItem struct {
	Kind          string              `json:"kind"`
	ID            string              `json:"id"`
	DocID         string              `json:"docId,omitempty"`
	OwnerKind     DocOwnerKind        `json:"ownerKind,omitempty"`
	OwnerID       string              `json:"ownerId,omitempty"`
	Title         string              `json:"title"`
	Path          string              `json:"path"`
	Link          string              `json:"link,omitempty"`
	HTMLURL       string              `json:"htmlUrl,omitempty"`
	Repo          string              `json:"repo,omitempty"`
	Branch        string              `json:"branch,omitempty"`
	Version       int                 `json:"version"`
	BodyHash      string              `json:"bodyHash,omitempty"`
	UpdatedAt     time.Time           `json:"updatedAt"`
	UpdatedByName string              `json:"updatedByName,omitempty"`
	Changed       bool                `json:"changed"`
	CitedSection  string              `json:"citedSection,omitempty"`
	CitedSections []string            `json:"citedSections,omitempty"`
	RelevantText  string              `json:"relevantText,omitempty"`
	Sections      []TaskSourceSection `json:"sections,omitempty"`
	Body          string              `json:"body,omitempty"`
	Chars         int                 `json:"chars"`
	Truncated     bool                `json:"truncated,omitempty"`
	Inherited     bool                `json:"inherited,omitempty"`
	FromTaskID    string              `json:"fromTaskId,omitempty"`
}

type TaskSourceDecision struct {
	ID         string       `json:"id"`
	Title      string       `json:"title"`
	Body       string       `json:"body,omitempty"`
	Tag        string       `json:"tag,omitempty"`
	DecidedAt  time.Time    `json:"decidedAt"`
	OwnerKind  DocOwnerKind `json:"ownerKind,omitempty"`
	OwnerID    string       `json:"ownerId,omitempty"`
	Scope      string       `json:"scope"`
	Changed    bool         `json:"changed"`
	Inherited  bool         `json:"inherited,omitempty"`
	FromTaskID string       `json:"fromTaskId,omitempty"`
}

type TaskSourceAttachment struct {
	ID          string    `json:"id"`
	Filename    string    `json:"filename"`
	MimeType    string    `json:"mimeType,omitempty"`
	Size        int64     `json:"size,omitempty"`
	CreatedAt   time.Time `json:"createdAt"`
	DownloadURL string    `json:"downloadUrl"`
	URL         string    `json:"url"`
	SourceKind  string    `json:"sourceKind"`
	SourceID    string    `json:"sourceId"`
	Changed     bool      `json:"changed"`
	Inherited   bool      `json:"inherited,omitempty"`
	FromTaskID  string    `json:"fromTaskId,omitempty"`
}

type TaskSourcesResponse struct {
	TaskID       string                 `json:"taskId"`
	Ref          string                 `json:"ref,omitempty"`
	ParentTaskID string                 `json:"parentTaskId,omitempty"`
	Since        *time.Time             `json:"since,omitempty"`
	AnyChanged   bool                   `json:"anyChanged"`
	Sources      []TaskSourceItem       `json:"sources"`
	Decisions    []TaskSourceDecision   `json:"decisions"`
	Attachments  []TaskSourceAttachment `json:"attachments"`
}

type PageCitation struct {
	PageID  string
	Section string
}

type TabCitation struct {
	OwnerKind DocOwnerKind
	OwnerID   string
	Key       DocTabKey
	Section   string
}

type RepoDocCitation struct {
	RepoDocID string
	Section   string
}

type SourceCitations struct {
	Pages      []PageCitation
	Tabs       []TabCitation
	RepoDocs   []RepoDocCitation
	SectionIDs []string
	Decisions  []string
}

var sourceCandidateRe = regexp.MustCompile(`(?:https?://[^\s<>"')\]]+|(?:/app)?/(?:tasks|docs)\?[^\s<>"')\]]+|[?&](?:page|tab|doc|repoDoc|section|decision)=[^\s<>"')\]]+)`)

// ExtractSourceCitations parses in-app doc/page/tab/repoDoc/decision URLs from
// markdown text, preserving optional ?section= or #fragment anchors.
func ExtractSourceCitations(text string) SourceCitations {
	var out SourceCitations
	seenPages := map[PageCitation]bool{}
	seenTabs := map[TabCitation]bool{}
	seenRepoDocs := map[RepoDocCitation]bool{}
	seenSections := map[string]bool{}
	seenDecisions := map[string]bool{}

	for _, raw := range sourceCandidateRe.FindAllString(text, -1) {
		clean := strings.TrimRight(raw, ".,;:\"'<>)]")
		if strings.HasPrefix(clean, "&") {
			clean = "?" + clean[1:]
		}
		u, err := url.Parse(clean)
		if err != nil {
			continue
		}
		q := u.Query()
		sec := strings.TrimSpace(q.Get("section"))
		if sec == "" {
			sec = strings.TrimSpace(u.Fragment)
		}

		if pageID := strings.TrimSpace(q.Get("page")); isEntityID(pageID) {
			c := PageCitation{PageID: pageID, Section: sec}
			if !seenPages[c] {
				seenPages[c] = true
				out.Pages = append(out.Pages, c)
			}
		} else if docParam := strings.TrimSpace(q.Get("doc")); docParam != "" {
			if kind, ownerID, ok := splitDocOwner(docParam); ok {
				tabKey := strings.TrimSpace(q.Get("tab"))
				if IsDocTabKey(tabKey) {
					c := TabCitation{OwnerKind: kind, OwnerID: ownerID, Key: DocTabKey(tabKey), Section: sec}
					if !seenTabs[c] {
						seenTabs[c] = true
						out.Tabs = append(out.Tabs, c)
					}
				}
			}
		}

		if repoDocID := strings.TrimSpace(q.Get("repoDoc")); isEntityID(repoDocID) {
			c := RepoDocCitation{RepoDocID: repoDocID, Section: sec}
			if !seenRepoDocs[c] {
				seenRepoDocs[c] = true
				out.RepoDocs = append(out.RepoDocs, c)
			}
		}

		if secParam := strings.TrimSpace(q.Get("section")); isEntityID(secParam) && !seenSections[secParam] {
			seenSections[secParam] = true
			out.SectionIDs = append(out.SectionIDs, secParam)
		}

		if decID := strings.TrimSpace(q.Get("decision")); isEntityID(decID) && !seenDecisions[decID] {
			seenDecisions[decID] = true
			out.Decisions = append(out.Decisions, decID)
		}
	}
	return out
}

func isEntityID(s string) bool {
	return len(s) > 0 && len(s) <= 36 && !strings.ContainsAny(s, " \t\r\n/\\")
}

func splitDocOwner(raw string) (DocOwnerKind, string, bool) {
	kindStr, ownerID, ok := strings.Cut(raw, ":")
	if !ok || !ValidDocOwnerKind(kindStr) || !isEntityID(ownerID) {
		return "", "", false
	}
	return DocOwnerKind(kindStr), ownerID, true
}

// HasSourceChanged reports whether a source differs from the caller's last read
// timestamp or known version/bodyHash.
func HasSourceChanged(updatedAt time.Time, version int, bodyHash string, since *time.Time, knownVersions map[string]string, sourceID string) bool {
	if since != nil && updatedAt.After(*since) {
		return true
	}
	if known, ok := knownVersions[sourceID]; ok {
		known = strings.TrimSpace(known)
		if known != bodyHash && known != strconv.Itoa(version) {
			return true
		}
	}
	return false
}

// ClipRunes bounds s to maxChars runes while reporting its original rune count.
func ClipRunes(s string, maxChars int) (string, int, bool) {
	if maxChars <= 0 {
		return s, len([]rune(s)), false
	}
	if len(s) <= maxChars {
		return s, len([]rune(s)), false
	}
	r := []rune(s)
	if len(r) <= maxChars {
		return s, len(r), false
	}
	return string(r[:maxChars]), len(r), true
}

// BuildSourceSectionOutline returns the markdown heading outline with SHA-256
// hashes matching the MCP server's section_hash calculation.
func BuildSourceSectionOutline(body string, server []DocSectionView) []TaskSourceSection {
	parsed := SplitSections(body)
	if len(parsed) == 0 {
		return nil
	}
	lineOffsets := lineByteOffsets(body)
	out := make([]TaskSourceSection, 0, len(parsed))
	for _, p := range parsed {
		start := lineOffsets[p.StartLine]
		end := len(body)
		if p.EndLine < len(lineOffsets) {
			end = lineOffsets[p.EndLine]
		}
		sum := sha256.Sum256([]byte(body[start:end]))
		sec := TaskSourceSection{
			Heading:     p.Heading,
			Level:       p.Level,
			Index:       p.Index,
			SectionHash: hex.EncodeToString(sum[:]),
		}
		for _, sv := range server {
			if sv.Index == p.Index && sv.Heading == p.Heading {
				sec.ID = sv.ID
				sec.Decisions = sv.Decisions
				break
			}
		}
		out = append(out, sec)
	}
	return out
}

// ExtractSectionText locates a cited section by section ID or heading/anchor
// and returns the matched heading and full section markdown.
func ExtractSectionText(body, wanted string, server []DocSectionView) (string, string, bool) {
	wanted = strings.TrimSpace(strings.TrimPrefix(wanted, "#"))
	if wanted == "" || body == "" {
		return "", "", false
	}
	parsed := SplitSections(body)
	if len(parsed) == 0 {
		return "", "", false
	}
	lines := strings.Split(body, "\n")
	slice := func(p ParsedSection) (string, string, bool) {
		end := p.EndLine
		if end > len(lines) {
			end = len(lines)
		}
		return p.Heading, strings.TrimSpace(strings.Join(lines[p.StartLine:end], "\n")), true
	}

	for _, sv := range server {
		if sv.ID == wanted && sv.Index >= 0 && sv.Index < len(parsed) && parsed[sv.Index].Heading == sv.Heading {
			return slice(parsed[sv.Index])
		}
	}

	wantKey := SectionKey(wanted)
	if wantKey == "" {
		return "", "", false
	}
	for _, p := range parsed {
		if SectionKey(p.Heading) == wantKey {
			return slice(p)
		}
	}
	for _, p := range parsed {
		if strings.Contains(SectionKey(p.Heading), wantKey) {
			return slice(p)
		}
	}
	return "", "", false
}

func lineByteOffsets(s string) []int {
	offsets := []int{0}
	for i := 0; i < len(s); i++ {
		if s[i] == '\n' {
			offsets = append(offsets, i+1)
		}
	}
	return offsets
}
