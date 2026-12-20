package service

import (
	"context"
	"errors"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

type fakeMediaObjectStore struct {
	enabled bool
	objects map[string]mediastore.ObjectInfo
	deleted []string
	listErr error
	deleteErr error
}

func (f *fakeMediaObjectStore) Enabled() bool { return f.enabled }

func (f *fakeMediaObjectStore) List(_ context.Context, prefix string) ([]mediastore.ObjectInfo, error) {
	if !f.enabled {
		return nil, mediastore.ErrDisabled
	}
	if f.listErr != nil {
		return nil, f.listErr
	}
	var out []mediastore.ObjectInfo
	for k, obj := range f.objects {
		if strings.HasPrefix(k, prefix) {
			out = append(out, obj)
		}
	}
	slices.SortFunc(out, func(a, b mediastore.ObjectInfo) int {
		return strings.Compare(a.Key, b.Key)
	})
	return out, nil
}

func (f *fakeMediaObjectStore) Delete(_ context.Context, keys ...string) error {
	if !f.enabled {
		return mediastore.ErrDisabled
	}
	if f.deleteErr != nil {
		return f.deleteErr
	}
	for _, k := range keys {
		f.deleted = append(f.deleted, k)
		delete(f.objects, k)
	}
	return nil
}

type fakeMediaRefLoader struct {
	snap domain.MediaReferenceSnapshot
	err  error
}

func (f *fakeMediaRefLoader) LoadMediaReferences(context.Context) (domain.MediaReferenceSnapshot, error) {
	return f.snap, f.err
}

func mediaSweepFixture(now time.Time) (*fakeMediaObjectStore, *fakeMediaRefLoader) {
	oldTime := now.Add(-45 * 24 * time.Hour)
	graceTime := now.Add(-10 * 24 * time.Hour)
	exactBoundary := now.Add(-30 * 24 * time.Hour) // Not strictly before cutoff -> kept by grace.

	store := &fakeMediaObjectStore{
		enabled: true,
		objects: map[string]mediastore.ObjectInfo{
			// Eligible orphans (> 30d, unreferenced anywhere).
			"tasks/t1/orphan.webp": {Key: "tasks/t1/orphan.webp", LastModified: oldTime, Size: 1500},
			"chat/sp1/orphan.png":  {Key: "chat/sp1/orphan.png", LastModified: oldTime, Size: 2500},
			// Within 30-day grace window -> never eligible.
			"tasks/t1/recent.webp":     {Key: "tasks/t1/recent.webp", LastModified: graceTime, Size: 900},
			"tasks/t1/zero-mtime.webp": {Key: "tasks/t1/zero-mtime.webp", LastModified: time.Time{}, Size: 777},
			"notes/n1/boundary.webp":   {Key: "notes/n1/boundary.webp", LastModified: exactBoundary, Size: 800},
			// Referenced in live attachment tables.
			"tasks/t1/att-table.webp": {Key: "tasks/t1/att-table.webp", LastModified: oldTime, Size: 3000},
			"docs/d1/legacy-url.png":  {Key: "docs/d1/legacy-url.png", LastModified: oldTime, Size: 3100},
			// Soft-deleted attachment row, still cited in current markdown body (by proxy URL and bucket URL).
			"tasks/t1/cited-proxy.webp":  {Key: "tasks/t1/cited-proxy.webp", LastModified: oldTime, Size: 4000},
			"chat/sp1/cited-bucket.webp": {Key: "chat/sp1/cited-bucket.webp", LastModified: oldTime, Size: 4100},
			// Cited ONLY in retained DocVersion / NoteRevision history.
			"docs/d1/only-doc-version.webp":  {Key: "docs/d1/only-doc-version.webp", LastModified: oldTime, Size: 5000},
			"notes/n1/only-note-rev.webp":    {Key: "notes/n1/only-note-rev.webp", LastModified: oldTime, Size: 5100},
			"docs/d1/only-docver-proxy.webp": {Key: "docs/d1/only-docver-proxy.webp", LastModified: oldTime, Size: 5200},
			// Outside swept prefixes (e.g. recordings/) -> untouched.
			"recordings/rec-1/final.mp4": {Key: "recordings/rec-1/final.mp4", LastModified: oldTime, Size: 99999},
		},
	}

	loader := &fakeMediaRefLoader{
		snap: domain.MediaReferenceSnapshot{
			LiveAttachments: []domain.MediaAttachmentRef{
				{ID: "att-1", Path: "tasks/t1/att-table.webp"},
				{ID: "att-2", URL: "https://guz-reports-media.s3.mx-central-1.amazonaws.com/docs/d1/legacy-url.png"},
			},
			AllAttachmentsByID: map[string]string{
				"att-1":          "tasks/t1/att-table.webp",
				"att-soft-proxy": "tasks/t1/cited-proxy.webp",
				"att-docver":     "docs/d1/only-docver-proxy.webp",
			},
			Bodies: []string{
				"Look at ![shot](/api/v1/tasks/t1/attachments/att-soft-proxy/raw)",
				"Old link: https://guz-reports-media.s3.mx-central-1.amazonaws.com/chat/sp1/cited-bucket.webp",
			},
			RevisionBodies: []string{
				"Historical doc tab: ![old](docs/d1/only-doc-version.webp) and ![proxy](/api/v1/docs/d1/attachments/att-docver/raw)",
				"Historical note: https://guz-reports-media.s3.mx-central-1.amazonaws.com/notes/n1/only-note-rev.webp",
			},
		},
	}
	return store, loader
}

func TestMediaSweeperDryRunCountsAndDeletesNothing(t *testing.T) {
	now := time.Date(2026, 12, 19, 10, 0, 0, 0, time.UTC)
	store, loader := mediaSweepFixture(now)
	svc := NewMediaSweeperService(store, loader)

	report, err := svc.Sweep(context.Background(), MediaSweepOptions{
		IncludeKeys: true,
		Now:         func() time.Time { return now },
	})
	if err != nil {
		t.Fatalf("Sweep dry-run failed: %v", err)
	}
	if !report.DryRun {
		t.Fatal("expected DryRun=true by default")
	}
	if len(store.deleted) != 0 {
		t.Fatalf("dry-run deleted objects: %v", store.deleted)
	}
	if report.DeletedCount != 0 || report.DeletedBytes != 0 {
		t.Fatalf("dry-run reported deleted counts: %d (%d bytes)", report.DeletedCount, report.DeletedBytes)
	}
	if report.OrphanCount != 2 || report.OrphanBytes != 4000 {
		t.Fatalf("dry-run orphans = %d (%d bytes), want 2 (4000 bytes)", report.OrphanCount, report.OrphanBytes)
	}
	if len(store.objects) != 13 {
		t.Fatalf("dry-run modified store objects: got %d, want 13", len(store.objects))
	}

	byPrefix := map[string]PrefixSweepStats{}
	for _, p := range report.Prefixes {
		byPrefix[p.Prefix] = p
	}
	if p := byPrefix["tasks/"]; p.OrphanCount != 1 || p.OrphanBytes != 1500 || p.SkippedGrace != 2 || p.KeptLive != 2 {
		t.Fatalf("unexpected tasks/ stats: %+v", p)
	}
	if p := byPrefix["chat/"]; p.OrphanCount != 1 || p.OrphanBytes != 2500 || p.KeptLive != 1 {
		t.Fatalf("unexpected chat/ stats: %+v", p)
	}
	if p := byPrefix["docs/"]; p.OrphanCount != 0 || p.KeptLive != 3 {
		t.Fatalf("unexpected docs/ stats: %+v", p)
	}
	if p := byPrefix["notes/"]; p.OrphanCount != 0 || p.SkippedGrace != 1 || p.KeptLive != 1 {
		t.Fatalf("unexpected notes/ stats: %+v", p)
	}
}

func TestMediaSweeperDeleteModePreservesAllProtectedObjects(t *testing.T) {
	now := time.Date(2026, 12, 19, 10, 0, 0, 0, time.UTC)
	store, loader := mediaSweepFixture(now)
	svc := NewMediaSweeperService(store, loader)

	report, err := svc.Sweep(context.Background(), MediaSweepOptions{
		Delete: true,
		Now:    func() time.Time { return now },
	})
	if err != nil {
		t.Fatalf("Sweep delete mode failed: %v", err)
	}
	if report.DryRun {
		t.Fatal("expected DryRun=false when Delete=true")
	}
	if report.DeletedCount != 2 || report.DeletedBytes != 4000 {
		t.Fatalf("deleted = %d (%d bytes), want 2 (4000 bytes)", report.DeletedCount, report.DeletedBytes)
	}

	slices.Sort(store.deleted)
	wantDeleted := []string{"chat/sp1/orphan.png", "tasks/t1/orphan.webp"}
	if !slices.Equal(store.deleted, wantDeleted) {
		t.Fatalf("deleted keys = %v, want %v", store.deleted, wantDeleted)
	}

	for _, preserved := range []string{
		"tasks/t1/recent.webp",
		"tasks/t1/zero-mtime.webp",
		"notes/n1/boundary.webp",
		"tasks/t1/att-table.webp",
		"docs/d1/legacy-url.png",
		"tasks/t1/cited-proxy.webp",
		"chat/sp1/cited-bucket.webp",
		"docs/d1/only-doc-version.webp",
		"notes/n1/only-note-rev.webp",
		"docs/d1/only-docver-proxy.webp",
		"recordings/rec-1/final.mp4",
	} {
		if _, ok := store.objects[preserved]; !ok {
			t.Fatalf("preserved object was deleted: %s", preserved)
		}
	}
}

func TestMediaSweeperFailsClosedOnErrors(t *testing.T) {
	now := time.Date(2026, 12, 19, 10, 0, 0, 0, time.UTC)
	store, loader := mediaSweepFixture(now)

	svc := NewMediaSweeperService(store, &fakeMediaRefLoader{err: errors.New("db down")})
	if _, err := svc.Sweep(context.Background(), MediaSweepOptions{Delete: true, Now: func() time.Time { return now }}); err == nil {
		t.Fatal("expected error when reference loader fails")
	}
	if len(store.deleted) != 0 {
		t.Fatalf("deleted objects despite loader error: %v", store.deleted)
	}

	store.listErr = errors.New("s3 list failed")
	if _, err := NewMediaSweeperService(store, loader).Sweep(context.Background(), MediaSweepOptions{Delete: true, Now: func() time.Time { return now }}); err == nil {
		t.Fatal("expected error when store.List fails")
	}
	if len(store.deleted) != 0 {
		t.Fatalf("deleted objects despite list error: %v", store.deleted)
	}

	store.listErr = nil
	if _, err := NewMediaSweeperService(store, loader).Sweep(context.Background(), MediaSweepOptions{Grace: -time.Hour, Now: func() time.Time { return now }}); !errors.Is(err, ErrInvalidMediaSweepGrace) {
		t.Fatalf("expected ErrInvalidMediaSweepGrace, got %v", err)
	}
}
