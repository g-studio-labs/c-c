package domain

import (
	"errors"
	"slices"
	"strings"
)

// What keeps a request from reaching a person when it should not
// (command-and-control-779).

// RequestRules is what a client declares on create to be held to the gates
// that need something an older client never sends.
const RequestRules = 1

// Why a request was withdrawn. An older client sends none.
const (
	WithdrawAgentResolved = "agent_resolved"
	WithdrawAlreadyDone   = "already_done"
	WithdrawPlanChanged   = "plan_changed"
	WithdrawReplaced      = "replaced"
	WithdrawBadlyMade     = "badly_made"
	WithdrawOther         = "other"
	// WithdrawAnsweredInChat is refused: what the person said is their answer.
	WithdrawAnsweredInChat = "answered_in_chat"
)

var withdrawReasons = []string{WithdrawAgentResolved, WithdrawAlreadyDone, WithdrawPlanChanged,
	WithdrawReplaced, WithdrawBadlyMade, WithdrawOther}

func ValidWithdrawReason(r string) bool { return slices.Contains(withdrawReasons, r) }

type WithdrawRequest struct {
	Reason string `json:"reason" validate:"max=40"`
	Note   string `json:"note" validate:"max=500"`
}

var (
	ErrWithdrawReason       = errors.New("request-withdraw-reason")
	ErrWithdrawAnswerChat   = errors.New("request-answer-instead")
	ErrRequestDuplicate     = errors.New("request-duplicate")
	ErrRequestNotRead       = errors.New("request-destination-not-read")
	ErrRequestActionMissing = errors.New("request-action-missing")
)

// RequestDuplicateError names the open request that already asks this.
type RequestDuplicateError struct{ Code string }

func (e *RequestDuplicateError) Error() string {
	return "this task already has an open request for the same thing: change it with update_request " + e.Code
}
func (e *RequestDuplicateError) Unwrap() error { return ErrRequestDuplicate }

// DedupeKey says what a request is about, so that one task holds one open
// request per destination. Empty: nothing to compare.
func (b RequestBody) DedupeKey(kind RequestKind) string {
	norm := func(parts ...string) string {
		s := strings.ToLower(strings.Join(strings.Fields(strings.Join(parts, " ")), " "))
		return strings.TrimRight(s, "/")
	}
	switch kind {
	case RequestApproveMessage:
		if b.DestinationURL != "" {
			return norm(b.DestinationURL)
		}
		return norm(b.Destination)
	case RequestDecide:
		return norm(b.Question)
	case RequestTest:
		return norm(append([]string{b.URL}, b.Steps...)...)
	case RequestRun:
		return norm(append([]string{b.Where, b.Command}, b.Steps...)...)
	case RequestObtain:
		return norm(b.What)
	}
	return ""
}

// Withdrawals the server makes on its own, from facts it can verify. Clients
// cannot send these.
const (
	WithdrawTaskDone         = "task_done"
	WithdrawAlreadyPublished = "already_published"
)

// DoubtTaskDone: the task was finished after this was asked.
const DoubtTaskDone = "task_done"

var ErrNotRetired = errors.New("request-not-retired")
