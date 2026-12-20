package repository

import (
	"context"
	"fmt"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
)

// MediaSweepRepository loads every active attachment key, markdown body, and
// retained revision body across the database for orphan media collection.
type MediaSweepRepository struct {
	db *gorm.DB
}

func NewMediaSweepRepository(db *gorm.DB) *MediaSweepRepository {
	return &MediaSweepRepository{db: db}
}

type attachmentKeyRow struct {
	ID        string
	Path      string
	URL       string
	IsDeleted bool
}

// LoadMediaReferences snapshots all attachment rows, live text bodies, and
// retained DocVersion/DocPageVersion/NoteRevision history.
func (r *MediaSweepRepository) LoadMediaReferences(ctx context.Context) (domain.MediaReferenceSnapshot, error) {
	snap := domain.MediaReferenceSnapshot{
		AllAttachmentsByID: map[string]string{},
	}

	for _, spec := range []struct {
		table         string
		hasSoftDelete bool
		hasURL        bool
	}{
		{table: "item_attachments", hasSoftDelete: true, hasURL: true},
		{table: "doc_attachments", hasSoftDelete: true, hasURL: true},
		{table: "doc_point_message_files", hasSoftDelete: false, hasURL: false},
		{table: "note_attachments", hasSoftDelete: true, hasURL: true},
		{table: "chat_attachments", hasSoftDelete: false, hasURL: true},
		{table: "dm_attachments", hasSoftDelete: false, hasURL: true},
		{table: "post_attachments", hasSoftDelete: false, hasURL: true},
	} {
		if err := r.loadAttachmentTable(ctx, spec.table, spec.hasSoftDelete, spec.hasURL, &snap.LiveAttachments, snap.AllAttachmentsByID); err != nil {
			return domain.MediaReferenceSnapshot{}, err
		}
	}

	var legacyPointPaths []string
	if err := r.db.WithContext(ctx).
		Raw(`SELECT attachment_path FROM doc_point_messages WHERE attachment_path IS NOT NULL AND attachment_path <> ''`).
		Scan(&legacyPointPaths).Error; err != nil {
		return domain.MediaReferenceSnapshot{}, fmt.Errorf("media sweep: doc_point_messages attachment_path: %w", err)
	}
	for _, p := range legacyPointPaths {
		snap.LiveAttachments = append(snap.LiveAttachments, domain.MediaAttachmentRef{Path: p})
	}

	bodyQueries := []struct {
		name string
		sql  string
	}{
		{"items.description", `SELECT description FROM items WHERE deleted_at IS NULL AND description IS NOT NULL AND description <> ''`},
		{"items.handoff", `SELECT handoff FROM items WHERE deleted_at IS NULL AND handoff IS NOT NULL AND handoff <> ''`},
		{"items.acceptance_test", `SELECT acceptance_test FROM items WHERE deleted_at IS NULL AND acceptance_test IS NOT NULL AND acceptance_test <> ''`},
		{"item_comments", `SELECT body FROM item_comments WHERE deleted_at IS NULL AND body IS NOT NULL AND body <> ''`},
		{"docs.body", `SELECT body FROM docs WHERE body IS NOT NULL AND body <> ''`},
		{"docs.pinned_line", `SELECT pinned_line FROM docs WHERE pinned_line IS NOT NULL AND pinned_line <> ''`},
		{"docs.review_request_note", `SELECT review_request_note FROM docs WHERE review_request_note IS NOT NULL AND review_request_note <> ''`},
		{"docs.changes_request_note", `SELECT changes_request_note FROM docs WHERE changes_request_note IS NOT NULL AND changes_request_note <> ''`},
		{"doc_tabs", `SELECT body FROM doc_tabs WHERE body IS NOT NULL AND body <> ''`},
		// Trashed doc pages and notes can still be restored, so their bodies stay live.
		{"doc_pages", `SELECT body FROM doc_pages WHERE body IS NOT NULL AND body <> ''`},
		{"doc_page_points.text", `SELECT text FROM doc_page_points WHERE text IS NOT NULL AND text <> ''`},
		{"doc_page_points.target", `SELECT target FROM doc_page_points WHERE target IS NOT NULL AND target <> ''`},
		{"doc_page_points.status_note", `SELECT status_note FROM doc_page_points WHERE status_note IS NOT NULL AND status_note <> ''`},
		{"notes", `SELECT body FROM notes WHERE body IS NOT NULL AND body <> ''`},
		{"chat_messages", `SELECT body FROM chat_messages WHERE deleted_at IS NULL AND body IS NOT NULL AND body <> ''`},
		{"dm_messages", `SELECT body FROM dm_messages WHERE deleted_at IS NULL AND body IS NOT NULL AND body <> ''`},
		{"call_messages", `SELECT body FROM call_messages WHERE deleted_at IS NULL AND body IS NOT NULL AND body <> ''`},
		{"posts", `SELECT body FROM posts WHERE body IS NOT NULL AND body <> ''`},
		{"post_comments", `SELECT body FROM post_comments WHERE body IS NOT NULL AND body <> ''`},
		{"decisions", `SELECT body FROM decisions WHERE body IS NOT NULL AND body <> ''`},
		{"incidents", `SELECT body FROM incidents WHERE body IS NOT NULL AND body <> ''`},
		{"doc_point_messages.body", `SELECT body FROM doc_point_messages WHERE body IS NOT NULL AND body <> ''`},
		{"doc_point_messages.amended_text", `SELECT amended_text FROM doc_point_messages WHERE amended_text IS NOT NULL AND amended_text <> ''`},
		{"requests.summary", `SELECT summary FROM requests WHERE summary IS NOT NULL AND summary <> ''`},
		{"requests.body", `SELECT body::text FROM requests WHERE body IS NOT NULL`},
		{"requests.answer", `SELECT answer::text FROM requests WHERE answer IS NOT NULL`},
		{"request_versions.summary", `SELECT summary FROM request_versions WHERE summary IS NOT NULL AND summary <> ''`},
		{"request_versions.body", `SELECT body::text FROM request_versions WHERE body IS NOT NULL`},
		{"goals.objective", `SELECT objective FROM goals WHERE objective IS NOT NULL AND objective <> ''`},
		{"goals.source_url", `SELECT source_url FROM goals WHERE source_url IS NOT NULL AND source_url <> ''`},
		{"goals.done_criterion", `SELECT done_criterion FROM goals WHERE done_criterion IS NOT NULL AND done_criterion <> ''`},
		{"goal_entries.body", `SELECT body FROM goal_entries WHERE body IS NOT NULL AND body <> ''`},
		{"repo_docs.body", `SELECT body FROM repo_docs WHERE body IS NOT NULL AND body <> ''`},
		{"collections.description", `SELECT description FROM collections WHERE description IS NOT NULL AND description <> ''`},
		{"collection_nodes.url", `SELECT url FROM collection_nodes WHERE url IS NOT NULL AND url <> ''`},
		{"collection_nodes.headers", `SELECT headers::text FROM collection_nodes WHERE headers IS NOT NULL`},
		{"collection_nodes.body", `SELECT body FROM collection_nodes WHERE body IS NOT NULL AND body <> ''`},
		{"action_records.summary", `SELECT summary FROM action_records WHERE summary IS NOT NULL AND summary <> ''`},
		{"action_records.backup_ref", `SELECT backup_ref FROM action_records WHERE backup_ref IS NOT NULL AND backup_ref <> ''`},
		{"action_records.revert_ref", `SELECT revert_ref FROM action_records WHERE revert_ref IS NOT NULL AND revert_ref <> ''`},
		{"action_records.verified", `SELECT verified FROM action_records WHERE verified IS NOT NULL AND verified <> ''`},
		{"action_records.links", `SELECT links::text FROM action_records WHERE links IS NOT NULL`},
		{"authority_rules.source", `SELECT source FROM authority_rules WHERE source IS NOT NULL AND source <> ''`},
		{"authority_rules.why", `SELECT why FROM authority_rules WHERE why IS NOT NULL AND why <> ''`},
		{"space_sources.ref", `SELECT ref FROM space_sources WHERE ref IS NOT NULL AND ref <> ''`},
		{"space_sources.note", `SELECT note FROM space_sources WHERE note IS NOT NULL AND note <> ''`},
		{"provisioning_requests.reason", `SELECT reason FROM provisioning_requests WHERE reason IS NOT NULL AND reason <> ''`},
		{"provisioning_requests.decision_note", `SELECT decision_note FROM provisioning_requests WHERE decision_note IS NOT NULL AND decision_note <> ''`},
		{"server_templates.description", `SELECT description FROM server_templates WHERE description IS NOT NULL AND description <> ''`},
		{"server_template_versions.note", `SELECT note FROM server_template_versions WHERE note IS NOT NULL AND note <> ''`},
		{"server_config_versions.note", `SELECT note FROM server_config_versions WHERE note IS NOT NULL AND note <> ''`},
	}
	for _, q := range bodyQueries {
		if err := r.appendTexts(ctx, q.name, q.sql, &snap.Bodies); err != nil {
			return domain.MediaReferenceSnapshot{}, err
		}
	}

	revisionQueries := []struct {
		name string
		sql  string
	}{
		{"doc_versions", `SELECT body FROM doc_versions WHERE body IS NOT NULL AND body <> ''`},
		{"doc_page_versions", `SELECT body FROM doc_page_versions WHERE body IS NOT NULL AND body <> ''`},
		{"note_revisions", `SELECT body FROM note_revisions WHERE body IS NOT NULL AND body <> ''`},
	}
	for _, q := range revisionQueries {
		if err := r.appendTexts(ctx, q.name, q.sql, &snap.RevisionBodies); err != nil {
			return domain.MediaReferenceSnapshot{}, err
		}
	}

	return snap, nil
}

func (r *MediaSweepRepository) loadAttachmentTable(
	ctx context.Context,
	table string,
	hasSoftDelete, hasURL bool,
	live *[]domain.MediaAttachmentRef,
	byID map[string]string,
) error {
	urlCol := "'' AS url"
	urlFilter := "path <> ''"
	if hasURL {
		urlCol = "COALESCE(url, '') AS url"
		urlFilter = "(path <> '' OR url <> '')"
	}
	deletedCol := "false AS is_deleted"
	if hasSoftDelete {
		deletedCol = "(deleted_at IS NOT NULL) AS is_deleted"
	}

	var rows []attachmentKeyRow
	query := fmt.Sprintf(`SELECT id, COALESCE(path, '') AS path, %s, %s FROM %s WHERE %s`, urlCol, deletedCol, table, urlFilter)
	if err := r.db.WithContext(ctx).Raw(query).Scan(&rows).Error; err != nil {
		return fmt.Errorf("media sweep: %s: %w", table, err)
	}
	for _, row := range rows {
		ref := domain.MediaAttachmentRef{ID: row.ID, Path: row.Path, URL: row.URL}
		key := ref.Key()
		if key == "" {
			continue
		}
		if row.ID != "" {
			byID[row.ID] = key
		}
		if !row.IsDeleted {
			*live = append(*live, ref)
		}
	}
	return nil
}

func (r *MediaSweepRepository) appendTexts(ctx context.Context, source, query string, dst *[]string) error {
	var rows []string
	if err := r.db.WithContext(ctx).Raw(query).Scan(&rows).Error; err != nil {
		return fmt.Errorf("media sweep: %s: %w", source, err)
	}
	*dst = append(*dst, rows...)
	return nil
}
