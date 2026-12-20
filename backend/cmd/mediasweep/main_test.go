package main

import (
	"bytes"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func TestParseConfigDefaultsToDryRunAnd30Days(t *testing.T) {
	cfg, err := parseConfig(nil, func(string) string { return "" })
	if err != nil {
		t.Fatalf("parseConfig failed: %v", err)
	}
	if cfg.deleteMode {
		t.Fatal("deleteMode must default to false (dry-run)")
	}
	if cfg.graceDays != 30 {
		t.Fatalf("graceDays = %d, want 30", cfg.graceDays)
	}
	if !slices.Equal(cfg.prefixes, domain.DefaultMediaSweepPrefixes) {
		t.Fatalf("prefixes = %v, want %v", cfg.prefixes, domain.DefaultMediaSweepPrefixes)
	}
}

func TestParseConfigFlagsAndValidation(t *testing.T) {
	cfg, err := parseConfig(
		[]string{"-delete", "-grace-days", "45", "-prefixes", "tasks/, docs/", "-json", "-list-keys"},
		func(string) string { return "" },
	)
	if err != nil {
		t.Fatalf("parseConfig failed: %v", err)
	}
	if !cfg.deleteMode || cfg.graceDays != 45 || !cfg.asJSON || !cfg.listKeys {
		t.Fatalf("unexpected cfg: %+v", cfg)
	}
	if !slices.Equal(cfg.prefixes, []string{"tasks/", "docs/"}) {
		t.Fatalf("prefixes = %v", cfg.prefixes)
	}

	for _, bad := range [][]string{{"-grace-days", "0"}, {"-grace-days", "-1"}} {
		if _, err := parseConfig(bad, func(string) string { return "" }); err == nil {
			t.Fatalf("expected error for %v", bad)
		}
	}
	for _, raw := range []string{"0", "-5", "abc"} {
		if _, err := parseConfig(nil, func(k string) string {
			if k == "MEDIA_SWEEP_GRACE_DAYS" {
				return raw
			}
			return ""
		}); err == nil {
			t.Fatalf("expected error for MEDIA_SWEEP_GRACE_DAYS=%q", raw)
		}
	}
}

func TestFormatReportIncludesPerPrefixAndTotal(t *testing.T) {
	report := &service.MediaSweepReport{
		DryRun:       true,
		Grace:        30 * 24 * time.Hour,
		Cutoff:       time.Date(2026, 11, 19, 10, 0, 0, 0, time.UTC),
		TotalScanned: 5,
		OrphanCount:  1,
		OrphanBytes:  1048576,
		Prefixes: []service.PrefixSweepStats{
			{
				Prefix:       "tasks/",
				Scanned:      5,
				KeptLive:     3,
				SkippedGrace: 1,
				OrphanCount:  1,
				OrphanBytes:  1048576,
				OrphanKeys:   []string{"tasks/t1/orphan.webp"},
			},
		},
	}

	var buf bytes.Buffer
	if err := formatReport(&buf, report, false); err != nil {
		t.Fatalf("formatReport text failed: %v", err)
	}
	out := buf.String()
	for _, want := range []string{"mode=dry-run", "grace=30d", "tasks/", "orphans=1", "1.00 MB", "tasks/t1/orphan.webp"} {
		if !strings.Contains(out, want) {
			t.Fatalf("output missing %q:\n%s", want, out)
		}
	}

	buf.Reset()
	if err := formatReport(&buf, report, true); err != nil {
		t.Fatalf("formatReport json failed: %v", err)
	}
	if !strings.Contains(buf.String(), `"orphanBytes": 1048576`) {
		t.Fatalf("unexpected JSON output:\n%s", buf.String())
	}
}
