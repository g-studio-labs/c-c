package repository

import (
	"slices"
	"sort"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

type taskChainNode struct {
	task      *domain.Task
	inherited bool
}

type sourceOrigin struct {
	inherited  bool
	fromTaskID string
	sections   []string
}

type docMeta struct {
	DocID     string
	OrgID     string
	OwnerKind domain.DocOwnerKind
	OwnerID   string
	OwnerName string
}

// LoadTaskSources gathers all same-organization governing sources for a task
// (and optionally its ancestor deliverable tasks) in one query pass.
func (r *TaskRepository) LoadTaskSources(taskID string, opts domain.TaskSourceOptions) (*domain.TaskSourcesResponse, error) {
	root, err := r.FindTask(taskID)
	if err != nil {
		return nil, err
	}
	if opts.MaxChars <= 0 {
		opts.MaxChars = domain.DefaultMaxSourceBodyChars
	}
	if opts.MaxChars > domain.MaxAllowedSourceBodyChars {
		opts.MaxChars = domain.MaxAllowedSourceBodyChars
	}

	chain, parentTaskID := r.taskAncestorChain(root, opts.IncludeParent)
	taskIDs := make([]string, len(chain))
	originByTask := make(map[string]taskChainNode, len(chain))
	for i, n := range chain {
		taskIDs[i] = n.task.ID
		originByTask[n.task.ID] = n
	}

	res := &domain.TaskSourcesResponse{
		TaskID:       root.ID,
		Ref:          r.taskDisplayRef(root),
		ParentTaskID: parentTaskID,
		Since:        opts.Since,
		Sources:      []domain.TaskSourceItem{},
		Decisions:    []domain.TaskSourceDecision{},
		Attachments:  []domain.TaskSourceAttachment{},
	}

	pageOrigins := map[string]*sourceOrigin{}
	tabIDOrigins := map[string]*sourceOrigin{}
	tabKeyOrigins := map[tabLookupKey]*sourceOrigin{}
	repoDocOrigins := map[string]*sourceOrigin{}
	sectionOrigins := map[string]*sourceOrigin{}
	decisionOrigins := map[string]*decisionOriginInfo{}

	addOrigin := func(m map[string]*sourceOrigin, id string, node taskChainNode, section string) {
		if id == "" {
			return
		}
		o, ok := m[id]
		if !ok {
			o = &sourceOrigin{inherited: node.inherited, fromTaskID: node.task.ID}
			m[id] = o
		} else if !node.inherited && o.inherited {
			o.inherited = false
			o.fromTaskID = node.task.ID
		}
		if section != "" && !slices.Contains(o.sections, section) {
			o.sections = append(o.sections, section)
		}
	}
	addTabKeyOrigin := func(key tabLookupKey, node taskChainNode, section string) {
		if key.OwnerID == "" || key.Key == "" {
			return
		}
		o, ok := tabKeyOrigins[key]
		if !ok {
			o = &sourceOrigin{inherited: node.inherited, fromTaskID: node.task.ID}
			tabKeyOrigins[key] = o
		} else if !node.inherited && o.inherited {
			o.inherited = false
			o.fromTaskID = node.task.ID
		}
		if section != "" && !slices.Contains(o.sections, section) {
			o.sections = append(o.sections, section)
		}
	}
	addDecisionOrigin := func(id, scope string, node taskChainNode) {
		if id == "" {
			return
		}
		o, ok := decisionOrigins[id]
		if !ok {
			decisionOrigins[id] = &decisionOriginInfo{scope: scope, inherited: node.inherited, fromTaskID: node.task.ID}
			return
		}
		if !node.inherited && o.inherited {
			o.inherited = false
			o.fromTaskID = node.task.ID
			o.scope = scope
		}
	}

	// 1. Extract citations from task descriptions and non-deleted comments.
	commentsByTask := r.taskCommentsForSources(taskIDs)
	for _, node := range chain {
		texts := []string{node.task.Description}
		texts = append(texts, commentsByTask[node.task.ID]...)
		for _, txt := range texts {
			if txt == "" {
				continue
			}
			cit := domain.ExtractSourceCitations(txt)
			for _, p := range cit.Pages {
				addOrigin(pageOrigins, p.PageID, node, p.Section)
			}
			for _, tb := range cit.Tabs {
				addTabKeyOrigin(tabLookupKey{OwnerKind: tb.OwnerKind, OwnerID: tb.OwnerID, Key: tb.Key}, node, tb.Section)
			}
			for _, rd := range cit.RepoDocs {
				addOrigin(repoDocOrigins, rd.RepoDocID, node, rd.Section)
			}
			for _, sid := range cit.SectionIDs {
				addOrigin(sectionOrigins, sid, node, "")
			}
			for _, did := range cit.Decisions {
				scope := "task"
				if node.inherited {
					scope = "parent"
				}
				addDecisionOrigin(did, scope, node)
			}
		}
	}

	// 2. Collect graph_links edges touching the task chain (always scoped to root.OrgID).
	r.collectTaskGraphLinks(root.OrgID, taskIDs, originByTask, pageOrigins, tabIDOrigins, sectionOrigins, decisionOrigins, addOrigin, addDecisionOrigin)

	// 3. Collect direct decision_links and origin decisions for the task chain.
	r.collectTaskDecisionLinks(root.OrgID, taskIDs, originByTask, addDecisionOrigin)

	// 4. Resolve section links to their parent pages/tabs and attach cited section headings.
	citedSectionIDs := make([]string, 0, len(sectionOrigins))
	for sid := range sectionOrigins {
		citedSectionIDs = append(citedSectionIDs, sid)
	}
	if len(citedSectionIDs) > 0 {
		resolvedSecs := r.resolveOrgSections(root.OrgID, citedSectionIDs)
		for _, sec := range resolvedSecs {
			orig := sectionOrigins[sec.ID]
			node := taskChainNode{task: &domain.Task{BaseModel: domain.BaseModel{ID: orig.fromTaskID}}, inherited: orig.inherited}
			hint := sec.ID
			if sec.RemovedAt != nil {
				hint = ""
			}
			if sec.PageID != nil && *sec.PageID != "" {
				addOrigin(pageOrigins, *sec.PageID, node, hint)
			} else if sec.Tab != "" && sec.TabID != "" {
				addOrigin(tabIDOrigins, sec.TabID, node, hint)
			}
		}
	}

	// 5. Load verified same-org doc pages, doc tabs, and repo docs.
	docRepo := NewDocRepository(r.db)
	taskQuery := strings.TrimSpace(root.Title + " " + root.Description)
	docAttachmentRefs := map[string]docAttachmentTarget{}

	pageSources, pageAttRefs, pageSectionIDs := r.loadSourcePages(docRepo, root.OrgID, taskQuery, pageOrigins, opts)
	res.Sources = append(res.Sources, pageSources...)
	for k, v := range pageAttRefs {
		docAttachmentRefs[k] = v
	}
	for _, sid := range pageSectionIDs {
		if !slices.Contains(citedSectionIDs, sid) {
			citedSectionIDs = append(citedSectionIDs, sid)
		}
	}

	tabSources, tabAttRefs, tabSectionIDs := r.loadSourceTabs(docRepo, root.OrgID, taskQuery, tabIDOrigins, tabKeyOrigins, opts)
	res.Sources = append(res.Sources, tabSources...)
	for k, v := range tabAttRefs {
		docAttachmentRefs[k] = v
	}
	for _, sid := range tabSectionIDs {
		if !slices.Contains(citedSectionIDs, sid) {
			citedSectionIDs = append(citedSectionIDs, sid)
		}
	}

	repoSources := r.loadSourceRepoDocs(root.OrgID, taskQuery, repoDocOrigins, opts)
	res.Sources = append(res.Sources, repoSources...)

	sort.SliceStable(res.Sources, func(i, j int) bool {
		if res.Sources[i].Inherited != res.Sources[j].Inherited {
			return !res.Sources[i].Inherited
		}
		if res.Sources[i].Kind != res.Sources[j].Kind {
			return res.Sources[i].Kind < res.Sources[j].Kind
		}
		if res.Sources[i].Title != res.Sources[j].Title {
			return res.Sources[i].Title < res.Sources[j].Title
		}
		return res.Sources[i].ID < res.Sources[j].ID
	})

	// 6. Load active non-superseded decisions (task/parent, cited sections, and container nodes).
	res.Decisions = r.loadSourceDecisions(docRepo, root, citedSectionIDs, decisionOrigins, opts)

	// 7. Load task attachments and linked-page/tab cited doc attachments.
	res.Attachments = r.loadSourceAttachments(taskIDs, originByTask, docAttachmentRefs, opts)

	for _, s := range res.Sources {
		if s.Changed {
			res.AnyChanged = true
			break
		}
	}
	if !res.AnyChanged {
		for _, d := range res.Decisions {
			if d.Changed {
				res.AnyChanged = true
				break
			}
		}
	}
	if !res.AnyChanged {
		for _, a := range res.Attachments {
			if a.Changed {
				res.AnyChanged = true
				break
			}
		}
	}

	return res, nil
}

type tabLookupKey struct {
	OwnerKind domain.DocOwnerKind
	OwnerID   string
	Key       domain.DocTabKey
}

type decisionOriginInfo struct {
	scope      string
	inherited  bool
	fromTaskID string
	ownerKind  domain.DocOwnerKind
	ownerID    string
}

type docAttachmentTarget struct {
	docID      string
	sourceKind string
	sourceID   string
	body       string
	inherited  bool
	fromTaskID string
}

func (r *TaskRepository) taskAncestorChain(root *domain.Task, includeParent bool) ([]taskChainNode, string) {
	chain := []taskChainNode{{task: root, inherited: false}}
	if !includeParent || root.ParentID == nil || *root.ParentID == "" {
		return chain, ""
	}
	visited := map[string]bool{root.ID: true}
	var parentTaskID string
	cur := root
	for cur.ParentID != nil && *cur.ParentID != "" && len(chain) < 10 {
		pid := *cur.ParentID
		if visited[pid] {
			break
		}
		visited[pid] = true
		p, err := r.FindTask(pid)
		if err != nil || p.OrgID != root.OrgID {
			break
		}
		if parentTaskID == "" {
			parentTaskID = p.ID
		}
		chain = append(chain, taskChainNode{task: p, inherited: true})
		cur = p
	}
	return chain, parentTaskID
}

func (r *TaskRepository) taskDisplayRef(t *domain.Task) string {
	if t.ProjectID != "" {
		if slug := r.ProjectSlug(t.ProjectID); slug != "" {
			return domain.Folio(slug, t.Seq)
		}
		return ""
	}
	if t.SpaceID != "" {
		if sp, err := r.FindSpace(t.SpaceID); err == nil && sp.Key != "" {
			return domain.SpaceTaskRef(sp.Key, t.Seq)
		}
	}
	return ""
}

func (r *TaskRepository) taskCommentsForSources(taskIDs []string) map[string][]string {
	out := map[string][]string{}
	if len(taskIDs) == 0 {
		return out
	}
	var rows []struct {
		ItemID string
		Body   string
	}
	r.db.Raw(`SELECT item_id, body FROM item_comments
		WHERE item_id IN ? AND deleted_at IS NULL AND COALESCE(source_key, '') = ''
		ORDER BY created_at ASC`, taskIDs).Scan(&rows)
	for _, row := range rows {
		out[row.ItemID] = append(out[row.ItemID], row.Body)
	}
	return out
}

func (r *TaskRepository) collectTaskGraphLinks(
	orgID string,
	taskIDs []string,
	originByTask map[string]taskChainNode,
	pageOrigins, tabIDOrigins, sectionOrigins map[string]*sourceOrigin,
	decisionOrigins map[string]*decisionOriginInfo,
	addOrigin func(map[string]*sourceOrigin, string, taskChainNode, string),
	addDecisionOrigin func(string, string, taskChainNode),
) {
	var rows []struct {
		TaskID string
		Kind   domain.EntityKind
		ID     string
	}
	r.db.Raw(`
		SELECT from_id AS task_id, to_kind AS kind, to_id AS id
		FROM graph_links
		WHERE org_id = ? AND from_kind = 'task' AND from_id IN ?
		  AND to_kind IN ('page', 'tab', 'section', 'decision')
		UNION ALL
		SELECT to_id AS task_id, from_kind AS kind, from_id AS id
		FROM graph_links
		WHERE org_id = ? AND to_kind = 'task' AND to_id IN ?
		  AND rel IN ('relates_to', 'applies_to')
		  AND from_kind IN ('page', 'tab', 'section', 'decision')`,
		orgID, taskIDs, orgID, taskIDs).Scan(&rows)

	for _, row := range rows {
		node, ok := originByTask[row.TaskID]
		if !ok {
			continue
		}
		switch row.Kind {
		case domain.EntityPage:
			addOrigin(pageOrigins, row.ID, node, "")
		case domain.EntityTab:
			addOrigin(tabIDOrigins, row.ID, node, "")
		case domain.EntitySection:
			addOrigin(sectionOrigins, row.ID, node, "")
		case domain.EntityDecision:
			scope := "task"
			if node.inherited {
				scope = "parent"
			}
			addDecisionOrigin(row.ID, scope, node)
		}
	}
}

func (r *TaskRepository) collectTaskDecisionLinks(
	orgID string,
	taskIDs []string,
	originByTask map[string]taskChainNode,
	addDecisionOrigin func(string, string, taskChainNode),
) {
	var rows []struct {
		TaskID     string
		DecisionID string
	}
	r.db.Raw(`
		SELECT l.task_id, l.decision_id
		FROM decision_links l
		JOIN decisions d ON d.id = l.decision_id
		JOIN docs doc ON doc.id = d.doc_id
		WHERE l.task_id IN ? AND l.removed_at IS NULL AND doc.org_id = ?
		UNION
		SELECT d.origin_task_id AS task_id, d.id AS decision_id
		FROM decisions d
		JOIN docs doc ON doc.id = d.doc_id
		WHERE d.origin_task_id IN ? AND doc.org_id = ?`,
		taskIDs, orgID, taskIDs, orgID).Scan(&rows)

	for _, row := range rows {
		node, ok := originByTask[row.TaskID]
		if !ok {
			continue
		}
		scope := "task"
		if node.inherited {
			scope = "parent"
		}
		addDecisionOrigin(row.DecisionID, scope, node)
	}
}

type resolvedSection struct {
	ID        string
	DocID     string
	Tab       domain.DocTabKey
	TabID     string
	PageID    *string
	Heading   string
	RemovedAt *time.Time
}

func (r *TaskRepository) resolveOrgSections(orgID string, sectionIDs []string) []resolvedSection {
	if len(sectionIDs) == 0 {
		return nil
	}
	var rows []resolvedSection
	r.db.Raw(`
		SELECT s.id, s.doc_id, s.tab, COALESCE(t.id, '') AS tab_id, s.page_id, s.heading, s.removed_at
		FROM doc_sections s
		JOIN docs d ON d.id = s.doc_id
		LEFT JOIN doc_tabs t ON t.doc_id = s.doc_id AND t.key = s.tab AND s.page_id IS NULL
		WHERE s.id IN ? AND s.org_id = ? AND d.org_id = ?`,
		sectionIDs, orgID, orgID).Scan(&rows)
	return rows
}

func (r *TaskRepository) loadDocMetas(orgID string, docIDs []string) map[string]docMeta {
	out := map[string]docMeta{}
	if len(docIDs) == 0 {
		return out
	}
	var rows []docMeta
	r.db.Raw(`
		SELECT d.id AS doc_id, d.org_id, d.owner_kind, d.owner_id,
		       `+nodeName+` AS owner_name
		FROM docs d `+nodeJoins+`
		WHERE d.id IN ? AND d.org_id = ?`,
		docIDs, orgID).Scan(&rows)
	for _, row := range rows {
		out[row.DocID] = row
	}
	return out
}

func (r *TaskRepository) authorNames(userIDs []string) map[string]string {
	out := map[string]string{}
	if len(userIDs) == 0 {
		return out
	}
	var rows []struct {
		ID   string
		Name string
	}
	r.db.Table("users").Select("id, "+nombreVisible+" AS name").Where("id IN ?", userIDs).Scan(&rows)
	for _, row := range rows {
		out[row.ID] = row.Name
	}
	return out
}

func (r *TaskRepository) loadSourcePages(
	docRepo *DocRepository,
	orgID, taskQuery string,
	origins map[string]*sourceOrigin,
	opts domain.TaskSourceOptions,
) ([]domain.TaskSourceItem, map[string]docAttachmentTarget, []string) {
	if len(origins) == 0 {
		return nil, nil, nil
	}
	ids := make([]string, 0, len(origins))
	for id := range origins {
		ids = append(ids, id)
	}
	var pages []domain.DocPage
	r.db.Raw(`
		SELECT p.* FROM doc_pages p
		JOIN docs d ON d.id = p.doc_id
		WHERE p.id IN ? AND p.org_id = ? AND d.org_id = ? AND p.deleted_at IS NULL`,
		ids, orgID, orgID).Scan(&pages)
	if len(pages) == 0 {
		return nil, nil, nil
	}

	pageIDs := make([]string, len(pages))
	docIDSet := map[string]bool{}
	userIDSet := map[string]bool{}
	for i, p := range pages {
		pageIDs[i] = p.ID
		docIDSet[p.DocID] = true
		if p.UpdatedBy != "" {
			userIDSet[p.UpdatedBy] = true
		}
	}

	var verRows []struct {
		PageID string
		Count  int
	}
	r.db.Raw(`SELECT page_id, count(*) AS count FROM doc_page_versions WHERE page_id IN ? GROUP BY page_id`, pageIDs).Scan(&verRows)
	verCounts := map[string]int{}
	for _, v := range verRows {
		verCounts[v.PageID] = v.Count
	}

	docIDs := mapKeys(docIDSet)
	metas := r.loadDocMetas(orgID, docIDs)
	crumbs := docRepo.Breadcrumbs(pageIDs)
	authors := r.authorNames(mapKeys(userIDSet))

	secsByDoc := map[string]map[string][]domain.DocSectionView{}
	for _, docID := range docIDs {
		if m, err := docRepo.liveSections(docID); err == nil {
			secsByDoc[docID] = m
		}
	}

	out := make([]domain.TaskSourceItem, 0, len(pages))
	attTargets := map[string]docAttachmentTarget{}
	var citedSecIDs []string

	for _, p := range pages {
		orig := origins[p.ID]
		meta := metas[p.DocID]
		bodyHash := p.BodyHash
		if bodyHash == "" && p.Body != "" {
			bodyHash = HashBody(p.Body)
		}
		version := 1 + verCounts[p.ID]
		changed := domain.HasSourceChanged(p.UpdatedAt, version, bodyHash, opts.Since, opts.KnownVersions, p.ID)

		serverSecs := secsByDoc[p.DocID][p.ID]
		outline := domain.BuildSourceSectionOutline(p.Body, serverSecs)

		citedHeadings, relevantText := resolveCitedSections(p.Body, orig.sections, serverSecs, outline, &citedSecIDs)

		var pathParts []string
		if meta.OwnerName != "" {
			pathParts = append(pathParts, meta.OwnerName)
		}
		for _, c := range crumbs[p.ID] {
			pathParts = append(pathParts, c.Title)
		}
		pathParts = append(pathParts, p.Title)

		item := domain.TaskSourceItem{
			Kind:          domain.TaskSourceDocPage,
			ID:            p.ID,
			DocID:         p.DocID,
			OwnerKind:     meta.OwnerKind,
			OwnerID:       meta.OwnerID,
			Title:         p.Title,
			Path:          strings.Join(pathParts, " › "),
			Link:          "/tasks?doc=" + string(meta.OwnerKind) + ":" + meta.OwnerID + "&page=" + p.ID,
			Version:       version,
			BodyHash:      bodyHash,
			UpdatedAt:     p.UpdatedAt,
			UpdatedByName: authors[p.UpdatedBy],
			Changed:       changed,
			CitedSections: citedHeadings,
			Sections:      outline,
			Chars:         len([]rune(p.Body)),
			Inherited:     orig.inherited,
			FromTaskID:    orig.fromTaskID,
		}
		if len(citedHeadings) > 0 {
			item.CitedSection = citedHeadings[0]
		}
		applySourceBodies(&item, p.Body, relevantText, taskQuery, serverSecs, opts)
		out = append(out, item)

		attTargets["page:"+p.ID] = docAttachmentTarget{
			docID:      p.DocID,
			sourceKind: domain.TaskSourceDocPage,
			sourceID:   p.ID,
			body:       p.Body,
			inherited:  orig.inherited,
			fromTaskID: orig.fromTaskID,
		}
	}
	return out, attTargets, citedSecIDs
}

func (r *TaskRepository) loadSourceTabs(
	docRepo *DocRepository,
	orgID, taskQuery string,
	idOrigins map[string]*sourceOrigin,
	keyOrigins map[tabLookupKey]*sourceOrigin,
	opts domain.TaskSourceOptions,
) ([]domain.TaskSourceItem, map[string]docAttachmentTarget, []string) {
	if len(idOrigins) == 0 && len(keyOrigins) == 0 {
		return nil, nil, nil
	}
	tabByID := map[string]domain.DocTab{}
	if len(idOrigins) > 0 {
		var rows []domain.DocTab
		r.db.Raw(`
			SELECT t.* FROM doc_tabs t
			JOIN docs d ON d.id = t.doc_id
			WHERE t.id IN ? AND d.org_id = ?`,
			mapKeys(idOrigins), orgID).Scan(&rows)
		for _, t := range rows {
			tabByID[t.ID] = t
		}
	}

	mergedOrigins := map[string]*sourceOrigin{}
	for id, o := range idOrigins {
		mergedOrigins[id] = &sourceOrigin{inherited: o.inherited, fromTaskID: o.fromTaskID, sections: slices.Clone(o.sections)}
	}
	if len(keyOrigins) > 0 {
		ownerPairs := make([][]any, 0, len(keyOrigins))
		for k := range keyOrigins {
			ownerPairs = append(ownerPairs, []any{string(k.OwnerKind), k.OwnerID, string(k.Key)})
		}
		var rows []struct {
			domain.DocTab
			OwnerKind domain.DocOwnerKind
			OwnerID   string
		}
		r.db.Raw(`
			SELECT t.*, d.owner_kind, d.owner_id
			FROM doc_tabs t
			JOIN docs d ON d.id = t.doc_id
			WHERE d.org_id = ? AND (d.owner_kind, d.owner_id, t.key) IN ?`,
			orgID, ownerPairs).Scan(&rows)
		for _, row := range rows {
			tabByID[row.ID] = row.DocTab
			ko := keyOrigins[tabLookupKey{OwnerKind: row.OwnerKind, OwnerID: row.OwnerID, Key: row.Key}]
			if ko == nil {
				continue
			}
			cur, ok := mergedOrigins[row.ID]
			if !ok {
				mergedOrigins[row.ID] = &sourceOrigin{inherited: ko.inherited, fromTaskID: ko.fromTaskID, sections: slices.Clone(ko.sections)}
			} else {
				if !ko.inherited && cur.inherited {
					cur.inherited = false
					cur.fromTaskID = ko.fromTaskID
				}
				for _, s := range ko.sections {
					if !slices.Contains(cur.sections, s) {
						cur.sections = append(cur.sections, s)
					}
				}
			}
		}
	}
	if len(tabByID) == 0 {
		return nil, nil, nil
	}

	docIDSet := map[string]bool{}
	userIDSet := map[string]bool{}
	for _, t := range tabByID {
		docIDSet[t.DocID] = true
		if t.UpdatedBy != "" {
			userIDSet[t.UpdatedBy] = true
		}
	}
	docIDs := mapKeys(docIDSet)
	metas := r.loadDocMetas(orgID, docIDs)
	authors := r.authorNames(mapKeys(userIDSet))

	var verRows []struct {
		DocID string
		Key   domain.DocTabKey
		Count int
	}
	r.db.Raw(`SELECT doc_id, key, count(*) AS count FROM doc_versions WHERE doc_id IN ? GROUP BY doc_id, key`, docIDs).Scan(&verRows)
	verCounts := map[string]int{}
	for _, v := range verRows {
		verCounts[v.DocID+":"+string(v.Key)] = v.Count
	}

	secsByDoc := map[string]map[string][]domain.DocSectionView{}
	for _, docID := range docIDs {
		if m, err := docRepo.liveSections(docID); err == nil {
			secsByDoc[docID] = m
		}
	}

	out := make([]domain.TaskSourceItem, 0, len(tabByID))
	attTargets := map[string]docAttachmentTarget{}
	var citedSecIDs []string

	for id, t := range tabByID {
		orig := mergedOrigins[id]
		if orig == nil {
			continue
		}
		meta := metas[t.DocID]
		bodyHash := t.BodyHash
		if bodyHash == "" && t.Body != "" {
			bodyHash = HashBody(t.Body)
		}
		version := 1 + verCounts[t.DocID+":"+string(t.Key)]
		changed := domain.HasSourceChanged(t.UpdatedAt, version, bodyHash, opts.Since, opts.KnownVersions, t.ID)

		serverSecs := secsByDoc[t.DocID][string(t.Key)]
		outline := domain.BuildSourceSectionOutline(t.Body, serverSecs)
		citedHeadings, relevantText := resolveCitedSections(t.Body, orig.sections, serverSecs, outline, &citedSecIDs)

		title := string(t.Key)
		path := string(t.Key)
		if meta.OwnerName != "" {
			title = meta.OwnerName + " › " + string(t.Key)
			path = meta.OwnerName + " › " + string(t.Key)
		}
		item := domain.TaskSourceItem{
			Kind:          domain.TaskSourceDocTab,
			ID:            t.ID,
			DocID:         t.DocID,
			OwnerKind:     meta.OwnerKind,
			OwnerID:       meta.OwnerID,
			Title:         title,
			Path:          path,
			Link:          "/tasks?doc=" + string(meta.OwnerKind) + ":" + meta.OwnerID + "&tab=" + string(t.Key),
			Version:       version,
			BodyHash:      bodyHash,
			UpdatedAt:     t.UpdatedAt,
			UpdatedByName: authors[t.UpdatedBy],
			Changed:       changed,
			CitedSections: citedHeadings,
			Sections:      outline,
			Chars:         len([]rune(t.Body)),
			Inherited:     orig.inherited,
			FromTaskID:    orig.fromTaskID,
		}
		if len(citedHeadings) > 0 {
			item.CitedSection = citedHeadings[0]
		}
		applySourceBodies(&item, t.Body, relevantText, taskQuery, serverSecs, opts)
		out = append(out, item)

		attTargets["tab:"+t.ID] = docAttachmentTarget{
			docID:      t.DocID,
			sourceKind: domain.TaskSourceDocTab,
			sourceID:   t.ID,
			body:       t.Body,
			inherited:  orig.inherited,
			fromTaskID: orig.fromTaskID,
		}
	}
	return out, attTargets, citedSecIDs
}

func (r *TaskRepository) loadSourceRepoDocs(
	orgID, taskQuery string,
	origins map[string]*sourceOrigin,
	opts domain.TaskSourceOptions,
) []domain.TaskSourceItem {
	if len(origins) == 0 {
		return nil
	}
	var rows []struct {
		domain.RepoDoc
		FullName string
		Branch   string
	}
	r.db.Raw(`
		SELECT rd.*, COALESCE(gr.full_name, '') AS full_name, COALESCE(gr.docs_branch, '') AS branch
		FROM repo_docs rd
		LEFT JOIN git_hub_repos gr ON gr.repo_id = rd.repo_id AND gr.org_id = rd.org_id
		WHERE rd.id IN ? AND rd.org_id = ?`,
		mapKeys(origins), orgID).Scan(&rows)
	if len(rows) == 0 {
		return nil
	}

	out := make([]domain.TaskSourceItem, 0, len(rows))
	for _, row := range rows {
		orig := origins[row.ID]
		bodyHash := row.BlobSha
		if bodyHash == "" && row.Body != "" {
			bodyHash = HashBody(row.Body)
		}
		changed := domain.HasSourceChanged(row.UpdatedAt, 1, bodyHash, opts.Since, opts.KnownVersions, row.ID)
		outline := domain.BuildSourceSectionOutline(row.Body, nil)
		citedHeadings, relevantText := resolveCitedSections(row.Body, orig.sections, nil, outline, nil)

		path := row.Path
		if row.FullName != "" {
			path = row.FullName + "/" + row.Path
		}
		var htmlURL string
		if row.FullName != "" && row.Branch != "" {
			htmlURL = domain.RepoBlobURL(row.FullName, row.Branch, row.Path)
		}

		item := domain.TaskSourceItem{
			Kind:          domain.TaskSourceRepoDoc,
			ID:            row.ID,
			Title:         row.Title,
			Path:          path,
			Link:          "/docs?repoDoc=" + row.ID,
			HTMLURL:       htmlURL,
			Repo:          row.FullName,
			Branch:        row.Branch,
			Version:       1,
			BodyHash:      bodyHash,
			UpdatedAt:     row.UpdatedAt,
			UpdatedByName: row.LastAuthor,
			Changed:       changed,
			CitedSections: citedHeadings,
			Sections:      outline,
			Chars:         len([]rune(row.Body)),
			Inherited:     orig.inherited,
			FromTaskID:    orig.fromTaskID,
		}
		if len(citedHeadings) > 0 {
			item.CitedSection = citedHeadings[0]
		}
		if !row.TooLarge {
			applySourceBodies(&item, row.Body, relevantText, taskQuery, nil, opts)
		}
		out = append(out, item)
	}
	return out
}

func resolveCitedSections(
	body string,
	hints []string,
	serverSecs []domain.DocSectionView,
	outline []domain.TaskSourceSection,
	citedSecIDs *[]string,
) ([]string, string) {
	if len(hints) == 0 {
		return nil, ""
	}
	var headings []string
	var texts []string
	for _, h := range hints {
		matchedHeading, text, ok := domain.ExtractSectionText(body, h, serverSecs)
		if !ok {
			continue
		}
		if !slices.Contains(headings, matchedHeading) {
			headings = append(headings, matchedHeading)
			texts = append(texts, text)
		}
		if citedSecIDs != nil {
			for _, sec := range outline {
				if sec.Heading == matchedHeading && sec.ID != "" && !slices.Contains(*citedSecIDs, sec.ID) {
					*citedSecIDs = append(*citedSecIDs, sec.ID)
				}
			}
		}
	}
	return headings, strings.Join(texts, "\n\n")
}

func applySourceBodies(
	item *domain.TaskSourceItem,
	body, relevantText, taskQuery string,
	serverSecs []domain.DocSectionView,
	opts domain.TaskSourceOptions,
) {
	if !opts.IncludeBodies {
		return
	}
	clippedBody, totalChars, trunc := domain.ClipRunes(body, opts.MaxChars)
	item.Body = clippedBody
	item.Chars = totalChars
	item.Truncated = trunc

	if relevantText == "" && trunc && taskQuery != "" {
		if best := domain.SearchSection(body, taskQuery); best != "" {
			if _, text, ok := domain.ExtractSectionText(body, best, serverSecs); ok {
				relevantText = text
			}
		}
	}
	if relevantText != "" {
		clippedRel, _, _ := domain.ClipRunes(relevantText, opts.MaxChars)
		item.RelevantText = clippedRel
	}
}

func (r *TaskRepository) loadSourceDecisions(
	docRepo *DocRepository,
	root *domain.Task,
	citedSectionIDs []string,
	origins map[string]*decisionOriginInfo,
	opts domain.TaskSourceOptions,
) []domain.TaskSourceDecision {
	// Section-linked active decisions.
	if len(citedSectionIDs) > 0 {
		if bySec, err := docRepo.SectionDecisions(citedSectionIDs); err == nil {
			for _, refs := range bySec {
				for _, ref := range refs {
					if _, exists := origins[ref.ID]; !exists {
						origins[ref.ID] = &decisionOriginInfo{scope: "section"}
					}
				}
			}
		}
	}

	// Follow superseding chains for any directly linked decision that was replaced.
	linkedIDs := mapKeys(origins)
	activeHeads := r.activeDecisionHeads(root.OrgID, linkedIDs)
	for oldID, headID := range activeHeads {
		if headID != oldID {
			if orig, ok := origins[oldID]; ok {
				if _, exists := origins[headID]; !exists {
					origins[headID] = orig
				}
			}
		}
	}

	// Container node decisions (list -> folders -> space).
	nodeDocs := r.containerDocScopes(root)
	if len(nodeDocs) > 0 {
		docIDs := make([]string, 0, len(nodeDocs))
		for docID := range nodeDocs {
			docIDs = append(docIDs, docID)
		}
		var nodeRows []struct {
			ID        string
			DocID     string
			DecidedAt time.Time
		}
		r.db.Raw(`
			SELECT d.id, d.doc_id, d.decided_at
			FROM decisions d
			WHERE d.doc_id IN ?
			  AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.supersedes_id = d.id)
			ORDER BY d.decided_at DESC
			LIMIT ?`, docIDs, domain.ContextMaxDecisions).Scan(&nodeRows)
		for _, nr := range nodeRows {
			if _, exists := origins[nr.ID]; !exists {
				scope := nodeDocs[nr.DocID]
				origins[nr.ID] = &decisionOriginInfo{scope: string(scope.OwnerKind), ownerKind: scope.OwnerKind, ownerID: scope.OwnerID}
			}
		}
	}

	if len(origins) == 0 {
		return []domain.TaskSourceDecision{}
	}

	var rows []struct {
		domain.Decision
		OwnerKind domain.DocOwnerKind
		OwnerID   string
	}
	r.db.Raw(`
		SELECT d.*, doc.owner_kind, doc.owner_id
		FROM decisions d
		JOIN docs doc ON doc.id = d.doc_id
		WHERE d.id IN ? AND doc.org_id = ?
		  AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.supersedes_id = d.id)
		ORDER BY d.decided_at DESC`,
		mapKeys(origins), root.OrgID).Scan(&rows)

	out := make([]domain.TaskSourceDecision, 0, len(rows))
	for _, row := range rows {
		orig := origins[row.ID]
		body := ""
		if opts.IncludeBodies {
			body, _, _ = domain.ClipRunes(row.Body, opts.MaxChars)
		}
		hash := HashBody(row.Body)
		changed := domain.HasSourceChanged(row.DecidedAt, 1, hash, opts.Since, opts.KnownVersions, row.ID)
		out = append(out, TaskSourceDecisionFromRow(row.Decision, row.OwnerKind, row.OwnerID, orig, body, changed))
	}

	sort.SliceStable(out, func(i, j int) bool {
		pi := decisionScopeRank(out[i].Scope)
		pj := decisionScopeRank(out[j].Scope)
		if pi != pj {
			return pi < pj
		}
		return out[i].DecidedAt.After(out[j].DecidedAt)
	})
	return out
}

func TaskSourceDecisionFromRow(
	d domain.Decision,
	ownerKind domain.DocOwnerKind,
	ownerID string,
	orig *decisionOriginInfo,
	body string,
	changed bool,
) domain.TaskSourceDecision {
	return domain.TaskSourceDecision{
		ID:         d.ID,
		Title:      d.Title,
		Body:       body,
		Tag:        d.Tag,
		DecidedAt:  d.DecidedAt,
		OwnerKind:  ownerKind,
		OwnerID:    ownerID,
		Scope:      orig.scope,
		Changed:    changed,
		Inherited:  orig.inherited,
		FromTaskID: orig.fromTaskID,
	}
}

func decisionScopeRank(scope string) int {
	switch scope {
	case "task":
		return 0
	case "section":
		return 1
	case "parent":
		return 2
	case "list":
		return 3
	case "folder":
		return 4
	case "space":
		return 5
	default:
		return 6
	}
}

func (r *TaskRepository) activeDecisionHeads(orgID string, ids []string) map[string]string {
	out := map[string]string{}
	if len(ids) == 0 {
		return out
	}
	for _, start := range ids {
		cur := start
		seen := map[string]bool{cur: true}
		for range 10 {
			var next string
			r.db.Raw(`
				SELECT n.id FROM decisions n
				JOIN docs doc ON doc.id = n.doc_id
				WHERE n.supersedes_id = ? AND doc.org_id = ?
				ORDER BY n.decided_at DESC LIMIT 1`, cur, orgID).Scan(&next)
			if next == "" || seen[next] {
				break
			}
			seen[next] = true
			cur = next
		}
		out[start] = cur
	}
	return out
}

func (r *TaskRepository) containerDocScopes(root *domain.Task) map[string]docMeta {
	out := map[string]docMeta{}
	type ownerPair struct {
		kind domain.DocOwnerKind
		id   string
	}
	var pairs []ownerPair
	if root.ListID != "" {
		pairs = append(pairs, ownerPair{domain.DocOwnerList, root.ListID})
		if l, err := r.FindList(root.ListID); err == nil && l.FolderID != nil && *l.FolderID != "" {
			fid := *l.FolderID
			visited := map[string]bool{}
			for fid != "" && !visited[fid] && len(visited) < 10 {
				visited[fid] = true
				pairs = append(pairs, ownerPair{domain.DocOwnerFolder, fid})
				var f domain.TaskFolder
				if err := r.db.Select("id, parent_folder_id").First(&f, "id = ?", fid).Error; err != nil || f.ParentFolderID == nil {
					break
				}
				fid = *f.ParentFolderID
			}
		}
	}
	if root.SpaceID != "" {
		pairs = append(pairs, ownerPair{domain.DocOwnerSpace, root.SpaceID})
	}
	if len(pairs) == 0 {
		return out
	}
	rawPairs := make([][]any, 0, len(pairs))
	for _, p := range pairs {
		rawPairs = append(rawPairs, []any{string(p.kind), p.id})
	}
	var docs []docMeta
	r.db.Raw(`SELECT id AS doc_id, org_id, owner_kind, owner_id FROM docs WHERE org_id = ? AND (owner_kind, owner_id) IN ?`,
		root.OrgID, rawPairs).Scan(&docs)
	for _, d := range docs {
		out[d.DocID] = d
	}
	return out
}

func (r *TaskRepository) loadSourceAttachments(
	taskIDs []string,
	originByTask map[string]taskChainNode,
	docTargets map[string]docAttachmentTarget,
	opts domain.TaskSourceOptions,
) []domain.TaskSourceAttachment {
	out := []domain.TaskSourceAttachment{}
	seen := map[string]bool{}

	if len(taskIDs) > 0 {
		var rows []domain.ItemAttachment
		r.db.Raw(`
			SELECT a.* FROM item_attachments a
			WHERE a.item_id IN ? AND a.deleted_at IS NULL
			  AND (a.comment_id IS NULL OR EXISTS (
			      SELECT 1 FROM item_comments c WHERE c.id = a.comment_id AND c.deleted_at IS NULL
			  ))
			ORDER BY a.created_at ASC`, taskIDs).Scan(&rows)
		for i := range rows {
			a := &rows[i]
			a.NormalizeURL()
			if seen[a.ID] {
				continue
			}
			seen[a.ID] = true
			node := originByTask[a.ItemID]
			srcKind := "task"
			if a.CommentID != nil && *a.CommentID != "" {
				srcKind = "comment"
			}
			changed := domain.HasSourceChanged(a.CreatedAt, 1, "", opts.Since, opts.KnownVersions, a.ID)
			out = append(out, domain.TaskSourceAttachment{
				ID:          a.ID,
				Filename:    a.FileName,
				MimeType:    a.ContentType,
				Size:        a.Bytes,
				CreatedAt:   a.CreatedAt,
				DownloadURL: a.URL,
				URL:         a.URL,
				SourceKind:  srcKind,
				SourceID:    a.ItemID,
				Changed:     changed,
				Inherited:   node.inherited,
				FromTaskID:  node.task.ID,
			})
		}
	}

	if len(docTargets) > 0 {
		docIDSet := map[string]bool{}
		for _, dt := range docTargets {
			docIDSet[dt.docID] = true
		}
		var docAtts []domain.DocAttachment
		r.db.Where("doc_id IN ?", mapKeys(docIDSet)).Order("created_at ASC").Find(&docAtts)
		for i := range docAtts {
			da := &docAtts[i]
			da.NormalizeURL()
			if seen[da.ID] {
				continue
			}
			var matched *docAttachmentTarget
			for _, dt := range docTargets {
				if dt.docID == da.DocID && strings.Contains(dt.body, da.ID) {
					candidate := dt
					if matched == nil || (!candidate.inherited && matched.inherited) {
						matched = &candidate
					}
				}
			}
			if matched == nil {
				continue
			}
			seen[da.ID] = true
			changed := domain.HasSourceChanged(da.CreatedAt, 1, "", opts.Since, opts.KnownVersions, da.ID)
			out = append(out, domain.TaskSourceAttachment{
				ID:          da.ID,
				Filename:    da.FileName,
				MimeType:    da.ContentType,
				Size:        da.Bytes,
				CreatedAt:   da.CreatedAt,
				DownloadURL: da.URL,
				URL:         da.URL,
				SourceKind:  matched.sourceKind,
				SourceID:    matched.sourceID,
				Changed:     changed,
				Inherited:   matched.inherited,
				FromTaskID:  matched.fromTaskID,
			})
		}
	}

	sort.SliceStable(out, func(i, j int) bool {
		if out[i].Inherited != out[j].Inherited {
			return !out[i].Inherited
		}
		return out[i].CreatedAt.Before(out[j].CreatedAt)
	})
	return out
}

func mapKeys[K comparable, V any](m map[K]V) []K {
	out := make([]K, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	return out
}
