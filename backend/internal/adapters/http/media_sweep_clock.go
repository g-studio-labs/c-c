package http

import (
	"context"
	"fmt"
	"os/signal"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
	"gorm.io/gorm"
)

const defaultMediaSweepInterval = 24 * time.Hour

type mediaSweepClockConfig struct {
	enabled  bool
	delete   bool
	grace    time.Duration
	interval time.Duration
}

func mediaSweepConfigFromEnv(getenv func(string) string) (mediaSweepClockConfig, error) {
	mode := strings.ToLower(strings.TrimSpace(getenv("MEDIA_SWEEP_MODE")))
	switch mode {
	case "", "off", "disabled":
		return mediaSweepClockConfig{}, nil
	case "dry-run", "dryrun":
	case "delete":
	default:
		return mediaSweepClockConfig{}, fmt.Errorf("unknown MEDIA_SWEEP_MODE %q (expected off, dry-run, or delete)", mode)
	}

	grace := domain.DefaultMediaSweepGrace
	if raw := strings.TrimSpace(getenv("MEDIA_SWEEP_GRACE_DAYS")); raw != "" {
		days, err := strconv.Atoi(raw)
		if err != nil || days <= 0 {
			return mediaSweepClockConfig{}, fmt.Errorf("invalid MEDIA_SWEEP_GRACE_DAYS %q (must be >= 1)", raw)
		}
		grace = time.Duration(days) * 24 * time.Hour
	}

	interval := defaultMediaSweepInterval
	if raw := strings.TrimSpace(getenv("MEDIA_SWEEP_INTERVAL")); raw != "" {
		d, err := time.ParseDuration(raw)
		if err != nil || d <= 0 {
			return mediaSweepClockConfig{}, fmt.Errorf("invalid MEDIA_SWEEP_INTERVAL %q", raw)
		}
		interval = d
	}

	return mediaSweepClockConfig{
		enabled:  true,
		delete:   mode == "delete",
		grace:    grace,
		interval: interval,
	}, nil
}

// startMediaSweepClock runs a periodic orphan media sweep only when explicitly
// enabled via MEDIA_SWEEP_MODE (dry-run or delete) and mediastore is configured.
func startMediaSweepClock(db *gorm.DB) {
	cfg, err := mediaSweepConfigFromEnv(func(k string) string { return repository.GetEnv(k, "") })
	if err != nil {
		lg.Warn("media sweep: " + err.Error() + " — disabled")
		return
	}
	if !cfg.enabled {
		return
	}
	store, err := mediastore.New(
		context.Background(),
		repository.GetEnv("REPORTS_MEDIA_BUCKET", ""),
		repository.GetEnv("REPORTS_MEDIA_REGION", ""),
		repository.GetEnv("REPORTS_MEDIA_ACCESS_KEY_ID", ""),
		repository.GetEnv("REPORTS_MEDIA_SECRET_ACCESS_KEY", ""),
	)
	if err != nil {
		lg.Warn("media sweep: mediastore init failed: " + err.Error())
		return
	}
	if !store.Enabled() {
		lg.Warn("media sweep: REPORTS_MEDIA_BUCKET not configured — disabled")
		return
	}

	svc := service.NewMediaSweeperService(store, repository.NewMediaSweepRepository(db))
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	go func() {
		defer stop()
		runOnce := func() {
			report, err := svc.Sweep(ctx, service.MediaSweepOptions{
				Delete: cfg.delete,
				Grace:  cfg.grace,
			})
			if err != nil {
				lg.Warn("media sweep failed: " + err.Error())
				return
			}
			lg.Info(formatMediaSweepLog(report))
		}
		runOnce()
		tick := time.NewTicker(cfg.interval)
		defer tick.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
				runOnce()
			}
		}
	}()
}

func formatMediaSweepLog(report *service.MediaSweepReport) string {
	mode := "dry-run"
	if !report.DryRun {
		mode = "delete"
	}
	var parts []string
	for _, p := range report.Prefixes {
		parts = append(parts, fmt.Sprintf("%s=%d(%dB)", p.Prefix, p.OrphanCount, p.OrphanBytes))
	}
	return fmt.Sprintf("media sweep (%s): scanned=%d orphans=%d orphan_bytes=%d deleted=%d [%s]",
		mode, report.TotalScanned, report.OrphanCount, report.OrphanBytes, report.DeletedCount, strings.Join(parts, " "))
}
