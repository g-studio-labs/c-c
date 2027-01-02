package domain

import "time"

// Typed links from a task to a documentation page or section
// (command-and-control-764). `mentions` stays the untyped default.
const (
	RelSatisfies Relation = "satisfies"  // the requirement the task has to meet
	RelPlannedIn Relation = "planned_in" // the plan the task comes from
	RelDocuments Relation = "documents"  // what the task left written
)

// TaskDocRelations: the relations a task can set by hand, in display order.
var TaskDocRelations = []Relation{RelSatisfies, RelPlannedIn, RelDocuments}

func IsTaskDocRelation(r Relation) bool {
	for _, x := range TaskDocRelations {
		if x == r {
			return true
		}
	}
	return false
}

// Caps of TaskDocLink.Text, in characters.
const (
	RequirementTextMax      = 1500
	RequirementTextTotalMax = 6000
)

// TaskDocLink: one typed link as `GET /tasks/{id}` returns it, in `links`.
// The target is a page, a section of a page, or a section of a home tab.
type TaskDocLink struct {
	ID        string       `json:"id"`
	Rel       Relation     `json:"rel"`
	PageID    string       `json:"pageId,omitempty"`
	Tab       DocTabKey    `json:"tab,omitempty"`
	SectionID string       `json:"sectionId,omitempty"`
	OwnerKind DocOwnerKind `json:"ownerKind"`
	OwnerID   string       `json:"ownerId"`
	// Title and Heading are the current ones; a removed target keeps its last.
	Title   string `json:"title"`
	Heading string `json:"heading,omitempty"`
	// Text: what the task has to meet. Only on `satisfies` links to a section,
	// capped per link and per task; TextTruncated says something was left out.
	Text          string `json:"text,omitempty"`
	TextTruncated bool   `json:"textTruncated,omitempty"`
	Path          string `json:"path"`
	URL           string `json:"url"`
	// LinkedHash is the version read when linking (or last reviewing): a hash
	// of the content under the title, so renaming does not count as a change.
	LinkedHash string     `json:"linkedHash"`
	LinkedAt   time.Time  `json:"linkedAt"`
	Changed    bool       `json:"changed"`
	Removed    bool       `json:"removed"`
	ReviewedAt *time.Time `json:"reviewedAt,omitempty"`
	ReviewedBy string     `json:"reviewedBy,omitempty"`
	// Inherited: a requirement of the deliverable this subtask belongs to.
	Inherited   bool   `json:"inherited"`
	FromTaskID  string `json:"fromTaskId,omitempty"`
	FromTaskRef string `json:"fromTaskRef,omitempty"`
}

// SetTaskLinkRequest: `PUT /tasks/{id}/links`. Exactly one of PageID and
// SectionID. A target already linked changes its relation and keeps the
// version it recorded; only a review moves that.
type SetTaskLinkRequest struct {
	Rel       Relation `json:"rel"       validate:"required,oneof=satisfies planned_in documents"`
	PageID    string   `json:"pageId"    validate:"omitempty,max=36"`
	SectionID string   `json:"sectionId" validate:"omitempty,max=36"`
	Via       string   `json:"via"       validate:"omitempty,max=20"`
}

// CoverageTask: one task linked to a page or section.
type CoverageTask struct {
	LinkID  string       `json:"linkId"`
	Rel     Relation     `json:"rel"`
	TaskID  string       `json:"taskId"`
	Ref     string       `json:"ref,omitempty"`
	Title   string       `json:"title"`
	Status  ReportStatus `json:"status"`
	Changed bool         `json:"changed"`
}

type CoverageSection struct {
	SectionID string         `json:"sectionId"`
	Heading   string         `json:"heading"`
	Level     int            `json:"level"`
	Tasks     []CoverageTask `json:"tasks"`
}

// DocCoverage: which tasks point at each section of a page or tab
// (`.../pages/{pageId}/coverage`, `.../tabs/{tab}/coverage`). A section with
// no tasks comes with an empty list. Tasks: those linked to the whole page.
type DocCoverage struct {
	PageID   string            `json:"pageId,omitempty"`
	Tab      DocTabKey         `json:"tab,omitempty"`
	Title    string            `json:"title"`
	Tasks    []CoverageTask    `json:"tasks"`
	Sections []CoverageSection `json:"sections"`
}
