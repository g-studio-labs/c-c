package domain

import (
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"regexp"
	"slices"
	"strings"
	"time"
)

const (
	OrgSkillMaxSlugLen     = 64
	OrgSkillMaxNameLen     = 120
	OrgSkillMaxDescLen     = 1000
	OrgSkillMaxBodyBytes   = 256 << 10
	OrgSkillMaxFileBytes   = 128 << 10
	OrgSkillMaxFiles       = 50
	OrgSkillMaxDecisions   = 50
	OrgSkillMaxChangeNote  = 500
)

var (
	ErrOrgSkillInvalidSlug       = errors.New("skill slug must be lowercase hyphenated (1-64 chars, a-z, 0-9, -)")
	ErrOrgSkillReservedSlug      = errors.New("skill slug conflicts with a built-in cac skill")
	ErrOrgSkillInvalidName       = errors.New("skill name is required (max 120 chars)")
	ErrOrgSkillInvalidDesc       = errors.New("skill description is required (max 1000 chars)")
	ErrOrgSkillInvalidBody       = errors.New("skill body is required (max 256 KiB)")
	ErrOrgSkillInvalidFilePath   = errors.New("supporting file path must be scripts/<name> or references/<name> without traversal or symlinks")
	ErrOrgSkillFileTooLarge      = errors.New("supporting file exceeds 128 KiB limit")
	ErrOrgSkillFileBinary        = errors.New("supporting file must be valid text without null bytes")
	ErrOrgSkillDuplicateFile     = errors.New("duplicate supporting file path")
	ErrOrgSkillTooManyFiles      = errors.New("too many supporting files (max 50)")
	ErrOrgSkillTooManyDecisions  = errors.New("too many referenced decisions (max 50)")
	ErrOrgSkillInvalidChangeNote = errors.New("change note exceeds 500 chars")
)

var (
	orgSkillSlugPattern     = regexp.MustCompile(`^[a-z0-9]+(-[a-z0-9]+)*$`)
	orgSkillFileNamePattern = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$`)
	builtInSkillSlugs       = map[string]bool{
		"cac-work":       true,
		"cac-consolidar": true,
		"cac-catch-up":   true,
		"cac-listen":     true,
		"cac-goal":       true,
		"cac-tablero":    true,
		"cac-ux-review":  true,
	}
)

// OrgSkillFile is a text file under scripts/ or references/ bundled with an organization skill.
type OrgSkillFile struct {
	Path    string `json:"path"`
	Content string `json:"content"`
}

// OrgSkill stores the current state of a versioned organization skill.
type OrgSkill struct {
	BaseModel
	OrgID          string         `gorm:"type:varchar(36);not null;uniqueIndex:idx_org_skill_org_slug" json:"orgId"`
	SpaceID        string         `gorm:"type:varchar(36);not null;default:'';index" json:"spaceId,omitempty"`
	Slug           string         `gorm:"type:varchar(64);not null;uniqueIndex:idx_org_skill_org_slug" json:"slug"`
	Name           string         `gorm:"type:varchar(120);not null" json:"name"`
	Description    string         `gorm:"type:text;not null" json:"description"`
	Body           string         `gorm:"type:text;not null" json:"body"`
	DecisionIDs    []string       `gorm:"type:jsonb;serializer:json" json:"decisionIds"`
	Files          []OrgSkillFile `gorm:"type:jsonb;serializer:json" json:"files"`
	Enabled        bool           `gorm:"not null;default:true" json:"enabled"`
	Version        int            `gorm:"not null;default:1" json:"version"`
	RenderedSHA256 string         `gorm:"type:varchar(64);not null" json:"renderedSha256"`
	CreatedByID    string         `gorm:"type:varchar(36);not null" json:"createdById"`
	UpdatedByID    string         `gorm:"type:varchar(36);not null" json:"updatedById"`
}

// OrgSkillVersion stores an immutable snapshot for each version of an organization skill.
type OrgSkillVersion struct {
	ID               string         `gorm:"primaryKey;type:varchar(36)" json:"id"`
	SkillID          string         `gorm:"type:varchar(36);not null;uniqueIndex:idx_org_skill_version" json:"skillId"`
	OrgID            string         `gorm:"type:varchar(36);index;not null" json:"orgId"`
	Version          int            `gorm:"not null;uniqueIndex:idx_org_skill_version" json:"version"`
	Name             string         `gorm:"type:varchar(120);not null" json:"name"`
	Description      string         `gorm:"type:text;not null" json:"description"`
	Body             string         `gorm:"type:text;not null" json:"body"`
	DecisionIDs      []string       `gorm:"type:jsonb;serializer:json" json:"decisionIds"`
	Files            []OrgSkillFile `gorm:"type:jsonb;serializer:json" json:"files"`
	RenderedMarkdown string         `gorm:"type:text;not null" json:"renderedMarkdown"`
	RenderedSHA256   string         `gorm:"type:varchar(64);not null" json:"renderedSha256"`
	ChangeNote       string         `gorm:"type:text;not null;default:''" json:"changeNote,omitempty"`
	CreatedByID      string         `gorm:"type:varchar(36);not null" json:"createdById"`
	CreatedAt        time.Time      `json:"createdAt"`
}

// ResolvedOrgSkillDecision represents a same-org active decision resolved for rendering.
type ResolvedOrgSkillDecision struct {
	ID             string    `json:"id"`
	ResolvedFromID string    `json:"resolvedFromId,omitempty"`
	Title          string    `json:"title"`
	Body           string    `json:"body"`
	DecidedAt      time.Time `json:"decidedAt"`
	Superseded     bool      `json:"superseded,omitempty"`
}

// OrgSkillVersionSummary is the lightweight metadata returned in version history lists.
type OrgSkillVersionSummary struct {
	ID             string    `json:"id"`
	Version        int       `json:"version"`
	RenderedSHA256 string    `json:"renderedSha256"`
	ChangeNote     string    `json:"changeNote,omitempty"`
	CreatedByID    string    `json:"createdById"`
	CreatedByName  string    `json:"createdByName,omitempty"`
	CreatedAt      time.Time `json:"createdAt"`
}

// OrgSkillSummary is returned by GET /api/v1/orgs/{orgId}/skills.
type OrgSkillSummary struct {
	ID                string                     `json:"id"`
	OrgID             string                     `json:"orgId"`
	SpaceID           string                     `json:"spaceId,omitempty"`
	Slug              string                     `json:"slug"`
	Name              string                     `json:"name"`
	Description       string                     `json:"description"`
	Enabled           bool                       `json:"enabled"`
	Version           int                        `json:"version"`
	RenderedSHA256    string                     `json:"renderedSha256"`
	DecisionIDs       []string                   `json:"decisionIds"`
	ResolvedDecisions []ResolvedOrgSkillDecision `json:"resolvedDecisions"`
	FileCount         int                        `json:"fileCount"`
	LatestVersion     *OrgSkillVersionSummary    `json:"latestVersion,omitempty"`
	UpdatedAt         time.Time                  `json:"updatedAt"`
	CreatedAt         time.Time                  `json:"createdAt"`
}

// OrgSkillDetail is returned by GET /api/v1/orgs/{orgId}/skills/{slugOrId}.
type OrgSkillDetail struct {
	ID                string                     `json:"id"`
	OrgID             string                     `json:"orgId"`
	SpaceID           string                     `json:"spaceId,omitempty"`
	Slug              string                     `json:"slug"`
	Name              string                     `json:"name"`
	Description       string                     `json:"description"`
	Body              string                     `json:"body"`
	Enabled           bool                       `json:"enabled"`
	Version           int                        `json:"version"`
	EffectiveVersion  int                        `json:"effectiveVersion"`
	RenderedMarkdown  string                     `json:"renderedMarkdown"`
	RenderedSHA256    string                     `json:"renderedSha256"`
	DecisionIDs       []string                   `json:"decisionIds"`
	ResolvedDecisions []ResolvedOrgSkillDecision `json:"resolvedDecisions"`
	Files             []OrgSkillFile             `json:"files"`
	Versions          []OrgSkillVersionSummary   `json:"versions"`
	CreatedByID       string                     `json:"createdById"`
	UpdatedByID       string                     `json:"updatedById"`
	CreatedAt         time.Time                  `json:"createdAt"`
	UpdatedAt         time.Time                  `json:"updatedAt"`
}

// CreateOrgSkillRequest creates an organization skill at v1.
type CreateOrgSkillRequest struct {
	Slug        string         `json:"slug"`
	Name        string         `json:"name"`
	Description string         `json:"description"`
	Body        string         `json:"body"`
	SpaceID     string         `json:"spaceId"`
	DecisionIDs []string       `json:"decisionIds"`
	Files       []OrgSkillFile `json:"files"`
	Enabled     *bool          `json:"enabled"`
	ChangeNote  string         `json:"changeNote"`
}

// UpdateOrgSkillRequest updates an organization skill or toggles enabled.
type UpdateOrgSkillRequest struct {
	Name        *string         `json:"name"`
	Description *string         `json:"description"`
	Body        *string         `json:"body"`
	SpaceID     *string         `json:"spaceId"`
	DecisionIDs *[]string       `json:"decisionIds"`
	Files       *[]OrgSkillFile `json:"files"`
	Enabled     *bool           `json:"enabled"`
	ChangeNote  string          `json:"changeNote"`
}

// ValidateOrgSkillSlug checks slug syntax and rejects built-in cac-* collisions.
func ValidateOrgSkillSlug(raw string) (string, error) {
	slug := strings.TrimSpace(raw)
	if len(slug) == 0 || len(slug) > OrgSkillMaxSlugLen || !orgSkillSlugPattern.MatchString(slug) {
		return "", ErrOrgSkillInvalidSlug
	}
	if builtInSkillSlugs[slug] || strings.HasPrefix(slug, "cac-") {
		return "", ErrOrgSkillReservedSlug
	}
	return slug, nil
}

// ValidateOrgSkillFiles validates supporting files under scripts/ or references/.
func ValidateOrgSkillFiles(files []OrgSkillFile) ([]OrgSkillFile, error) {
	if len(files) > OrgSkillMaxFiles {
		return nil, ErrOrgSkillTooManyFiles
	}
	seen := make(map[string]bool, len(files))
	out := make([]OrgSkillFile, 0, len(files))
	for _, f := range files {
		p := f.Path
		if p == "" || p != strings.TrimSpace(p) || strings.ContainsRune(p, '\x00') ||
			strings.Contains(p, "\\") || strings.HasPrefix(p, "/") || strings.Contains(p, "..") {
			return nil, ErrOrgSkillInvalidFilePath
		}
		parts := strings.Split(p, "/")
		if len(parts) != 2 {
			return nil, ErrOrgSkillInvalidFilePath
		}
		dir, name := parts[0], parts[1]
		if (dir != "scripts" && dir != "references") ||
			!orgSkillFileNamePattern.MatchString(name) ||
			strings.HasSuffix(name, ".") ||
			name == "." || name == ".." {
			return nil, ErrOrgSkillInvalidFilePath
		}
		if seen[p] {
			return nil, ErrOrgSkillDuplicateFile
		}
		seen[p] = true
		if len(f.Content) > OrgSkillMaxFileBytes {
			return nil, ErrOrgSkillFileTooLarge
		}
		if strings.ContainsRune(f.Content, '\x00') {
			return nil, ErrOrgSkillFileBinary
		}
		out = append(out, OrgSkillFile{Path: p, Content: f.Content})
	}
	slices.SortFunc(out, func(a, b OrgSkillFile) int {
		return strings.Compare(a.Path, b.Path)
	})
	return out, nil
}

// NormalizeDecisionIDs trims and deduplicates decision IDs while preserving order.
func NormalizeDecisionIDs(ids []string) ([]string, error) {
	if len(ids) > OrgSkillMaxDecisions {
		return nil, ErrOrgSkillTooManyDecisions
	}
	seen := make(map[string]bool, len(ids))
	out := make([]string, 0, len(ids))
	for _, raw := range ids {
		id := strings.TrimSpace(raw)
		if id == "" || seen[id] {
			continue
		}
		seen[id] = true
		out = append(out, id)
	}
	return out, nil
}

// ValidateOrgSkillFields validates name, description, body, decision IDs, files, and change note.
func ValidateOrgSkillFields(name, description, body string, decisionIDs []string, files []OrgSkillFile, changeNote string) (string, string, string, []string, []OrgSkillFile, string, error) {
	name = strings.TrimSpace(name)
	if len(name) == 0 || len(name) > OrgSkillMaxNameLen {
		return "", "", "", nil, nil, "", ErrOrgSkillInvalidName
	}
	description = strings.TrimSpace(description)
	if len(description) == 0 || len(description) > OrgSkillMaxDescLen {
		return "", "", "", nil, nil, "", ErrOrgSkillInvalidDesc
	}
	body = normalizeNewlines(body)
	if strings.TrimSpace(body) == "" || len(body) > OrgSkillMaxBodyBytes {
		return "", "", "", nil, nil, "", ErrOrgSkillInvalidBody
	}
	normDecisions, err := NormalizeDecisionIDs(decisionIDs)
	if err != nil {
		return "", "", "", nil, nil, "", err
	}
	normFiles, err := ValidateOrgSkillFiles(files)
	if err != nil {
		return "", "", "", nil, nil, "", err
	}
	changeNote = strings.TrimSpace(changeNote)
	if len(changeNote) > OrgSkillMaxChangeNote {
		return "", "", "", nil, nil, "", ErrOrgSkillInvalidChangeNote
	}
	return name, description, body, normDecisions, normFiles, changeNote, nil
}

func normalizeNewlines(s string) string {
	return strings.ReplaceAll(strings.ReplaceAll(s, "\r\n", "\n"), "\r", "\n")
}

// RenderOrgSkill builds the portable SKILL.md markdown and deterministic SHA-256 package hash.
func RenderOrgSkill(slug, description, body string, effectiveVersion int, decisions []ResolvedOrgSkillDecision, files []OrgSkillFile) (renderedMarkdown string, renderedSHA256 string) {
	var frontmatter strings.Builder
	frontmatter.WriteString("---\n")
	frontmatter.WriteString("name: ")
	frontmatter.WriteString(slug)
	frontmatter.WriteString("\n")
	frontmatter.WriteString("description: >-\n")
	descNormalized := normalizeNewlines(strings.TrimSpace(description))
	for _, line := range strings.Split(descNormalized, "\n") {
		if strings.TrimSpace(line) == "" {
			frontmatter.WriteString("\n")
		} else {
			frontmatter.WriteString("  ")
			frontmatter.WriteString(strings.TrimSpace(line))
			frontmatter.WriteString("\n")
		}
	}
	frontmatter.WriteString("---\n")

	var content strings.Builder
	content.WriteString(strings.TrimRight(normalizeNewlines(body), "\n"))
	if len(decisions) > 0 {
		content.WriteString("\n\n## Referenced Decisions\n")
		for _, d := range decisions {
			content.WriteString("\n### ")
			content.WriteString(strings.TrimSpace(normalizeNewlines(d.Title)))
			content.WriteString("\n- ID: `")
			content.WriteString(d.ID)
			content.WriteString("`\n- Decided: ")
			content.WriteString(d.DecidedAt.UTC().Format("2006-01-02"))
			if strings.TrimSpace(d.Body) != "" {
				content.WriteString("\n\n")
				content.WriteString(strings.TrimSpace(normalizeNewlines(d.Body)))
			}
			content.WriteString("\n")
		}
	}
	contentStr := strings.TrimRight(content.String(), "\n") + "\n"

	// Hash canonical package contents (frontmatter, version, body + resolved decisions, and sorted files)
	// before inserting the marker so the hash stays self-consistent and reacts to any decision update.
	sortedFiles := slices.Clone(files)
	slices.SortFunc(sortedFiles, func(a, b OrgSkillFile) int {
		return strings.Compare(a.Path, b.Path)
	})
	h := sha256.New()
	h.Write([]byte(frontmatter.String()))
	fmt.Fprintf(h, "version:%d\n", effectiveVersion)
	h.Write([]byte(contentStr))
	for _, f := range sortedFiles {
		h.Write([]byte(f.Path))
		h.Write([]byte{0})
		h.Write([]byte(f.Content))
		h.Write([]byte{0})
	}
	sum := hex.EncodeToString(h.Sum(nil))

	marker := fmt.Sprintf("<!-- %s v%d sha256:%s -->\n\n", slug, effectiveVersion, sum)
	return frontmatter.String() + marker + contentStr, sum
}
