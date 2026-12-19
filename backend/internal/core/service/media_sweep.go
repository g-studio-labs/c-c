package service

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// ErrInvalidMediaSweepGrace is returned when a negative grace duration is supplied.
var ErrInvalidMediaSweepGrace = errors.New("media sweep: grace duration must be non-negative")

// MediaObjectStore is the subset of mediastore.Store needed by the orphan sweeper.
type MediaObjectStore interface {
	Enabled() bool
	List(ctx context.Context, prefix string) ([]mediastore.ObjectInfo, error)
	Delete(ctx context.Context, keys ...string) error
}

// MediaReferenceLoader loads all active attachment rows, markdown bodies, and
// retained revision history from the database.
type MediaReferenceLoader interface {
	LoadMediaReferences(ctx context.Context) (domain.MediaReferenceSnapshot, error)
}

// MediaSweepOptions controls one orphan sweep pass. Zero value is safe: it runs
// in dry-run mode with the 30-day grace window across the four default prefixes.
type MediaSweepOptions struct {
	Delete      bool
	Grace       time.Duration
	Prefixes    []string
	IncludeKeys bool
	Now         func() time.Time
}

// PrefixSweepStats summarizes one scanned S3 prefix.
type PrefixSweepStats struct {
	Prefix       string   `json:"prefix"`
	Scanned      int      `json:"scanned"`
	KeptLive     int      `json:"keptLive"`
	SkippedGrace int      `json:"skippedGrace"`
	OrphanCount  int      `json:"orphanCount"`
	OrphanBytes  int64    `json:"orphanBytes"`
	DeletedCount int      `json:"deletedCount"`
	DeletedBytes int64    `json:"deletedBytes"`
	OrphanKeys   []string `json:"orphanKeys,omitempty"`
}

// MediaSweepReport summarizes a full orphan sweep pass across all prefixes.
type MediaSweepReport struct {
	DryRun       bool               `json:"dryRun"`
	Grace        time.Duration      `json:"grace"`
	Cutoff       time.Time          `json:"cutoff"`
	Prefixes     []PrefixSweepStats `json:"prefixes"`
	TotalScanned int                `json:"totalScanned"`
	OrphanCount  int                `json:"orphanCount"`
	OrphanBytes  int64              `json:"orphanBytes"`
	DeletedCount int                `json:"deletedCount"`
	DeletedBytes int64              `json:"deletedBytes"`
}

// MediaSweeperService identifies (and when Delete is enabled, removes) S3 blobs
// no longer referenced anywhere in cac.
type MediaSweeperService struct {
	store  MediaObjectStore
	loader MediaReferenceLoader
}

func NewMediaSweeperService(store MediaObjectStore, loader MediaReferenceLoader) *MediaSweeperService {
	return &MediaSweeperService{store: store, loader: loader}
}

// Sweep scans S3 prefixes against the database reference snapshot.
func (s *MediaSweeperService) Sweep(ctx context.Context, opts MediaSweepOptions) (*MediaSweepReport, error) {
	if s.store == nil || !s.store.Enabled() {
		return nil, mediastore.ErrDisabled
	}
	if opts.Grace < 0 {
		return nil, ErrInvalidMediaSweepGrace
	}
	grace := opts.Grace
	if grace == 0 {
		grace = domain.DefaultMediaSweepGrace
	}
	nowFn := opts.Now
	if nowFn == nil {
		nowFn = time.Now
	}
	now := nowFn().UTC()
	cutoff := now.Add(-grace)
	prefixes := normalizePrefixes(opts.Prefixes)

	snap, err := s.loader.LoadMediaReferences(ctx)
	if err != nil {
		return nil, fmt.Errorf("media sweep: load references: %w", err)
	}
	referenced := collectReferencedKeys(snap, prefixes)

	type listedPrefix struct {
		prefix  string
		stats   PrefixSweepStats
		orphans []mediastore.ObjectInfo
	}

	listed := make([]listedPrefix, 0, len(prefixes))
	for _, prefix := range prefixes {
		objs, err := s.store.List(ctx, prefix)
		if err != nil {
			return nil, fmt.Errorf("media sweep: list %s: %w", prefix, err)
		}
		st := PrefixSweepStats{Prefix: prefix}
		var orphans []mediastore.ObjectInfo
		for _, obj := range objs {
			st.Scanned++
			if _, ok := referenced[obj.Key]; ok {
				st.KeptLive++
				continue
			}
			// Zero LastModified is treated as within grace so malformed metadata never triggers deletion.
			if obj.LastModified.IsZero() || !obj.LastModified.Before(cutoff) {
				st.SkippedGrace++
				continue
			}
			st.OrphanCount++
			st.OrphanBytes += obj.Size
			if opts.IncludeKeys {
				st.OrphanKeys = append(st.OrphanKeys, obj.Key)
			}
			orphans = append(orphans, obj)
		}
		listed = append(listed, listedPrefix{prefix: prefix, stats: st, orphans: orphans})
	}

	report := &MediaSweepReport{
		DryRun:   !opts.Delete,
		Grace:    grace,
		Cutoff:   cutoff,
		Prefixes: make([]PrefixSweepStats, 0, len(listed)),
	}

	for _, entry := range listed {
		st := entry.stats
		if opts.Delete {
			for _, orphan := range entry.orphans {
				if err := s.store.Delete(ctx, orphan.Key); err != nil {
					report.Prefixes = append(report.Prefixes, st)
					addPrefixTotals(report, st)
					return report, fmt.Errorf("media sweep: delete %s: %w", orphan.Key, err)
				}
				st.DeletedCount++
				st.DeletedBytes += orphan.Size
			}
		}
		report.Prefixes = append(report.Prefixes, st)
		addPrefixTotals(report, st)
	}
	return report, nil
}

func addPrefixTotals(report *MediaSweepReport, st PrefixSweepStats) {
	report.TotalScanned += st.Scanned
	report.OrphanCount += st.OrphanCount
	report.OrphanBytes += st.OrphanBytes
	report.DeletedCount += st.DeletedCount
	report.DeletedBytes += st.DeletedBytes
}

func normalizePrefixes(in []string) []string {
	if len(in) == 0 {
		return append([]string(nil), domain.DefaultMediaSweepPrefixes...)
	}
	out := make([]string, 0, len(in))
	seen := make(map[string]struct{}, len(in))
	for _, p := range in {
		p = strings.TrimPrefix(strings.TrimSpace(p), "/")
		if p == "" {
			continue
		}
		if !strings.HasSuffix(p, "/") {
			p += "/"
		}
		if _, ok := seen[p]; ok {
			continue
		}
		seen[p] = struct{}{}
		out = append(out, p)
	}
	if len(out) == 0 {
		return append([]string(nil), domain.DefaultMediaSweepPrefixes...)
	}
	return out
}

func collectReferencedKeys(snap domain.MediaReferenceSnapshot, prefixes []string) map[string]struct{} {
	ref := make(map[string]struct{}, len(snap.LiveAttachments))
	addKey := func(k string) {
		k = strings.TrimPrefix(strings.TrimSpace(k), "/")
		if k != "" {
			ref[k] = struct{}{}
		}
	}

	for _, att := range snap.LiveAttachments {
		addKey(att.Key())
	}

	scanTexts := func(texts []string) {
		for _, body := range texts {
			for _, k := range domain.ExtractMediaKeys(body, prefixes) {
				addKey(k)
			}
			for _, id := range domain.ExtractMediaCitationIDs(body) {
				if key, ok := snap.AllAttachmentsByID[id]; ok {
					addKey(key)
				}
			}
		}
	}

	scanTexts(snap.Bodies)
	scanTexts(snap.RevisionBodies)
	return ref
}
