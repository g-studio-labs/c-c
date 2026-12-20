package domain

import (
	"fmt"
	"html"
	"net/url"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"
)

// Catch-up status, reason, urgency, and proposed action constants.
const (
	CatchupStatusPending       = "pending"
	CatchupStatusAnswered      = "answered"
	CatchupStatusNoReplyNeeded = "no_reply_needed"

	CatchupReasonPendingRequest    = "pending_request"
	CatchupReasonCrossThreadReply  = "cross_thread_reply"
	CatchupReasonSameThreadReply   = "same_thread_reply"
	CatchupReasonStatusNote        = "status_note"
	CatchupReasonAddressedToClient = "addressed_to_client"
	CatchupReasonAcknowledgment    = "acknowledgment"
	CatchupReasonTodoClosed        = "todo_closed"

	CatchupUrgencyUrgent = "urgent"
	CatchupUrgencyHigh   = "high"
	CatchupUrgencyNormal = "normal"
	CatchupUrgencyLow    = "low"

	CatchupActionCreateTask    = "create_task"
	CatchupActionCreateRequest = "create_request"
)

// BasecampCatchup stores the daily classified, urgency-sorted Basecamp
// catch-up snapshot for one space and local calendar day.
type BasecampCatchup struct {
	ID          string     `gorm:"type:varchar(36);primaryKey" json:"id"`
	OrgID       string     `gorm:"type:varchar(36);not null;index" json:"orgId"`
	SpaceID     string     `gorm:"type:varchar(36);not null;uniqueIndex:idx_basecamp_catchup_space_day,priority:1" json:"spaceId"`
	Day         time.Time  `gorm:"type:date;not null;uniqueIndex:idx_basecamp_catchup_space_day,priority:2" json:"-"`
	BuiltAt     time.Time  `gorm:"not null" json:"builtAt"`
	SyncSince   *time.Time `json:"syncSince,omitempty"`
	SummaryJSON []byte     `gorm:"column:summary;type:jsonb;not null" json:"-"`
	ItemsJSON   []byte     `gorm:"column:items;type:jsonb;not null" json:"-"`
	CreatedAt   time.Time  `json:"createdAt"`
	UpdatedAt   time.Time  `json:"updatedAt"`
}

func (BasecampCatchup) TableName() string { return "basecamp_catchups" }

// BasecampCatchupView is the API and MCP representation of a space's daily catch-up.
type BasecampCatchupView struct {
	ID        string                 `json:"id"`
	OrgID     string                 `json:"orgId"`
	SpaceID   string                 `json:"spaceId"`
	SpaceName string                 `json:"spaceName,omitempty"`
	Day       string                 `json:"day"`
	BuiltAt   time.Time              `json:"builtAt"`
	SyncSince *time.Time             `json:"syncSince,omitempty"`
	Summary   BasecampCatchupSummary `json:"summary"`
	Items     []BasecampCatchupItem  `json:"items"`
}

// BasecampCatchupSummary holds aggregate classification and deduplication counts.
type BasecampCatchupSummary struct {
	TotalCandidates int      `json:"totalCandidates"`
	Pending         int      `json:"pending"`
	Answered        int      `json:"answered"`
	NoReplyNeeded   int      `json:"noReplyNeeded"`
	Deduplicated    int      `json:"deduplicated"`
	Errors          []string `json:"errors,omitempty"`
}

// BasecampCatchupProposal suggests creating a cac task or request for a pending thread.
type BasecampCatchupProposal struct {
	Kind           string `json:"kind"`
	RequestKind    string `json:"requestKind,omitempty"`
	TaskID         string `json:"taskId,omitempty"`
	TaskRef        string `json:"taskRef,omitempty"`
	Title          string `json:"title"`
	Summary        string `json:"summary"`
	Description    string `json:"description,omitempty"`
	Priority       string `json:"priority"`
	DueOn          string `json:"dueOn,omitempty"`
	AssigneeUserID string `json:"assigneeUserId,omitempty"`
	AssigneeName   string `json:"assigneeName,omitempty"`
}

// BasecampCatchupItem is one deduplicated, classified Basecamp thread in the daily list.
type BasecampCatchupItem struct {
	CanonicalURL     string                   `json:"canonicalUrl"`
	RecordingID      int64                    `json:"recordingId"`
	ProjectID        int64                    `json:"projectId"`
	ProjectName      string                   `json:"projectName"`
	ListNames        []string                 `json:"listNames,omitempty"`
	Type             string                   `json:"type"`
	Title            string                   `json:"title"`
	Status           string                   `json:"status"`
	Reason           string                   `json:"reason"`
	Urgency          string                   `json:"urgency"`
	UrgencyScore     int                      `json:"urgencyScore"`
	DueOn            string                   `json:"dueOn,omitempty"`
	Overdue          bool                     `json:"overdue,omitempty"`
	AwaitingSince    *time.Time               `json:"awaitingSince,omitempty"`
	LastAuthor       string                   `json:"lastAuthor,omitempty"`
	LastAuthorClient bool                     `json:"lastAuthorClient,omitempty"`
	LastExcerpt      string                   `json:"lastExcerpt,omitempty"`
	RequestedWhat    string                   `json:"requestedWhat,omitempty"`
	AssigneeUserID   string                   `json:"assigneeUserId,omitempty"`
	AssigneeName     string                   `json:"assigneeName,omitempty"`
	TaskID           string                   `json:"taskId,omitempty"`
	TaskRef          string                   `json:"taskRef,omitempty"`
	AnsweredInURL    string                   `json:"answeredInUrl,omitempty"`
	AnsweredInTitle  string                   `json:"answeredInTitle,omitempty"`
	AnsweredBy       string                   `json:"answeredBy,omitempty"`
	AnsweredAt       *time.Time               `json:"answeredAt,omitempty"`
	DuplicateCount   int                      `json:"duplicateCount,omitempty"`
	ProposedAction   *BasecampCatchupProposal `json:"proposedAction,omitempty"`
}

// BasecampCatchupPerson describes a Basecamp participant and whether they belong to the team.
type BasecampCatchupPerson struct {
	PersonID        int64
	SGID            string
	Name            string
	Client          bool
	Matched         bool
	External        bool
	Team            bool
	UserID          string
	NoReplyExpected bool
}

// BasecampCatchupEntry is one message, description, or comment in a thread.
type BasecampCatchupEntry struct {
	ID          int64
	CreatedAt   time.Time
	Author      BasecampCatchupPerson
	ContentHTML string
	Text        string
	AppURL      string
	Mentions    []BasecampCatchupPerson
	LinkedURLs  []string
}

// BasecampCatchupThreadInput holds the full thread state fed to the pure classifier.
type BasecampCatchupThreadInput struct {
	OrgID                   string
	SpaceID                 string
	ProjectID               int64
	ProjectName             string
	ListNames               []string
	RecordingID             int64
	Type                    string
	Title                   string
	AppURL                  string
	DueOn                   string
	Closed                  bool
	Assignees               []BasecampCatchupPerson
	Entries                 []BasecampCatchupEntry
	FallbackLastExternal    *BasecampAwaitingExternal
	FallbackLastTeamReplyAt *time.Time
	FallbackLastTeamReplyBy string
	TaskID                  string
	TaskRef                 string
	TaskAssigneeID          string
	TaskAssigneeName        string
	LinkedByID              string
	LinkedByName            string
}

// BasecampCatchupTeamActivity represents a team-authored comment or recording across the org
// used to detect replies posted in another linked Basecamp thread.
type BasecampCatchupTeamActivity struct {
	RecordingID int64
	ThreadID    int64
	ThreadTitle string
	ThreadURL   string
	CommentURL  string
	Author      BasecampCatchupPerson
	CreatedAt   time.Time
	ContentHTML string
	Text        string
	LinkedURLs  []string
}

// CanonicalBasecampThreadURL normalizes a Basecamp recording URL by stripping
// fragments, query strings, `.json`, and trailing slashes.
func CanonicalBasecampThreadURL(raw string) string {
	safe := SafeBasecampURL(raw)
	if safe == "" {
		return ""
	}
	u, err := url.Parse(safe)
	if err != nil {
		return ""
	}
	u.Fragment = ""
	u.RawQuery = ""
	u.Host = strings.ToLower(u.Host)
	path := strings.TrimSuffix(u.Path, "/")
	path = strings.TrimSuffix(path, ".json")
	path = strings.TrimSuffix(path, "/")
	u.Path = path
	return u.String()
}

// BasecampThreadKey returns the canonical deduplication key for a Basecamp thread.
// Parsing `(account, project, recording)` lets `/recordings/<id>` and `/todos/<id>`
// collapse to the same thread.
func BasecampThreadKey(appURL, orgID string, projectID, recordingID int64) string {
	canon := CanonicalBasecampThreadURL(appURL)
	if canon != "" {
		if acc, proj, rec, err := ParseBasecampRecordingURL(canon); err == nil {
			return fmt.Sprintf("bc:%d:%d:%d", acc, proj, rec)
		}
		return "url:" + canon
	}
	if projectID != 0 && recordingID != 0 {
		return fmt.Sprintf("proj:%d:rec:%d", projectID, recordingID)
	}
	return fmt.Sprintf("org:%s:rec:%d", orgID, recordingID)
}

func basecampRecordingKeysFor(appURL, orgID string, projectID, recordingID int64) []string {
	var keys []string
	seen := map[string]bool{}
	add := func(k string) {
		if k != "" && !seen[k] {
			seen[k] = true
			keys = append(keys, k)
		}
	}
	canon := CanonicalBasecampThreadURL(appURL)
	if canon != "" {
		if acc, proj, rec, err := ParseBasecampRecordingURL(canon); err == nil {
			add(fmt.Sprintf("bc:%d:%d:%d", acc, proj, rec))
			add(fmt.Sprintf("proj:%d:rec:%d", proj, rec))
		}
		add("url:" + canon)
	}
	if projectID != 0 && recordingID != 0 {
		add(fmt.Sprintf("proj:%d:rec:%d", projectID, recordingID))
	}
	if recordingID != 0 {
		add(fmt.Sprintf("org:%s:rec:%d", orgID, recordingID))
	}
	return keys
}

func isGenericRecordingURL(u string) bool {
	return strings.Contains(u, "/recordings/")
}

// ClassifyBasecampCatchup deduplicates candidate Basecamp threads across lists/projects,
// classifies each using full-thread context and cross-thread team replies, extracts due dates,
// urgency, assignees, and proposed cac actions, and returns the urgency-sorted list.
func ClassifyBasecampCatchup(
	threads []BasecampCatchupThreadInput,
	teamActivity []BasecampCatchupTeamActivity,
	day time.Time,
	loc *time.Location,
) (BasecampCatchupSummary, []BasecampCatchupItem) {
	if loc == nil {
		loc = time.UTC
	}
	merged, dedupCount := mergeCatchupThreads(threads)
	summary := BasecampCatchupSummary{
		TotalCandidates: len(merged),
		Deduplicated:    dedupCount,
	}
	if len(merged) == 0 {
		return summary, []BasecampCatchupItem{}
	}

	people := buildCatchupPeopleIndex(merged, teamActivity)
	teamRefsByKey, threadByKey := buildCrossThreadIndexes(merged, teamActivity)
	todayStr := DayString(day)

	items := make([]BasecampCatchupItem, 0, len(merged))
	for i := range merged {
		it := classifyOneCatchupThread(&merged[i], people, teamRefsByKey, threadByKey, day, todayStr, loc)
		switch it.Status {
		case CatchupStatusPending:
			summary.Pending++
		case CatchupStatusAnswered:
			summary.Answered++
		case CatchupStatusNoReplyNeeded:
			summary.NoReplyNeeded++
		}
		items = append(items, it)
	}

	sortCatchupItems(items)
	return summary, items
}

type mergedCatchupThread struct {
	input      BasecampCatchupThreadInput
	canonURL   string
	primaryKey string
	allKeys    []string
	dups       int
}

func mergeCatchupThreads(threads []BasecampCatchupThreadInput) ([]mergedCatchupThread, int) {
	var order []string
	byKey := map[string]*mergedCatchupThread{}
	dedupCount := 0

	for _, raw := range threads {
		canon := CanonicalBasecampThreadURL(raw.AppURL)
		key := BasecampThreadKey(raw.AppURL, raw.OrgID, raw.ProjectID, raw.RecordingID)
		existing, ok := byKey[key]
		if !ok {
			// Check secondary project+recording match so /todos/X and /recordings/X merge even when one lacks account.
			for _, alt := range basecampRecordingKeysFor(raw.AppURL, raw.OrgID, raw.ProjectID, raw.RecordingID) {
				if m, found := byKey[alt]; found {
					existing = m
					ok = true
					break
				}
			}
		}
		if !ok {
			cp := raw
			cp.ListNames = uniqueNonEmpty(raw.ListNames)
			cp.AppURL = canon
			m := &mergedCatchupThread{
				input:      cp,
				canonURL:   canon,
				primaryKey: key,
				allKeys:    basecampRecordingKeysFor(raw.AppURL, raw.OrgID, raw.ProjectID, raw.RecordingID),
			}
			byKey[key] = m
			for _, k := range m.allKeys {
				if _, exists := byKey[k]; !exists {
					byKey[k] = m
				}
			}
			order = append(order, key)
			continue
		}

		dedupCount++
		existing.dups++
		mergeThreadInto(&existing.input, raw, canon, &existing.canonURL)
	}

	out := make([]mergedCatchupThread, 0, len(order))
	for _, k := range order {
		m := byKey[k]
		sortEntriesChronological(m.input.Entries)
		out = append(out, *m)
	}
	return out, dedupCount
}

func mergeThreadInto(dst *BasecampCatchupThreadInput, src BasecampCatchupThreadInput, srcCanon string, dstCanon *string) {
	dst.ListNames = uniqueNonEmpty(append(dst.ListNames, src.ListNames...))
	if srcCanon != "" && (*dstCanon == "" || (isGenericRecordingURL(*dstCanon) && !isGenericRecordingURL(srcCanon))) {
		*dstCanon = srcCanon
		dst.AppURL = srcCanon
	}
	if dst.Title == "" && src.Title != "" {
		dst.Title = src.Title
	}
	if (dst.Type == "" || dst.Type == "Recording") && src.Type != "" && src.Type != "Recording" {
		dst.Type = src.Type
	}
	if dst.ProjectName == "" && src.ProjectName != "" {
		dst.ProjectName = src.ProjectName
	}
	if src.DueOn != "" && (dst.DueOn == "" || src.DueOn < dst.DueOn) {
		dst.DueOn = src.DueOn
	}
	if src.Closed {
		dst.Closed = true
	}
	if dst.TaskID == "" && src.TaskID != "" {
		dst.TaskID, dst.TaskRef = src.TaskID, src.TaskRef
	}
	if dst.TaskAssigneeID == "" && src.TaskAssigneeID != "" {
		dst.TaskAssigneeID, dst.TaskAssigneeName = src.TaskAssigneeID, src.TaskAssigneeName
	}
	if dst.LinkedByID == "" && src.LinkedByID != "" {
		dst.LinkedByID, dst.LinkedByName = src.LinkedByID, src.LinkedByName
	}
	dst.Assignees = mergePeople(dst.Assignees, src.Assignees)
	dst.Entries = mergeEntries(dst.Entries, src.Entries)
	if dst.FallbackLastExternal == nil {
		dst.FallbackLastExternal = src.FallbackLastExternal
	} else if src.FallbackLastExternal != nil && src.FallbackLastExternal.At != nil &&
		(dst.FallbackLastExternal.At == nil || src.FallbackLastExternal.At.Before(*dst.FallbackLastExternal.At)) {
		// Keep earliest unanswered timestamp if merging duplicate snapshots.
		cp := *dst.FallbackLastExternal
		cp.At = src.FallbackLastExternal.At
		dst.FallbackLastExternal = &cp
	}
	if src.FallbackLastTeamReplyAt != nil && (dst.FallbackLastTeamReplyAt == nil || src.FallbackLastTeamReplyAt.After(*dst.FallbackLastTeamReplyAt)) {
		dst.FallbackLastTeamReplyAt = src.FallbackLastTeamReplyAt
		dst.FallbackLastTeamReplyBy = src.FallbackLastTeamReplyBy
	}
}

func mergeEntries(a, b []BasecampCatchupEntry) []BasecampCatchupEntry {
	out := make([]BasecampCatchupEntry, 0, len(a)+len(b))
	seen := map[string]bool{}
	add := func(e BasecampCatchupEntry) {
		k := entryDedupeKey(e)
		if seen[k] {
			return
		}
		seen[k] = true
		out = append(out, e)
	}
	for _, e := range a {
		add(e)
	}
	for _, e := range b {
		add(e)
	}
	return out
}

func entryDedupeKey(e BasecampCatchupEntry) string {
	if e.ID != 0 {
		return "id:" + strconv.FormatInt(e.ID, 10)
	}
	return fmt.Sprintf("p:%d:t:%d:%s", e.Author.PersonID, e.CreatedAt.UTC().UnixNano(), strings.TrimSpace(entryPlainText(e)))
}

func sortEntriesChronological(entries []BasecampCatchupEntry) {
	sort.SliceStable(entries, func(i, j int) bool {
		if !entries[i].CreatedAt.Equal(entries[j].CreatedAt) {
			return entries[i].CreatedAt.Before(entries[j].CreatedAt)
		}
		return entries[i].ID < entries[j].ID
	})
}

func mergePeople(a, b []BasecampCatchupPerson) []BasecampCatchupPerson {
	out := make([]BasecampCatchupPerson, 0, len(a)+len(b))
	seen := map[string]bool{}
	add := func(p BasecampCatchupPerson) {
		k := personKey(p)
		if k == "" || seen[k] {
			return
		}
		seen[k] = true
		out = append(out, p)
	}
	for _, p := range a {
		add(p)
	}
	for _, p := range b {
		add(p)
	}
	return out
}

func personKey(p BasecampCatchupPerson) string {
	if p.PersonID != 0 {
		return "bc:" + strconv.FormatInt(p.PersonID, 10)
	}
	if p.UserID != "" {
		return "u:" + p.UserID
	}
	if p.SGID != "" {
		return "sgid:" + p.SGID
	}
	if n := strings.ToLower(strings.TrimSpace(p.Name)); n != "" {
		return "name:" + n
	}
	return ""
}

type catchupPeopleIndex struct {
	byID   map[int64]BasecampCatchupPerson
	bySGID map[string]BasecampCatchupPerson
	byName map[string]BasecampCatchupPerson
}

func buildCatchupPeopleIndex(threads []mergedCatchupThread, activity []BasecampCatchupTeamActivity) catchupPeopleIndex {
	idx := catchupPeopleIndex{
		byID:   map[int64]BasecampCatchupPerson{},
		bySGID: map[string]BasecampCatchupPerson{},
		byName: map[string]BasecampCatchupPerson{},
	}
	record := func(p BasecampCatchupPerson) {
		if p.PersonID != 0 {
			if prev, ok := idx.byID[p.PersonID]; !ok || (!prev.Team && p.Team) || (prev.UserID == "" && p.UserID != "") {
				idx.byID[p.PersonID] = p
			}
		}
		if p.SGID != "" {
			idx.bySGID[p.SGID] = p
		}
		if n := normalizeName(p.Name); n != "" {
			if prev, ok := idx.byName[n]; !ok || (!prev.Team && p.Team) {
				idx.byName[n] = p
			}
		}
	}
	for _, m := range threads {
		for _, a := range m.input.Assignees {
			record(a)
		}
		for _, e := range m.input.Entries {
			record(e.Author)
			for _, mn := range e.Mentions {
				record(mn)
			}
		}
	}
	for _, a := range activity {
		record(a.Author)
	}
	return idx
}

func buildCrossThreadIndexes(
	threads []mergedCatchupThread,
	activity []BasecampCatchupTeamActivity,
) (map[string][]BasecampCatchupTeamActivity, map[string]*mergedCatchupThread) {
	threadByKey := map[string]*mergedCatchupThread{}
	for i := range threads {
		m := &threads[i]
		for _, k := range m.allKeys {
			if _, ok := threadByKey[k]; !ok {
				threadByKey[k] = m
			}
		}
	}

	refs := map[string][]BasecampCatchupTeamActivity{}
	seenAct := map[string]bool{}
	addActivity := func(act BasecampCatchupTeamActivity) {
		if !act.Author.Team {
			return
		}
		actKey := fmt.Sprintf("%d:%d:%d", act.ThreadID, act.RecordingID, act.CreatedAt.UTC().UnixNano())
		if seenAct[actKey] {
			return
		}
		seenAct[actKey] = true

		urls := collectEntryURLs(act.ContentHTML, act.Text, act.LinkedURLs)
		for _, raw := range urls {
			for _, k := range basecampRecordingKeysFor(raw, "", 0, 0) {
				refs[k] = append(refs[k], act)
			}
		}
	}

	for _, a := range activity {
		addActivity(a)
	}
	// Also treat team-authored entries inside any input thread as potential cross-thread activity.
	for _, m := range threads {
		for _, e := range m.input.Entries {
			if !e.Author.Team {
				continue
			}
			addActivity(BasecampCatchupTeamActivity{
				RecordingID: e.ID,
				ThreadID:    m.input.RecordingID,
				ThreadTitle: m.input.Title,
				ThreadURL:   m.canonURL,
				CommentURL:  CanonicalBasecampThreadURL(e.AppURL),
				Author:      e.Author,
				CreatedAt:   e.CreatedAt,
				ContentHTML: e.ContentHTML,
				Text:        e.Text,
				LinkedURLs:  e.LinkedURLs,
			})
		}
	}
	for k := range refs {
		sort.SliceStable(refs[k], func(i, j int) bool {
			return refs[k][i].CreatedAt.After(refs[k][j].CreatedAt)
		})
	}
	return refs, threadByKey
}

func classifyOneCatchupThread(
	m *mergedCatchupThread,
	people catchupPeopleIndex,
	teamRefsByKey map[string][]BasecampCatchupTeamActivity,
	threadByKey map[string]*mergedCatchupThread,
	day time.Time,
	todayStr string,
	loc *time.Location,
) BasecampCatchupItem {
	in := m.input
	item := BasecampCatchupItem{
		CanonicalURL:   m.canonURL,
		RecordingID:    in.RecordingID,
		ProjectID:      in.ProjectID,
		ProjectName:    in.ProjectName,
		ListNames:      in.ListNames,
		Type:           in.Type,
		Title:          in.Title,
		TaskID:         in.TaskID,
		TaskRef:        in.TaskRef,
		DuplicateCount: m.dups,
	}
	if item.CanonicalURL == "" {
		item.CanonicalURL = SafeBasecampURL(in.AppURL)
	}

	if in.Closed {
		item.Status = CatchupStatusNoReplyNeeded
		item.Reason = CatchupReasonTodoClosed
		item.Urgency = CatchupUrgencyLow
		return item
	}

	substantive := substantiveEntries(in.Entries)
	lastTeamIdx := -1
	for i := len(substantive) - 1; i >= 0; i-- {
		if substantive[i].Author.Team {
			lastTeamIdx = i
			break
		}
	}

	// If full thread shows the team replied last, it is already answered.
	if len(substantive) > 0 && lastTeamIdx == len(substantive)-1 {
		last := substantive[lastTeamIdx]
		at := last.CreatedAt.UTC()
		item.Status = CatchupStatusAnswered
		item.Reason = CatchupReasonSameThreadReply
		item.Urgency = CatchupUrgencyLow
		item.AnsweredBy = last.Author.Name
		item.AnsweredAt = &at
		item.AnsweredInURL = m.canonURL
		item.AnsweredInTitle = in.Title
		return item
	}

	var extWindow []BasecampCatchupEntry
	var lastExternal *BasecampCatchupEntry
	var awaitingSince *time.Time

	if len(substantive) > 0 {
		extWindow = substantive[lastTeamIdx+1:]
		lastExternal = &extWindow[len(extWindow)-1]
		firstAt := extWindow[0].CreatedAt.UTC()
		awaitingSince = &firstAt
		item.LastAuthor = lastExternal.Author.Name
		item.LastAuthorClient = lastExternal.Author.Client || lastExternal.Author.External
		item.LastExcerpt = clipText(entryPlainText(*lastExternal), 280)
	} else if in.FallbackLastExternal != nil {
		item.LastAuthor = in.FallbackLastExternal.Name
		item.LastAuthorClient = in.FallbackLastExternal.Client || in.FallbackLastExternal.External
		item.LastExcerpt = in.FallbackLastExternal.Excerpt
		if in.FallbackLastExternal.At != nil {
			at := in.FallbackLastExternal.At.UTC()
			awaitingSince = &at
		}
		if in.FallbackLastTeamReplyAt != nil && (awaitingSince == nil || !in.FallbackLastTeamReplyAt.Before(*awaitingSince)) {
			at := in.FallbackLastTeamReplyAt.UTC()
			item.Status = CatchupStatusAnswered
			item.Reason = CatchupReasonSameThreadReply
			item.Urgency = CatchupUrgencyLow
			item.AnsweredBy = in.FallbackLastTeamReplyBy
			item.AnsweredAt = &at
			return item
		}
		if item.LastExcerpt != "" {
			synth := BasecampCatchupEntry{
				Author: BasecampCatchupPerson{
					PersonID: in.FallbackLastExternal.PersonID,
					Name:     in.FallbackLastExternal.Name,
					Client:   in.FallbackLastExternal.Client,
					External: in.FallbackLastExternal.External,
				},
				Text: item.LastExcerpt,
			}
			if awaitingSince != nil {
				synth.CreatedAt = *awaitingSince
			}
			extWindow = []BasecampCatchupEntry{synth}
			lastExternal = &extWindow[0]
		}
	}
	item.AwaitingSince = awaitingSince

	var lastExtAt time.Time
	if lastExternal != nil && !lastExternal.CreatedAt.IsZero() {
		lastExtAt = lastExternal.CreatedAt.UTC()
	} else if awaitingSince != nil {
		lastExtAt = *awaitingSince
	}

	// Rule: check whether a team member answered in another linked Basecamp thread.
	if ans := findCrossThreadAnswer(m, extWindow, lastExtAt, teamRefsByKey, threadByKey); ans != nil {
		at := ans.CreatedAt.UTC()
		item.Status = CatchupStatusAnswered
		item.Reason = CatchupReasonCrossThreadReply
		item.Urgency = CatchupUrgencyLow
		item.AnsweredBy = ans.Author.Name
		item.AnsweredAt = &at
		if ans.ThreadURL != "" {
			item.AnsweredInURL = ans.ThreadURL
		} else {
			item.AnsweredInURL = ans.CommentURL
		}
		item.AnsweredInTitle = ans.ThreadTitle
		return item
	}

	// Rule: check whether the last message is addressed to another external/client person.
	if lastExternal != nil && isAddressedOnlyToExternal(*lastExternal, people) {
		item.Status = CatchupStatusNoReplyNeeded
		item.Reason = CatchupReasonAddressedToClient
		item.Urgency = CatchupUrgencyLow
		return item
	}

	// Rule: distinguish real pending requests from status notes, FYI updates, and acknowledgments.
	if reason := classifyNonRequestReason(extWindow); reason != "" {
		item.Status = CatchupStatusNoReplyNeeded
		item.Reason = reason
		item.Urgency = CatchupUrgencyLow
		return item
	}

	// Pending request: extract due date, urgency, assignee, summary, and proposed cac action.
	item.Status = CatchupStatusPending
	item.Reason = CatchupReasonPendingRequest

	dueOn := resolveDueOn(in.DueOn, extWindow, day, loc)
	item.DueOn = dueOn
	item.Overdue = dueOn != "" && dueOn < todayStr

	urgency, score := computeUrgency(in.Title, extWindow, dueOn, awaitingSince, day, loc)
	item.Urgency = urgency
	item.UrgencyScore = score

	assigneeID, assigneeName := resolveCatchupAssignee(in, extWindow, people)
	item.AssigneeUserID = assigneeID
	item.AssigneeName = assigneeName

	reqWhat := extractRequestedWhat(in.Title, extWindow)
	item.RequestedWhat = reqWhat
	item.ProposedAction = buildCatchupProposal(in, m.canonURL, reqWhat, urgency, dueOn, assigneeID, assigneeName)
	return item
}

func substantiveEntries(entries []BasecampCatchupEntry) []BasecampCatchupEntry {
	out := make([]BasecampCatchupEntry, 0, len(entries))
	for _, e := range entries {
		if !e.Author.Team && e.Author.NoReplyExpected {
			continue
		}
		out = append(out, e)
	}
	return out
}

func findCrossThreadAnswer(
	m *mergedCatchupThread,
	extWindow []BasecampCatchupEntry,
	lastExtAt time.Time,
	teamRefsByKey map[string][]BasecampCatchupTeamActivity,
	threadByKey map[string]*mergedCatchupThread,
) *BasecampCatchupTeamActivity {
	// 1) Inbound: a team comment/recording at or after lastExtAt references this thread.
	for _, k := range m.allKeys {
		for _, act := range teamRefsByKey[k] {
			if act.ThreadID != 0 && act.ThreadID == m.input.RecordingID {
				continue
			}
			if !lastExtAt.IsZero() && act.CreatedAt.Before(lastExtAt) {
				continue
			}
			cp := act
			return &cp
		}
	}

	// 2) Outbound: an external entry in the unanswered window links another thread that received a team reply after lastExtAt.
	for _, e := range extWindow {
		for _, raw := range collectEntryURLs(e.ContentHTML, e.Text, e.LinkedURLs) {
			for _, k := range basecampRecordingKeysFor(raw, m.input.OrgID, 0, 0) {
				target, ok := threadByKey[k]
				if !ok || target.input.RecordingID == m.input.RecordingID {
					continue
				}
				if reply := latestTeamReply(target.input); reply != nil {
					if lastExtAt.IsZero() || !reply.CreatedAt.Before(lastExtAt) {
						return &BasecampCatchupTeamActivity{
							RecordingID: reply.ID,
							ThreadID:    target.input.RecordingID,
							ThreadTitle: target.input.Title,
							ThreadURL:   target.canonURL,
							Author:      reply.Author,
							CreatedAt:   reply.CreatedAt,
						}
					}
				}
			}
		}
	}
	return nil
}

func latestTeamReply(in BasecampCatchupThreadInput) *BasecampCatchupEntry {
	for i := len(in.Entries) - 1; i >= 0; i-- {
		if in.Entries[i].Author.Team {
			cp := in.Entries[i]
			return &cp
		}
	}
	if in.FallbackLastTeamReplyAt != nil {
		return &BasecampCatchupEntry{
			CreatedAt: *in.FallbackLastTeamReplyAt,
			Author:    BasecampCatchupPerson{Name: in.FallbackLastTeamReplyBy, Team: true},
		}
	}
	return nil
}

var reAtMention = regexp.MustCompile(`(?:^|[\s(])@([A-Za-zÀ-ÿ][A-Za-zÀ-ÿ0-9._-]*(?:\s+[A-Za-zÀ-ÿ][A-Za-zÀ-ÿ0-9._-]*)?)`)

func resolvedMentions(e BasecampCatchupEntry, people catchupPeopleIndex) []BasecampCatchupPerson {
	var out []BasecampCatchupPerson
	seen := map[string]bool{}
	add := func(p BasecampCatchupPerson) {
		k := personKey(p)
		if k == "" || seen[k] {
			return
		}
		seen[k] = true
		out = append(out, p)
	}
	for _, mn := range e.Mentions {
		if p, ok := people.byID[mn.PersonID]; ok && mn.PersonID != 0 {
			add(p)
		} else {
			add(mn)
		}
	}
	if e.ContentHTML != "" {
		for _, bm := range ExtractBasecampMentions(e.ContentHTML) {
			if bm.PersonID != 0 {
				if p, ok := people.byID[bm.PersonID]; ok {
					add(p)
					continue
				}
			}
			if bm.SGID != "" {
				if p, ok := people.bySGID[bm.SGID]; ok {
					add(p)
				}
			}
		}
	}
	plain := entryMarkdownText(e)
	for _, m := range reAtMention.FindAllStringSubmatch(plain, -1) {
		cand := normalizeName(m[1])
		if p, ok := people.byName[cand]; ok {
			add(p)
			continue
		}
		// Try single first token when a two-word slice captured a trailing verb.
		if first, _, hasSpace := strings.Cut(cand, " "); hasSpace {
			if p, ok := people.byName[first]; ok {
				add(p)
			}
		}
	}
	return out
}

func isAddressedOnlyToExternal(last BasecampCatchupEntry, people catchupPeopleIndex) bool {
	mentions := resolvedMentions(last, people)
	if len(mentions) == 0 {
		return false
	}
	hasOtherExternal := false
	for _, mn := range mentions {
		if mn.Team {
			return false
		}
		if (mn.External || mn.Client) && mn.PersonID != last.Author.PersonID && normalizeName(mn.Name) != normalizeName(last.Author.Name) {
			hasOtherExternal = true
		}
	}
	if !hasOtherExternal {
		return false
	}
	// If the text is a pure acknowledgment, let classifyNonRequestReason label it acknowledgment;
	// otherwise it's an ask/note directed to another client person.
	return true
}

func classifyNonRequestReason(extWindow []BasecampCatchupEntry) string {
	if len(extWindow) == 0 {
		return ""
	}
	latest := extWindow[len(extWindow)-1]
	latestText := strings.TrimSpace(entryPlainText(latest))

	// Explicit self-resolution or cancellation in the latest comment closes the whole window.
	if isSelfResolved(latestText) && !hasQuestion(latestText) {
		return CatchupReasonStatusNote
	}

	// If any earlier unanswered external message asked a real question or request and the latest
	// message didn't withdraw it, keep the thread pending unless all messages are non-requests.
	allAck := true
	anyPending := false
	for _, e := range extWindow {
		txt := strings.TrimSpace(entryPlainText(e))
		if txt == "" {
			// A bare upload/document with no text often expects review/confirmation.
			allAck = false
			anyPending = true
			continue
		}
		if isPureAcknowledgment(txt) {
			continue
		}
		allAck = false
		if isStatusOrFYI(txt) && !hasQuestion(txt) && !hasTeamAskSignal(txt) {
			continue
		}
		anyPending = true
	}
	if allAck {
		return CatchupReasonAcknowledgment
	}
	if !anyPending {
		return CatchupReasonStatusNote
	}
	return ""
}

var (
	reStripLeadingMention = regexp.MustCompile(`^(?:@[A-Za-zÀ-ÿ0-9._-]+(?:\s+[A-Za-zÀ-ÿ0-9._-]+)?[,:\s]+)+`)
	rePunctTrim           = regexp.MustCompile(`^[\s!.,:;¡¿\-_]+|[\s!.,:;¡¿\-_]+$`)
)

func stripSalutation(s string) string {
	s = strings.TrimSpace(s)
	s = reStripLeadingMention.ReplaceAllString(s, "")
	return strings.TrimSpace(s)
}

func hasQuestion(s string) bool {
	return strings.ContainsAny(s, "?¿")
}

func isPureAcknowledgment(s string) bool {
	if hasQuestion(s) {
		return false
	}
	clean := strings.ToLower(rePunctTrim.ReplaceAllString(stripSalutation(s), ""))
	if clean == "" {
		return false
	}
	if len([]rune(clean)) > 80 {
		return false
	}
	acks := []string{
		"thanks", "thank you", "thx", "ty", "gracias", "muchas gracias", "mil gracias",
		"got it", "noted", "understood", "entendido", "enterado", "enterada",
		"ok", "okay", "vale", "de acuerdo", "perfecto", "perfect", "awesome", "great",
		"genial", "excelente", "listo", "recibido", "received", "sounds good",
		"looks good", "all good", "todo bien", "super", "súper", "copy that",
		"gracias, entendido", "gracias, perfecto", "perfecto, gracias", "genial, gracias",
		"ok gracias", "ok, gracias", "thanks, got it", "got it, thanks", "sounds good, thanks",
	}
	for _, a := range acks {
		if clean == a {
			return true
		}
	}
	return false
}

func isSelfResolved(s string) bool {
	low := strings.ToLower(s)
	phrases := []string{
		"nevermind", "never mind", "disregard", "already fixed", "we fixed it", "issue resolved",
		"problem solved", "no longer needed", "all set now", "no action needed",
		"ya quedó", "ya quedo", "ya lo resolvimos", "ya se resolvió", "ya se resolvio",
		"no hace falta", "ya no es necesario", "cancelamos esto", "caso cerrado", "omitir",
	}
	for _, p := range phrases {
		if strings.Contains(low, p) {
			return true
		}
	}
	return false
}

func isStatusOrFYI(s string) bool {
	low := strings.ToLower(strings.TrimSpace(stripSalutation(s)))
	prefixes := []string{
		"fyi", "for your information", "para su conocimiento", "status update", "status:",
		"update:", "actualización", "actualizacion", "avance:", "avances:", "nota:", "note:",
		"just an update", "keeping you posted", "solo para avisar", "sólo para avisar",
		"les aviso", "te aviso", "les comparto", "te comparto", "solo informando", "sólo informando",
	}
	for _, p := range prefixes {
		if strings.HasPrefix(low, p) {
			return true
		}
	}
	markers := []string{
		"no action needed", "no requiere acción", "no requiere accion", "sin acción requerida",
		"para que estén enterados", "para que esten enterados", "de nuestro lado ya quedó",
		"de nuestro lado ya quedo", "lo vemos internamente", "we will handle this internally",
		"we're handling this", "we are working on it", "estamos trabajando en ello",
		"queda pendiente de nuestro lado", "already completed on our side",
	}
	for _, m := range markers {
		if strings.Contains(low, m) {
			return true
		}
	}
	return false
}

func hasTeamAskSignal(s string) bool {
	low := strings.ToLower(s)
	signals := []string{
		"can you", "could you", "would you", "will you", "please", "por favor",
		"need you", "we need", "necesitamos", "favor de", "help", "ayuda", "ayúdenos",
		"review", "revisar", "revisen", "check", "checar", "chequen", "confirm", "confirmar", "confirmen",
		"approve", "aprobar", "aprueben", "send us", "envíen", "envien", "mándenos", "mandenos",
		"let me know", "let us know", "avísenme", "avisenme", "avísenos", "avisenos",
		"fix", "corregir", "corrijan", "update us", "deploy", "desplegar", "urgente", "urgent", "asap",
	}
	for _, sig := range signals {
		if strings.Contains(low, sig) {
			return true
		}
	}
	return false
}

var (
	reISODate = regexp.MustCompile(`\b(20\d{2}-\d{2}-\d{2})\b`)
	reDMYDate = regexp.MustCompile(`\b(\d{1,2})/(\d{1,2})/(20\d{2})\b`)
)

func resolveDueOn(todoDue string, extWindow []BasecampCatchupEntry, day time.Time, loc *time.Location) string {
	if t, err := time.Parse("2006-01-02", strings.TrimSpace(todoDue)); err == nil {
		return t.Format("2006-01-02")
	}
	for i := len(extWindow) - 1; i >= 0; i-- {
		ref := day
		if !extWindow[i].CreatedAt.IsZero() {
			ref = DayOf(extWindow[i].CreatedAt, loc)
		}
		if d := extractDateFromText(entryPlainText(extWindow[i]), ref); d != "" {
			return d
		}
	}
	return ""
}

func extractDateFromText(text string, refDay time.Time) string {
	if m := reISODate.FindStringSubmatch(text); m != nil {
		if t, err := time.Parse("2006-01-02", m[1]); err == nil {
			return t.Format("2006-01-02")
		}
	}
	if m := reDMYDate.FindStringSubmatch(text); m != nil {
		d, _ := strconv.Atoi(m[1])
		mo, _ := strconv.Atoi(m[2])
		y, _ := strconv.Atoi(m[3])
		if mo >= 1 && mo <= 12 && d >= 1 && d <= 31 {
			t := time.Date(y, time.Month(mo), d, 0, 0, 0, 0, time.UTC)
			if t.Day() == d && int(t.Month()) == mo {
				return t.Format("2006-01-02")
			}
		}
	}
	low := strings.ToLower(text)
	switch {
	case containsWordOrPhrase(low, "today", "hoy", "eod", "end of day", "para hoy"):
		return DayString(refDay)
	case containsWordOrPhrase(low, "tomorrow", "mañana"):
		return DayString(refDay.AddDate(0, 0, 1))
	}
	weekdays := []struct {
		wd      time.Weekday
		phrases []string
	}{
		{time.Monday, []string{"by monday", "this monday", "para el lunes", "el lunes"}},
		{time.Tuesday, []string{"by tuesday", "this tuesday", "para el martes", "el martes"}},
		{time.Wednesday, []string{"by wednesday", "this wednesday", "para el miércoles", "para el miercoles", "el miércoles", "el miercoles"}},
		{time.Thursday, []string{"by thursday", "this thursday", "para el jueves", "el jueves"}},
		{time.Friday, []string{"by friday", "this friday", "para el viernes", "el viernes"}},
	}
	for _, w := range weekdays {
		if containsWordOrPhrase(low, w.phrases...) {
			offset := (int(w.wd) - int(refDay.Weekday()) + 7) % 7
			return DayString(refDay.AddDate(0, 0, offset))
		}
	}
	return ""
}

func containsWordOrPhrase(low string, phrases ...string) bool {
	for _, p := range phrases {
		idx := strings.Index(low, p)
		if idx < 0 {
			continue
		}
		beforeOK := idx == 0 || !isWordRune(rune(low[idx-1]))
		end := idx + len(p)
		afterOK := end == len(low) || !isWordRune(rune(low[end]))
		if beforeOK && afterOK {
			return true
		}
	}
	return false
}

func isWordRune(r rune) bool {
	return (r >= 'a' && r <= 'z') || (r >= '0' && r <= '9')
}

func computeUrgency(title string, extWindow []BasecampCatchupEntry, dueOn string, awaitingSince *time.Time, day time.Time, loc *time.Location) (string, int) {
	todayStr := DayString(day)
	combined := strings.ToLower(title)
	for _, e := range extWindow {
		combined += " " + strings.ToLower(entryPlainText(e))
	}

	urgentKeywords := []string{
		"urgent", "urgente", "asap", "blocker", "bloqueante", "bloqueado", "blocked",
		"critical", "crítico", "critico", "outage", "caído", "caido", "production down",
		"immediately", "inmediato", "hoy mismo", "eod",
	}
	highKeywords := []string{
		"soon", "pronto", "cuanto antes", "priority", "prioridad", "prioritario",
		"important", "importante", "tomorrow", "mañana", "esta semana", "this week",
	}

	daysWaiting := 0
	bizWaiting := 0
	if awaitingSince != nil && !awaitingSince.IsZero() {
		sinceDay := DayOf(*awaitingSince, loc)
		if !sinceDay.After(day) {
			daysWaiting = int(day.Sub(sinceDay).Hours() / 24)
			bizWaiting = BusinessDaysBetween(sinceDay, day)
		}
	}

	var dueDeltaDays *int
	var dueBizDays *int
	if dueOn != "" {
		if dt, err := time.Parse("2006-01-02", dueOn); err == nil {
			d := int(dt.Sub(day).Hours() / 24)
			dueDeltaDays = &d
			b := 0
			if !dt.Before(day) {
				b = BusinessDaysBetween(day, dt)
			}
			dueBizDays = &b
		}
	}

	urgency := CatchupUrgencyNormal
	base := 200

	isUrgent := (dueOn != "" && dueOn <= todayStr) ||
		containsAnyPhrase(combined, urgentKeywords) ||
		bizWaiting >= 5 || daysWaiting >= 7

	isHigh := (dueDeltaDays != nil && *dueDeltaDays >= 1 && (dueBizDays != nil && *dueBizDays <= 2 || *dueDeltaDays <= 3)) ||
		containsAnyPhrase(combined, highKeywords) ||
		bizWaiting >= 2 || daysWaiting >= 3

	switch {
	case isUrgent:
		urgency = CatchupUrgencyUrgent
		base = 400
	case isHigh:
		urgency = CatchupUrgencyHigh
		base = 300
	}

	score := base + min(daysWaiting, 45)
	if dueOn != "" && dueOn < todayStr {
		score += 50
	}
	return urgency, score
}

func containsAnyPhrase(low string, phrases []string) bool {
	for _, p := range phrases {
		if strings.Contains(low, p) {
			return true
		}
	}
	return false
}

func resolveCatchupAssignee(in BasecampCatchupThreadInput, extWindow []BasecampCatchupEntry, people catchupPeopleIndex) (string, string) {
	// 1) Explicit team mention in the unanswered external window (latest first).
	for i := len(extWindow) - 1; i >= 0; i-- {
		for _, mn := range resolvedMentions(extWindow[i], people) {
			if mn.Team && mn.UserID != "" {
				return mn.UserID, mn.Name
			}
		}
	}
	// 2) Linked cac task assignee.
	if in.TaskAssigneeID != "" {
		return in.TaskAssigneeID, in.TaskAssigneeName
	}
	// 3) Basecamp to-do/card team assignee.
	for _, a := range in.Assignees {
		if a.Team && a.UserID != "" {
			return a.UserID, a.Name
		}
	}
	// 4) Team member who replied most recently in this thread.
	for i := len(in.Entries) - 1; i >= 0; i-- {
		if in.Entries[i].Author.Team && in.Entries[i].Author.UserID != "" {
			return in.Entries[i].Author.UserID, in.Entries[i].Author.Name
		}
	}
	// 5) Fallback to the user who linked the Basecamp project.
	if in.LinkedByID != "" {
		return in.LinkedByID, in.LinkedByName
	}
	return "", ""
}

func extractRequestedWhat(title string, extWindow []BasecampCatchupEntry) string {
	for i := len(extWindow) - 1; i >= 0; i-- {
		txt := strings.TrimSpace(entryPlainText(extWindow[i]))
		if txt != "" && !isPureAcknowledgment(txt) {
			return clipText(strings.Join(strings.Fields(txt), " "), 240)
		}
	}
	return clipText(strings.TrimSpace(title), 240)
}

func buildCatchupProposal(
	in BasecampCatchupThreadInput,
	canonURL, requestedWhat, urgency, dueOn, assigneeID, assigneeName string,
) *BasecampCatchupProposal {
	title := strings.TrimSpace(in.Title)
	if title == "" {
		title = clipText(requestedWhat, 120)
	}
	if in.TaskID != "" {
		rk := inferRequestKind(requestedWhat)
		return &BasecampCatchupProposal{
			Kind:           CatchupActionCreateRequest,
			RequestKind:    rk,
			TaskID:         in.TaskID,
			TaskRef:        in.TaskRef,
			Title:          title,
			Summary:        requestedWhat,
			Priority:       urgency,
			DueOn:          dueOn,
			AssigneeUserID: assigneeID,
			AssigneeName:   assigneeName,
		}
	}
	desc := requestedWhat
	if canonURL != "" {
		if desc != "" {
			desc += "\n\n**Basecamp:** " + canonURL
		} else {
			desc = "**Basecamp:** " + canonURL
		}
	}
	return &BasecampCatchupProposal{
		Kind:           CatchupActionCreateTask,
		Title:          title,
		Summary:        requestedWhat,
		Description:    desc,
		Priority:       urgency,
		DueOn:          dueOn,
		AssigneeUserID: assigneeID,
		AssigneeName:   assigneeName,
	}
}

func inferRequestKind(text string) string {
	low := strings.ToLower(text)
	switch {
	case containsAnyPhrase(low, []string{"decide", "decidir", "decisión", "decision", "option", "opción", "opcion", "approve", "aprobar", "aprueben"}):
		return string(RequestDecide)
	case containsAnyPhrase(low, []string{"access", "acceso", "credential", "credencial", "password", "archivo", "file", "send", "enviar", "mandar", "provide", "compartir"}):
		return string(RequestObtain)
	case containsAnyPhrase(low, []string{"test", "probar", "prueben", "qa", "verify", "verificar"}):
		return string(RequestTest)
	default:
		return string(RequestApproveMessage)
	}
}

func sortCatchupItems(items []BasecampCatchupItem) {
	statusRank := func(s string) int {
		switch s {
		case CatchupStatusPending:
			return 0
		case CatchupStatusAnswered:
			return 1
		default:
			return 2
		}
	}
	sort.SliceStable(items, func(i, j int) bool {
		a, b := items[i], items[j]
		ra, rb := statusRank(a.Status), statusRank(b.Status)
		if ra != rb {
			return ra < rb
		}
		if a.Status == CatchupStatusPending {
			if a.UrgencyScore != b.UrgencyScore {
				return a.UrgencyScore > b.UrgencyScore
			}
			if a.Overdue != b.Overdue {
				return a.Overdue
			}
			if a.DueOn != b.DueOn {
				if a.DueOn == "" {
					return false
				}
				if b.DueOn == "" {
					return true
				}
				return a.DueOn < b.DueOn
			}
		}
		if !timesEqualPtr(a.AwaitingSince, b.AwaitingSince) {
			if a.AwaitingSince == nil {
				return false
			}
			if b.AwaitingSince == nil {
				return true
			}
			return a.AwaitingSince.Before(*b.AwaitingSince)
		}
		return a.CanonicalURL < b.CanonicalURL
	})
}

func timesEqualPtr(a, b *time.Time) bool {
	if a == nil && b == nil {
		return true
	}
	if a == nil || b == nil {
		return false
	}
	return a.Equal(*b)
}

func entryPlainText(e BasecampCatchupEntry) string {
	if strings.TrimSpace(e.Text) != "" {
		return strings.TrimSpace(e.Text)
	}
	if strings.TrimSpace(e.ContentHTML) != "" {
		return BasecampPlainText(e.ContentHTML, 0)
	}
	return ""
}

func entryMarkdownText(e BasecampCatchupEntry) string {
	if strings.TrimSpace(e.ContentHTML) != "" {
		return BasecampMarkdown(e.ContentHTML)
	}
	return strings.TrimSpace(e.Text)
}

func collectEntryURLs(htmlBody, textBody string, extra []string) []string {
	var out []string
	seen := map[string]bool{}
	add := func(raw string) {
		c := CanonicalBasecampThreadURL(raw)
		if c == "" || seen[c] {
			return
		}
		seen[c] = true
		out = append(out, c)
	}
	for _, u := range extra {
		add(u)
	}
	for _, u := range BasecampURLsIn(html.UnescapeString(htmlBody)) {
		add(u)
	}
	for _, u := range BasecampURLsIn(textBody) {
		add(u)
	}
	return out
}

func uniqueNonEmpty(in []string) []string {
	out := make([]string, 0, len(in))
	seen := map[string]bool{}
	for _, s := range in {
		s = strings.TrimSpace(s)
		if s == "" || seen[s] {
			continue
		}
		seen[s] = true
		out = append(out, s)
	}
	return out
}

func normalizeName(s string) string {
	return strings.ToLower(strings.Join(strings.Fields(s), " "))
}

func clipText(s string, maxRunes int) string {
	r := []rune(strings.TrimSpace(s))
	if maxRunes > 0 && len(r) > maxRunes {
		return strings.TrimSpace(string(r[:maxRunes])) + "…"
	}
	return string(r)
}
