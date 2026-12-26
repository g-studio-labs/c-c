package domain

import "time"

// What the server reads from a request's task so the card shows it without the
// agent writing it (command-and-control-779).

type RequestContextLink struct {
	Title string `json:"title"`
	URL   string `json:"url,omitempty"`
}

type RequestTaskContext struct {
	// Where: where the task stands, the first paragraph of its handoff.
	Where        string               `json:"where,omitempty"`
	WhereAt      *time.Time           `json:"whereAt,omitempty"`
	Requirements []RequestContextLink `json:"requirements,omitempty"`
	Pages        []RequestContextLink `json:"pages,omitempty"`
	Decisions    []RequestContextLink `json:"decisions,omitempty"`
	PRs          []RequestContextLink `json:"prs,omitempty"`
}

// The two groups of the inbox.
const (
	// RequestStageStart: a decision or an input that a deliverable waits on
	// before anything of it is built.
	RequestStageStart = "start"
	RequestStageRest  = "rest"
)
