package domain

import (
	"crypto/md5"
	"encoding/hex"
	"strings"
)

// Semantic search vectors (command-and-control-687, decision 819a4eed).

// EmbeddingDims is the width of the `search_embeddings.embedding` column
// (1024 for BAAI/bge-m3 dense vectors). Changing it requires migrating the column.
const EmbeddingDims = 1024

// What a vector stands for.
const (
	EmbeddingUnitSection = "section"
	// EmbeddingUnitLead: the text of a page or tab before its first heading,
	// or the whole body when it has none. doc_sections has no row for it.
	EmbeddingUnitLead = "lead"
)

// The two sides of an asymmetric model; the service adds the prefix.
const (
	EmbedKindQuery   = "query"
	EmbedKindPassage = "passage"
)

// PassageText is what gets embedded for a unit: where it lives, its heading,
// then its text. A lead has no heading.
func PassageText(where, heading, ownText string) string {
	head := strings.TrimSpace(where)
	if h := strings.TrimSpace(heading); h != "" {
		if head != "" {
			head += " › "
		}
		head += h
	}
	text := strings.TrimSpace(ownText)
	switch {
	case head == "":
		return text
	case text == "":
		return head
	}
	return head + "\n\n" + text
}

// LeadText is the text before the first heading, whitespace folded like
// ParsedSection.OwnText. A `#` inside a code block is not a heading.
func LeadText(body string) string {
	var lines []string
	done := false
	scanMarkdown(body, func(line, _ string, level int) {
		if done || level > 0 {
			done = true
			return
		}
		lines = append(lines, line)
	})
	return strings.Join(strings.Fields(strings.Join(lines, "\n")), " ")
}

// SourceHash is md5 hex of the parts joined with \x1f. The pending query
// computes the same in SQL (`md5(a || chr(31) || b …)`), so both sides must
// pass the same parts in the same order.
func SourceHash(parts ...string) string {
	sum := md5.Sum([]byte(strings.Join(parts, "\x1f")))
	return hex.EncodeToString(sum[:])
}

// EmbeddingUnit is one thing that gets a vector: a live section, or the lead
// of a page or tab. Hash is SourceHash of its parts, computed by the query
// that found it.
type EmbeddingUnit struct {
	Unit      string
	OrgID     string
	DocID     string
	Tab       string
	PageID    *string
	SectionID *string
	// Where: the page title, or the node's name for a tab.
	Where   string
	Heading string
	OwnText string
	// Body: the whole page or tab body, for a lead.
	Body string
	Hash string
}

// Parts are what Hash is made of, in order.
func (u EmbeddingUnit) Parts() []string {
	if u.Unit == EmbeddingUnitLead {
		return []string{u.Where, u.Body}
	}
	return []string{u.Heading, u.OwnText, u.Where}
}

// Text is what gets embedded. Never empty for a unit the query returns: a
// lead whose body starts with a heading and has no title falls back to the
// body itself.
func (u EmbeddingUnit) Text() string {
	if u.Unit != EmbeddingUnitLead {
		return PassageText(u.Where, u.Heading, u.OwnText)
	}
	if t := PassageText(u.Where, "", LeadText(u.Body)); t != "" {
		return t
	}
	return strings.Join(strings.Fields(u.Body), " ")
}
