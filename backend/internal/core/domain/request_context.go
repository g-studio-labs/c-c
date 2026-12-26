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

// RequestQuestion: a question asked from the card and what came back. It never
// answers the request.
type RequestQuestion struct {
	ID      string    `json:"id"`
	Text    string    `json:"text"`
	AskedAt time.Time `json:"askedAt"`
	// State: the PC message's (PCState*), so the card can say nobody is listening.
	State       string `json:"state"`
	SessionName string `json:"sessionName,omitempty"`
	// ByCreator: the session that received it is the one that made the request.
	ByCreator bool          `json:"byCreator"`
	Reply     *RequestReply `json:"reply,omitempty"`
}

type RequestReply struct {
	Text        string    `json:"text"`
	SessionName string    `json:"sessionName,omitempty"`
	At          time.Time `json:"at"`
}

type AskRequest struct {
	Text string `json:"text" validate:"required,max=2000"`
}

// The two groups of the inbox.
const (
	// RequestStageStart: a decision or an input that a deliverable waits on
	// before anything of it is built.
	RequestStageStart = "start"
	RequestStageRest  = "rest"
)
