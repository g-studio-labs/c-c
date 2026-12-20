package http

import (
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func TestMediaSweepConfigDefaultsDisabledAndSafe(t *testing.T) {
	cfg, err := mediaSweepConfigFromEnv(func(string) string { return "" })
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if cfg.enabled || cfg.delete {
		t.Fatalf("expected disabled and delete=false by default: %+v", cfg)
	}

	cfg, err = mediaSweepConfigFromEnv(func(k string) string {
		if k == "MEDIA_SWEEP_MODE" {
			return "dry-run"
		}
		return ""
	})
	if err != nil {
		t.Fatalf("unexpected error for dry-run: %v", err)
	}
	if !cfg.enabled || cfg.delete || cfg.grace != domain.DefaultMediaSweepGrace || cfg.interval != 24*time.Hour {
		t.Fatalf("unexpected dry-run config: %+v", cfg)
	}

	cfg, err = mediaSweepConfigFromEnv(func(k string) string {
		switch k {
		case "MEDIA_SWEEP_MODE":
			return "delete"
		case "MEDIA_SWEEP_GRACE_DAYS":
			return "45"
		case "MEDIA_SWEEP_INTERVAL":
			return "6h"
		}
		return ""
	})
	if err != nil {
		t.Fatalf("unexpected error for delete mode: %v", err)
	}
	if !cfg.enabled || !cfg.delete || cfg.grace != 45*24*time.Hour || cfg.interval != 6*time.Hour {
		t.Fatalf("unexpected delete config: %+v", cfg)
	}

	if _, err := mediaSweepConfigFromEnv(func(k string) string {
		if k == "MEDIA_SWEEP_MODE" {
			return "bogus"
		}
		return ""
	}); err == nil {
		t.Fatal("expected error for unknown MEDIA_SWEEP_MODE")
	}

	for _, bad := range []string{"0", "-1", "nope"} {
		if _, err := mediaSweepConfigFromEnv(func(k string) string {
			switch k {
			case "MEDIA_SWEEP_MODE":
				return "dry-run"
			case "MEDIA_SWEEP_GRACE_DAYS":
				return bad
			}
			return ""
		}); err == nil {
			t.Fatalf("expected error for MEDIA_SWEEP_GRACE_DAYS=%q", bad)
		}
	}
}
