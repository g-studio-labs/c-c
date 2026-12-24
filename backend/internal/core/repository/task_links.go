package repository

import (
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"errors"
	"slices"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/google/uuid"
	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

var (
	ErrTaskLinkTarget   = errors.New("the page or section does not exist in this organization")
	ErrTaskLinkNotFound = errors.New("link not found")
	ErrTaskLinkRemoved  = errors.New("the linked page or section was removed")
)

// EnsureTaskLinkIndex: one typed link per task and target, also under two
// writers at once. Safe to run twice. Undo: DROP INDEX idx_graph_links_typed.
func EnsureTaskLinkIndex(db *gorm.DB) error {
	return db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_graph_links_typed ON graph_links (from_id, to_kind, to_id)
		WHERE rel IN ('satisfies', 'planned_in', 'documents')`).Error
}

// linkTarget: the current state of a linked page or section.
type linkTarget struct {
	PageID, SectionID string
	Tab               domain.DocTabKey
	OwnerKind         domain.DocOwnerKind
	OwnerID           string
	Title, Heading    string
	Node              string
	Level             int
	Hash              string
	Removed           bool
}

func contentHash(s string) string {
	sum := sha256.Sum256([]byte(strings.TrimSpace(s)))
	return hex.EncodeToString(sum[:])
}

// sectionContent: what hangs under a section's title, subsections included.
func sectionContent(lines []string, p domain.ParsedSection) (string, bool) {
	end := min(p.EndLine, len(lines))
	if p.StartLine+1 >= end {
		return "", true
	}
	return strings.Join(lines[p.StartLine+1:end], "\n"), true
}

type parsedBody struct {
	parsed []domain.ParsedSection
	lines  []string
}

func parseBody(body string) *parsedBody {
	return &parsedBody{parsed: domain.SplitSections(body), lines: strings.Split(body, "\n")}
}

// pageHashes remembers the section hashes of a page version (its id and
// BodyHash), so opening a task does not load and parse the same pages again.
var pageHashes = struct {
	sync.Mutex
	byVersion map[string]map[int]sectionHash
}{byVersion: map[string]map[int]sectionHash{}}

const pageHashesMax = 2000

type sectionHash struct{ heading, hash string }

func hashSections(body string) map[int]sectionHash {
	b := parseBody(body)
	out := make(map[int]sectionHash, len(b.parsed))
	for i, p := range b.parsed {
		content, _ := sectionContent(b.lines, p)
		out[i] = sectionHash{heading: p.Heading, hash: contentHash(content)}
	}
	return out
}

// pageSectionHashes returns, per page id, its sections' hashes by ordinal.
func (r *TaskRepository) pageSectionHashes(pages []domain.DocPage) (map[string]map[int]sectionHash, error) {
	out := map[string]map[int]sectionHash{}
	var missing []string
	pageHashes.Lock()
	for _, p := range pages {
		if h, ok := pageHashes.byVersion[p.ID+"/"+p.BodyHash]; ok && p.BodyHash != "" {
			out[p.ID] = h
		} else {
			missing = append(missing, p.ID)
		}
	}
	pageHashes.Unlock()
	if len(missing) == 0 {
		return out, nil
	}
	var rows []domain.DocPage
	if err := r.db.Unscoped().Select("id, body, body_hash").Where("id IN ?", missing).Find(&rows).Error; err != nil {
		return nil, err
	}
	for _, p := range rows {
		out[p.ID] = hashSections(p.Body)
	}
	pageHashes.Lock()
	defer pageHashes.Unlock()
	if len(pageHashes.byVersion)+len(rows) > pageHashesMax {
		clear(pageHashes.byVersion)
	}
	for _, p := range rows {
		if p.BodyHash != "" {
			pageHashes.byVersion[p.ID+"/"+p.BodyHash] = out[p.ID]
		}
	}
	return out, nil
}

// targets resolves many linked pages and sections of one org in a fixed number
// of queries, keyed by their id. What is not of that org is not returned.
func (r *TaskRepository) targets(orgID string, pageIDs, sectionIDs []string) (map[string]linkTarget, error) {
	out := map[string]linkTarget{}
	sections, err := r.linkedSections(orgID, sectionIDs)
	if err != nil {
		return nil, err
	}
	allPages := slices.Clone(pageIDs)
	for _, s := range sections {
		if s.PageID != nil {
			allPages = append(allPages, *s.PageID)
		}
	}
	pages := map[string]domain.DocPage{}
	if len(allPages) > 0 {
		var rows []domain.DocPage
		if err := r.db.Unscoped().Select("id, doc_id, title, body_hash, deleted_at").
			Where("org_id = ? AND id IN ?", orgID, allPages).Find(&rows).Error; err != nil {
			return nil, err
		}
		for _, p := range rows {
			pages[p.ID] = p
		}
	}
	var docIDs []string
	for _, p := range pages {
		docIDs = append(docIDs, p.DocID)
	}
	for _, s := range sections {
		docIDs = append(docIDs, s.DocID)
	}
	type owner struct {
		ID        string
		OwnerKind domain.DocOwnerKind
		OwnerID   string
		Node      string
	}
	docs := map[string]owner{}
	if len(docIDs) > 0 {
		var rows []owner
		if err := r.db.Raw(`SELECT d.id, d.owner_kind, d.owner_id, `+nodeName+` AS node FROM docs d`+nodeJoins+`
			WHERE d.org_id = ? AND d.id IN ?`, orgID, docIDs).Scan(&rows).Error; err != nil {
			return nil, err
		}
		for _, d := range rows {
			docs[d.ID] = d
		}
	}
	tabDocs := []string{}
	for _, s := range sections {
		if s.PageID == nil {
			tabDocs = append(tabDocs, s.DocID)
		}
	}
	tabs := map[string]string{}
	if len(tabDocs) > 0 {
		var rows []domain.DocTab
		if err := r.db.Where("doc_id IN ?", tabDocs).Find(&rows).Error; err != nil {
			return nil, err
		}
		for _, t := range rows {
			tabs[t.DocID+"/"+string(t.Key)] = t.Body
		}
	}
	var sectioned []domain.DocPage
	for _, sec := range sections {
		if sec.PageID != nil {
			if p, ok := pages[*sec.PageID]; ok && sec.RemovedAt == nil && !p.DeletedAt.Valid {
				sectioned = append(sectioned, p)
			}
		}
	}
	slices.SortFunc(sectioned, func(a, b domain.DocPage) int { return strings.Compare(a.ID, b.ID) })
	sectioned = slices.CompactFunc(sectioned, func(a, b domain.DocPage) bool { return a.ID == b.ID })
	hashes, err := r.pageSectionHashes(sectioned)
	if err != nil {
		return nil, err
	}
	if len(pageIDs) > 0 {
		var rows []domain.DocPage
		if err := r.db.Unscoped().Select("id, body").Where("org_id = ? AND id IN ?", orgID, pageIDs).Find(&rows).Error; err != nil {
			return nil, err
		}
		for _, row := range rows {
			p := pages[row.ID]
			d := docs[p.DocID]
			out[row.ID] = linkTarget{PageID: row.ID, OwnerKind: d.OwnerKind, OwnerID: d.OwnerID, Title: p.Title, Node: d.Node,
				Hash: contentHash(row.Body), Removed: p.DeletedAt.Valid}
		}
	}
	tabHashes := map[string]map[int]sectionHash{}
	for _, s := range sections {
		d := docs[s.DocID]
		t := linkTarget{SectionID: s.ID, OwnerKind: d.OwnerKind, OwnerID: d.OwnerID, Heading: s.Heading, Level: s.Level,
			Node: d.Node, Removed: s.RemovedAt != nil}
		var current map[int]sectionHash
		if s.PageID != nil {
			p, ok := pages[*s.PageID]
			t.PageID, t.Title = *s.PageID, p.Title
			t.Removed = t.Removed || !ok || p.DeletedAt.Valid
			current = hashes[*s.PageID]
		} else {
			t.Tab, t.Title = s.Tab, string(s.Tab)
			key := s.DocID + "/" + string(s.Tab)
			if tabHashes[key] == nil {
				tabHashes[key] = hashSections(tabs[key])
			}
			current = tabHashes[key]
		}
		if !t.Removed {
			h, ok := current[s.Ordinal]
			t.Removed = !ok || h.heading != s.Heading
			t.Hash = h.hash
		}
		out[s.ID] = t
	}
	return out, nil
}

// scanRows reads a query by hand: mapping hundreds of rows into structs by
// reflection was most of the time a task with many links took to open.
func (r *TaskRepository) scanRows(each func(*sql.Rows) error, query string, args ...any) error {
	rows, err := r.db.Raw(query, args...).Rows()
	if err != nil {
		return err
	}
	defer rows.Close()
	for rows.Next() {
		if err := each(rows); err != nil {
			return err
		}
	}
	return rows.Err()
}

func (r *TaskRepository) typedLinks(orgID string, taskIDs []string) ([]domain.GraphLink, error) {
	var out []domain.GraphLink
	if len(taskIDs) == 0 {
		return out, nil
	}
	err := r.scanRows(func(rows *sql.Rows) error {
		var l domain.GraphLink
		var hash, title, heading, reviewer sql.NullString
		err := rows.Scan(&l.ID, &l.FromID, &l.Rel, &l.ToKind, &l.ToID, &hash, &title, &heading, &l.ReviewedAt, &reviewer, &l.CreatedAt)
		l.LinkedHash, l.ToTitle, l.ToHeading, l.ReviewedBy = hash.String, title.String, heading.String, reviewer.String
		out = append(out, l)
		return err
	}, `SELECT id, from_id, rel, to_kind, to_id, linked_hash, to_title, to_heading, reviewed_at, reviewed_by, created_at
		FROM graph_links WHERE org_id = ? AND from_kind = ? AND from_id IN ? AND rel IN ? ORDER BY created_at, id`,
		orgID, domain.EntityTask, taskIDs, domain.TaskDocRelations)
	return out, err
}

func (r *TaskRepository) linkedSections(orgID string, ids []string) ([]domain.DocSection, error) {
	var out []domain.DocSection
	if len(ids) == 0 {
		return out, nil
	}
	err := r.scanRows(func(rows *sql.Rows) error {
		var s domain.DocSection
		err := rows.Scan(&s.ID, &s.DocID, &s.Tab, &s.PageID, &s.Heading, &s.Level, &s.Ordinal, &s.RemovedAt)
		out = append(out, s)
		return err
	}, `SELECT id, doc_id, tab, page_id, heading, level, ordinal, removed_at
		FROM doc_sections WHERE org_id = ? AND id IN ?`, orgID, ids)
	return out, err
}

func splitTargets(rows []domain.GraphLink) (pages, sections []string) {
	for _, l := range rows {
		if l.ToKind == domain.EntityPage {
			pages = append(pages, l.ToID)
		} else {
			sections = append(sections, l.ToID)
		}
	}
	return pages, sections
}

func linkURL(t linkTarget) string {
	u := "/tasks?doc=" + string(t.OwnerKind) + ":" + t.OwnerID
	if t.PageID != "" {
		u += "&page=" + t.PageID
	} else if t.Tab != "" {
		u += "&tab=" + string(t.Tab)
	}
	if t.SectionID != "" {
		u += "&section=" + t.SectionID
	}
	return u
}

// TaskLinks: the typed links of a task, plus the requirements of the
// deliverables above it, marked as inherited. A target the task links itself
// is not repeated.
func (r *TaskRepository) TaskLinks(task *domain.Task) ([]domain.TaskDocLink, error) {
	chain, _ := r.taskAncestorChain(task, true)
	ids := make([]string, len(chain))
	for i, n := range chain {
		ids[i] = n.task.ID
	}
	rows, err := r.typedLinks(task.OrgID, ids)
	if err != nil || len(rows) == 0 {
		return nil, err
	}
	rank := map[string]int{}
	for i, id := range ids {
		rank[id] = i
	}
	sort.SliceStable(rows, func(i, j int) bool {
		if a, b := rank[rows[i].FromID], rank[rows[j].FromID]; a != b {
			return a < b
		}
		return slices.Index(domain.TaskDocRelations, rows[i].Rel) < slices.Index(domain.TaskDocRelations, rows[j].Rel)
	})
	pages, sections := splitTargets(rows)
	targets, err := r.targets(task.OrgID, pages, sections)
	if err != nil {
		return nil, err
	}
	var reviewers []string
	for _, l := range rows {
		if l.ReviewedBy != "" {
			reviewers = append(reviewers, l.ReviewedBy)
		}
	}
	names := r.authorNames(reviewers)
	refs := map[string]string{}
	for _, n := range chain[1:] {
		refs[n.task.ID] = r.taskDisplayRef(n.task)
	}
	seen := map[string]bool{}
	var out []domain.TaskDocLink
	for _, l := range rows {
		inherited := l.FromID != task.ID
		if seen[l.ToID] || (inherited && l.Rel != domain.RelSatisfies) {
			continue
		}
		seen[l.ToID] = true
		t, ok := targets[l.ToID]
		if !ok {
			// Hard-deleted: what the link remembers is all there is.
			t = linkTarget{Removed: true, Title: l.ToTitle, Heading: l.ToHeading}
			if l.ToKind == domain.EntityPage {
				t.PageID = l.ToID
			} else {
				t.SectionID = l.ToID
			}
		}
		// The page was deleted for good and only its sections remain.
		if t.Title == "" && t.Removed {
			t.Title = l.ToTitle
		}
		link := domain.TaskDocLink{ID: l.ID, Rel: l.Rel, PageID: t.PageID, Tab: t.Tab, SectionID: t.SectionID,
			OwnerKind: t.OwnerKind, OwnerID: t.OwnerID, Title: t.Title, Heading: t.Heading, Path: t.Node,
			LinkedHash: l.LinkedHash, LinkedAt: l.CreatedAt, Removed: t.Removed,
			Changed:    !t.Removed && t.Hash != l.LinkedHash,
			ReviewedAt: l.ReviewedAt, ReviewedBy: names[l.ReviewedBy]}
		if ok {
			link.URL = linkURL(t)
		}
		if inherited {
			link.Inherited, link.FromTaskID, link.FromTaskRef = true, l.FromID, refs[l.FromID]
		}
		out = append(out, link)
	}
	if err := r.addRequirementText(task.OrgID, out); err != nil {
		return nil, err
	}
	return out, nil
}

// addRequirementText puts the text of each required section on its link, the
// ones that changed first, until the caps are spent.
func (r *TaskRepository) addRequirementText(orgID string, links []domain.TaskDocLink) error {
	var wanted []int
	for i, l := range links {
		if l.Rel == domain.RelSatisfies && l.SectionID != "" && !l.Removed {
			wanted = append(wanted, i)
		}
	}
	sort.SliceStable(wanted, func(i, j int) bool { return links[wanted[i]].Changed && !links[wanted[j]].Changed })
	bodies := map[string]*parsedBody{}
	left := domain.RequirementTextTotalMax
	for _, i := range wanted {
		if left == 0 {
			links[i].TextTruncated = true
			continue
		}
		var s domain.DocSection
		if err := r.db.Select("doc_id, tab, page_id, ordinal").
			Where("id = ? AND org_id = ?", links[i].SectionID, orgID).Take(&s).Error; err != nil {
			return err
		}
		key := s.DocID + "/" + string(s.Tab)
		if s.PageID != nil {
			key = *s.PageID
		}
		b := bodies[key]
		if b == nil {
			var body string
			q := r.db.Table("doc_tabs").Where("doc_id = ? AND key = ?", s.DocID, s.Tab)
			if s.PageID != nil {
				q = r.db.Table("doc_pages").Where("id = ? AND org_id = ?", *s.PageID, orgID)
			}
			if err := q.Select("body").Scan(&body).Error; err != nil {
				return err
			}
			b = parseBody(body)
			bodies[key] = b
		}
		if s.Ordinal >= len(b.parsed) {
			continue
		}
		content, _ := sectionContent(b.lines, b.parsed[s.Ordinal])
		text, total, cut := domain.ClipRunes(strings.TrimSpace(content), min(left, domain.RequirementTextMax))
		links[i].Text, links[i].TextTruncated = text, cut
		if cut {
			total = len([]rune(text))
		}
		left -= total
	}
	return nil
}

// RequirementCounts: per task, how many requirements it links itself and how
// many of them changed since.
func (r *TaskRepository) RequirementCounts(orgID string, taskIDs []string) (map[string]domain.ContextRequirements, error) {
	rows, err := r.typedLinks(orgID, taskIDs)
	if err != nil {
		return nil, err
	}
	rows = slices.DeleteFunc(rows, func(l domain.GraphLink) bool { return l.Rel != domain.RelSatisfies })
	pages, sections := splitTargets(rows)
	targets, err := r.targets(orgID, pages, sections)
	if err != nil {
		return nil, err
	}
	out := map[string]domain.ContextRequirements{}
	for _, l := range rows {
		c := out[l.FromID]
		c.Linked++
		if t, ok := targets[l.ToID]; !ok || t.Removed || t.Hash != l.LinkedHash {
			c.Changed++
		}
		out[l.FromID] = c
	}
	return out, nil
}

// SetTaskLink links a task to a page or section, or changes the relation of a
// link it already has; the recorded version only moves with a review.
func (r *TaskRepository) SetTaskLink(task *domain.Task, req domain.SetTaskLinkRequest) (string, error) {
	kind, id := domain.EntityPage, req.PageID
	var pages, sections []string
	if req.SectionID != "" {
		kind, id = domain.EntitySection, req.SectionID
		sections = []string{id}
	} else {
		pages = []string{id}
	}
	targets, err := r.targets(task.OrgID, pages, sections)
	if err != nil {
		return "", err
	}
	t, ok := targets[id]
	if !ok {
		return "", ErrTaskLinkTarget
	}
	find := func() (domain.GraphLink, bool, error) {
		var l domain.GraphLink
		res := r.db.Where("from_kind = ? AND from_id = ? AND to_kind = ? AND to_id = ? AND rel IN ?",
			domain.EntityTask, task.ID, kind, id, domain.TaskDocRelations).Limit(1).Find(&l)
		return l, res.RowsAffected > 0, res.Error
	}
	retype := func(l domain.GraphLink) (string, error) {
		return l.ID, r.db.Model(&domain.GraphLink{}).Where("id = ?", l.ID).Update("rel", req.Rel).Error
	}
	l, found, err := find()
	if err != nil {
		return "", err
	}
	if found {
		return retype(l)
	}
	if t.Removed {
		return "", ErrTaskLinkRemoved
	}
	l = domain.GraphLink{ID: uuid.NewString(), OrgID: task.OrgID, FromKind: domain.EntityTask, FromID: task.ID,
		Rel: req.Rel, ToKind: kind, ToID: id, Source: domain.LinkSourceManual, Via: req.Via,
		LinkedHash: t.Hash, ToTitle: t.Title, ToHeading: t.Heading}
	if err := r.db.Create(&l).Error; err != nil {
		// Another writer linked the same target first.
		if other, found, ferr := find(); ferr == nil && found {
			return retype(other)
		}
		return "", err
	}
	return l.ID, nil
}

// DeleteTaskLink removes a link the task holds itself, not an inherited one.
func (r *TaskRepository) DeleteTaskLink(task *domain.Task, linkID string) error {
	res := r.db.Where("id = ? AND org_id = ? AND from_kind = ? AND from_id = ? AND rel IN ?",
		linkID, task.OrgID, domain.EntityTask, task.ID, domain.TaskDocRelations).Delete(&domain.GraphLink{})
	if res.Error == nil && res.RowsAffected == 0 {
		return ErrTaskLinkNotFound
	}
	return res.Error
}

// ReviewTaskLink records that someone read the current version. The link may
// be the task's own or one it inherits.
func (r *TaskRepository) ReviewTaskLink(task *domain.Task, linkID, userID string) error {
	links, err := r.TaskLinks(task)
	if err != nil {
		return err
	}
	i := slices.IndexFunc(links, func(l domain.TaskDocLink) bool { return l.ID == linkID })
	if i < 0 {
		return ErrTaskLinkNotFound
	}
	if links[i].Removed {
		return ErrTaskLinkRemoved
	}
	var pages, sections []string
	id := links[i].SectionID
	if id != "" {
		sections = []string{id}
	} else {
		id = links[i].PageID
		pages = []string{id}
	}
	targets, err := r.targets(task.OrgID, pages, sections)
	if err != nil {
		return err
	}
	return r.db.Model(&domain.GraphLink{}).Where("id = ?", linkID).
		Updates(map[string]any{"linked_hash": targets[id].Hash, "reviewed_at": time.Now(), "reviewed_by": userID}).Error
}

// DocCoverage: which tasks point at a page or tab of an org, section by
// section. `tab` empty means the page.
func (r *TaskRepository) DocCoverage(orgID, docID, pageID string, tab domain.DocTabKey) (*domain.DocCoverage, error) {
	out := &domain.DocCoverage{PageID: pageID, Tab: tab, Title: string(tab),
		Tasks: []domain.CoverageTask{}, Sections: []domain.CoverageSection{}}
	q := r.db.Where("org_id = ? AND doc_id = ? AND removed_at IS NULL", orgID, docID).Order("ordinal")
	if pageID != "" {
		var p domain.DocPage
		if res := r.db.Where("id = ? AND doc_id = ? AND org_id = ?", pageID, docID, orgID).Limit(1).Find(&p); res.Error != nil {
			return nil, res.Error
		} else if res.RowsAffected == 0 {
			return nil, ErrTaskLinkTarget
		}
		out.Title = p.Title
		q = q.Where("page_id = ?", pageID)
	} else {
		q = q.Where("page_id IS NULL AND tab = ?", tab)
	}
	var sections []domain.DocSection
	if err := q.Find(&sections).Error; err != nil {
		return nil, err
	}
	ids := []string{}
	for _, s := range sections {
		ids = append(ids, s.ID)
		out.Sections = append(out.Sections, domain.CoverageSection{SectionID: s.ID, Heading: s.Heading, Level: s.Level,
			Tasks: []domain.CoverageTask{}})
	}
	pages := []string{}
	if pageID != "" {
		pages = []string{pageID}
	}
	var links []domain.GraphLink
	if err := r.db.Where("org_id = ? AND from_kind = ? AND rel IN ? AND to_id IN ?",
		orgID, domain.EntityTask, domain.TaskDocRelations, append(slices.Clone(ids), pages...)).
		Order("created_at, id").Find(&links).Error; err != nil {
		return nil, err
	}
	if len(links) == 0 {
		return out, nil
	}
	targets, err := r.targets(orgID, pages, ids)
	if err != nil {
		return nil, err
	}
	taskIDs := []string{}
	for _, l := range links {
		taskIDs = append(taskIDs, l.FromID)
	}
	tasks, err := NewGraphRepository(r.db).titles(domain.EntityTask, taskIDs)
	if err != nil {
		return nil, err
	}
	for _, l := range links {
		task, ok := tasks[l.FromID]
		if !ok {
			continue
		}
		c := domain.CoverageTask{LinkID: l.ID, Rel: l.Rel, TaskID: l.FromID, Ref: task.Ref, Title: task.Title,
			Status: domain.ReportStatus(task.Status), Changed: targets[l.ToID].Hash != l.LinkedHash}
		if l.ToID == pageID {
			out.Tasks = append(out.Tasks, c)
		} else if i := slices.Index(ids, l.ToID); i >= 0 {
			out.Sections[i].Tasks = append(out.Sections[i].Tasks, c)
		}
	}
	return out, nil
}

// Coverage: DocCoverage from the documentation side.
func (r *DocRepository) Coverage(orgID, docID, pageID string, tab domain.DocTabKey) (*domain.DocCoverage, error) {
	return NewTaskRepository(r.db).DocCoverage(orgID, docID, pageID, tab)
}
