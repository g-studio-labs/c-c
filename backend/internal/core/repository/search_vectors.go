package repository

import (
	"strings"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// The semantic branch of doc search (command-and-control-692).

// vectorCandidates: how many nearest rows the HNSW hands over before the
// fences and the threshold. Several sections of one page collapse into one
// hit, so it is wider than the depth asked for.
const vectorCandidates = 60

// semanticSnippetWords: how much of the start of a section a semantic hit
// shows. There are no matched words to centre it on.
const semanticSnippetWords = 24

// HasVectors: search_embeddings exists. Asked once, like hasSearchColumn.
func (r *SearchRepository) HasVectors() bool {
	const key = "table:search_embeddings"
	if v, ok := r.columns.Load(key); ok {
		return v.(bool)
	}
	var ok bool
	if err := r.db.Raw(`SELECT to_regclass('search_embeddings') IS NOT NULL`).Scan(&ok).Error; err != nil {
		return false
	}
	r.columns.Store(key, ok)
	return ok
}

// DocsVector: the doc hits nearest to `vec` in one organization, best first,
// at most `limit`, with cosine similarity of at least minSim. Hits carry the
// same key as DocsTS's (a page, or a tab of a node), so the fusion can tell
// when both branches found the same thing; a page counts by its best unit.
//
// The organization is fenced twice. On the vector row, so the HNSW walk
// keeps looking inside this org: the index filters after searching, and
// without it a big org's 60 nearest rows leave a small org with nothing. And
// on the joined doc, which is what decides: a row whose org_id is wrong still
// cannot bring another org's doc. Removed sections, trashed pages and copies
// of a bound .md are fenced here too, whatever rows the filler has not swept
// yet. Vectors never leave this function.
func (r *SearchRepository) DocsVector(orgID, model string, vec []float32, minSim float64, limit int) ([]domain.SearchHit, error) {
	out := []domain.SearchHit{}
	if orgID == "" || model == "" || len(vec) != domain.EmbeddingDims || limit <= 0 || !r.HasVectors() {
		return out, nil
	}
	mirrorCTE, mirrorCond := `mirrors AS (SELECT NULL::text AS h WHERE false)`, ""
	args := []any{}
	if r.hasSearchColumn("repo_docs") {
		mirrorCTE = `mirrors AS (
			SELECT DISTINCT md5(rd.body) AS h FROM repo_docs rd JOIN git_hub_repos gr ON gr.repo_id = rd.repo_id AND gr.org_id = rd.org_id
			WHERE rd.org_id = ? AND gr.show_docs AND gr.space_id <> '' AND rd.body <> '')`
		args = append(args, orgID)
	}
	mirrorCond = `AND NOT EXISTS (SELECT 1 FROM mirrors m WHERE m.h = md5(p.body))`
	lit := vectorLiteral(vec)
	args = append(args, lit, orgID, model, lit, vectorCandidates, orgID, minSim, vectorCandidates)

	type row struct {
		Unit, DocID, Tab, OwnerKind, OwnerID, Name string
		PageID, SectionID, PageTitle, Heading      string
		OwnText, Body                              string
		Dist                                       float64
	}
	var rows []row
	err := r.db.Transaction(func(tx *gorm.DB) error {
		// relaxed_order keeps walking the graph until LIMIT rows pass the
		// filter; it may return them slightly out of order, so the outer
		// query sorts again.
		for _, s := range []string{
			`SET LOCAL hnsw.iterative_scan = relaxed_order`,
			`SET LOCAL hnsw.ef_search = 100`,
			`SET LOCAL hnsw.max_scan_tuples = 20000`,
		} {
			if err := tx.Exec(s).Error; err != nil {
				return err
			}
		}
		return tx.Raw(`
			WITH `+mirrorCTE+`,
			near AS (
				SELECT e.unit, e.doc_id, e.tab, e.page_id, e.section_id, e.embedding <=> ?::halfvec AS dist
				FROM search_embeddings e
				WHERE e.org_id = ? AND e.model = ?
				ORDER BY e.embedding <=> ?::halfvec
				LIMIT ?)
			SELECT n.unit, n.doc_id, n.tab, coalesce(n.page_id, '') AS page_id, coalesce(n.section_id, '') AS section_id,
			       d.owner_kind, d.owner_id, COALESCE(sp.name, f.name, l.name, '') AS name,
			       coalesce(p.title, '') AS page_title, coalesce(s.heading, '') AS heading,
			       coalesce(s.own_text, '') AS own_text,
			       CASE WHEN n.unit = 'lead' THEN left(coalesce(p.body, t.body, ''), 4000) ELSE '' END AS body,
			       n.dist
			FROM near n
			JOIN docs d ON d.id = n.doc_id AND d.org_id = ?
			LEFT JOIN doc_sections s ON s.id = n.section_id AND s.doc_id = d.id AND s.removed_at IS NULL
			LEFT JOIN doc_pages p ON p.id = n.page_id AND p.doc_id = d.id AND p.deleted_at IS NULL
			LEFT JOIN doc_tabs t ON n.page_id IS NULL AND t.doc_id = d.id AND t.key = n.tab
			LEFT JOIN task_spaces sp ON d.owner_kind = 'space' AND sp.id = d.owner_id
			LEFT JOIN task_folders f ON d.owner_kind = 'folder' AND f.id = d.owner_id
			LEFT JOIN task_lists l ON d.owner_kind = 'list' AND l.id = d.owner_id
			WHERE (n.unit = 'lead' OR s.id IS NOT NULL)
			  AND (n.page_id IS NULL OR (p.id IS NOT NULL `+mirrorCond+`))
			  AND (n.page_id IS NOT NULL OR t.id IS NOT NULL)
			  AND 1 - n.dist >= ?
			ORDER BY n.dist
			LIMIT ?`, args...).Scan(&rows).Error
	})
	if err != nil {
		return out, err
	}

	seen := map[string]bool{}
	var pageIDs []string
	for _, x := range rows {
		if x.PageID != "" {
			pageIDs = append(pageIDs, x.PageID)
		}
	}
	crumbs := (&DocRepository{db: r.db}).Breadcrumbs(pageIDs)
	for _, x := range rows {
		link := "/tasks?doc=" + x.OwnerKind + ":" + x.OwnerID
		hit := domain.SearchHit{
			Kind: domain.SearchDoc, ID: x.OwnerID, OwnerKind: x.OwnerKind, OwnerID: x.OwnerID,
			Match: domain.BranchSemantic, Similarity: 1 - x.Dist,
		}
		if x.PageID != "" {
			hit.ID, hit.PageID, hit.Title = x.PageID, x.PageID, x.PageTitle
			path := []string{x.Name}
			for _, c := range crumbs[x.PageID] {
				path = append(path, c.Title)
			}
			hit.Where = strings.Join(path, " › ")
			hit.Link = link + "&page=" + x.PageID
		} else {
			hit.Title, hit.Where, hit.Tab = x.Name, x.Tab, x.Tab
			hit.Link = link + "&tab=" + x.Tab
		}
		k := domain.SearchHitKey(hit)
		if seen[k] {
			continue
		}
		seen[k] = true
		if x.Unit == domain.EmbeddingUnitSection {
			hit.Section, hit.SectionID = x.Heading, x.SectionID
			hit.Snippet = semanticSnippet(x.Heading + ": " + x.OwnText)
		} else {
			hit.Snippet = semanticSnippet(domain.LeadText(x.Body))
		}
		out = append(out, hit)
		if len(out) == limit {
			break
		}
	}
	return out, nil
}

// semanticSnippet: the first words of the unit, cleaned like a lexical one
// but without marks, since no word of the query is in it necessarily.
func semanticSnippet(text string) string {
	words := strings.Fields(domain.CleanSnippet(text))
	if len(words) > semanticSnippetWords {
		return strings.Join(words[:semanticSnippetWords], " ") + " …"
	}
	return strings.Join(words, " ")
}
