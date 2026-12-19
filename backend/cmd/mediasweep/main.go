// Command mediasweep scans S3 prefixes in the shared reports-media bucket for
// unreferenced objects older than the grace window (command-and-control-4).
//
// It runs in dry-run mode by default (counting orphan objects and bytes without
// deleting anything) and opens Postgres read-only. Pass -delete explicitly to
// remove eligible orphan objects:
//
//	kubectl -n cac exec deploy/cac-service -- /app/mediasweep
//	kubectl -n cac exec deploy/cac-service -- /app/mediasweep -delete
package main

import (
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/stdlib"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

type cliConfig struct {
	deleteMode bool
	graceDays  int
	prefixes   []string
	asJSON     bool
	listKeys   bool
}

func parseConfig(args []string, getenv func(string) string) (cliConfig, error) {
	defaultGrace := int(domain.DefaultMediaSweepGrace / (24 * time.Hour))
	if raw := strings.TrimSpace(getenv("MEDIA_SWEEP_GRACE_DAYS")); raw != "" {
		n, err := strconv.Atoi(raw)
		if err != nil || n <= 0 {
			return cliConfig{}, fmt.Errorf("invalid MEDIA_SWEEP_GRACE_DAYS=%q (must be >= 1)", raw)
		}
		defaultGrace = n
	}

	fs := flag.NewFlagSet("mediasweep", flag.ContinueOnError)
	deleteMode := fs.Bool("delete", false, "delete eligible orphan objects (default is dry-run)")
	graceDays := fs.Int("grace-days", defaultGrace, "minimum age in days before an unreferenced object is eligible")
	prefixesRaw := fs.String("prefixes", strings.Join(domain.DefaultMediaSweepPrefixes, ","), "comma-separated S3 key prefixes to scan")
	asJSON := fs.Bool("json", false, "emit report as JSON")
	listKeys := fs.Bool("list-keys", false, "include eligible orphan keys in output")
	if err := fs.Parse(args); err != nil {
		return cliConfig{}, err
	}
	if *graceDays <= 0 {
		return cliConfig{}, fmt.Errorf("-grace-days must be >= 1, got %d", *graceDays)
	}

	var prefixes []string
	for _, p := range strings.Split(*prefixesRaw, ",") {
		p = strings.TrimSpace(p)
		if p != "" {
			prefixes = append(prefixes, p)
		}
	}
	return cliConfig{
		deleteMode: *deleteMode,
		graceDays:  *graceDays,
		prefixes:   prefixes,
		asJSON:     *asJSON,
		listKeys:   *listKeys,
	}, nil
}

func openReadOnlyDB(dsn string) (*gorm.DB, error) {
	cfg, err := pgx.ParseConfig(dsn)
	if err != nil {
		return nil, fmt.Errorf("bad database configuration: %w", err)
	}
	if cfg.RuntimeParams == nil {
		cfg.RuntimeParams = map[string]string{}
	}
	cfg.RuntimeParams["default_transaction_read_only"] = "on"
	sqlDB := stdlib.OpenDB(*cfg)
	sqlDB.SetMaxOpenConns(4)
	db, err := gorm.Open(postgres.New(postgres.Config{Conn: sqlDB}), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		return nil, err
	}
	var ro string
	if err := db.Raw(`SHOW default_transaction_read_only`).Scan(&ro).Error; err != nil {
		return nil, err
	}
	if ro != "on" {
		return nil, fmt.Errorf("database connection is not read-only (default_transaction_read_only=%q)", ro)
	}
	return db, nil
}

func formatReport(w io.Writer, report *service.MediaSweepReport, asJSON bool) error {
	if asJSON {
		enc := json.NewEncoder(w)
		enc.SetIndent("", "  ")
		return enc.Encode(report)
	}
	mode := "dry-run"
	if !report.DryRun {
		mode = "delete"
	}
	graceDays := int(report.Grace / (24 * time.Hour))
	if _, err := fmt.Fprintf(w, "mediasweep · mode=%s · grace=%dd · cutoff=%s\n",
		mode, graceDays, report.Cutoff.Format(time.RFC3339)); err != nil {
		return err
	}
	for _, p := range report.Prefixes {
		mb := float64(p.OrphanBytes) / (1024 * 1024)
		if _, err := fmt.Fprintf(w, "  %-8s scanned=%d live=%d grace_skipped=%d orphans=%d orphan_bytes=%d (%.2f MB) deleted=%d deleted_bytes=%d\n",
			p.Prefix, p.Scanned, p.KeptLive, p.SkippedGrace, p.OrphanCount, p.OrphanBytes, mb, p.DeletedCount, p.DeletedBytes); err != nil {
			return err
		}
		for _, k := range p.OrphanKeys {
			if _, err := fmt.Fprintf(w, "    - %s\n", k); err != nil {
				return err
			}
		}
	}
	totalMB := float64(report.OrphanBytes) / (1024 * 1024)
	_, err := fmt.Fprintf(w, "total      scanned=%d orphans=%d orphan_bytes=%d (%.2f MB) deleted=%d deleted_bytes=%d\n",
		report.TotalScanned, report.OrphanCount, report.OrphanBytes, totalMB, report.DeletedCount, report.DeletedBytes)
	return err
}

func main() {
	repository.LoadEnv()
	cfg, err := parseConfig(os.Args[1:], os.Getenv)
	if err != nil {
		fmt.Fprintln(os.Stderr, "mediasweep:", err)
		os.Exit(2)
	}

	ctx := context.Background()
	store, err := mediastore.New(
		ctx,
		repository.GetEnv("REPORTS_MEDIA_BUCKET", ""),
		repository.GetEnv("REPORTS_MEDIA_REGION", ""),
		repository.GetEnv("REPORTS_MEDIA_ACCESS_KEY_ID", ""),
		repository.GetEnv("REPORTS_MEDIA_SECRET_ACCESS_KEY", ""),
	)
	if err != nil {
		fmt.Fprintln(os.Stderr, "mediasweep: mediastore:", err)
		os.Exit(1)
	}
	if !store.Enabled() {
		fmt.Fprintln(os.Stderr, "mediasweep: REPORTS_MEDIA_BUCKET and REPORTS_MEDIA_REGION must be configured")
		os.Exit(1)
	}

	db, err := openReadOnlyDB(repository.DSNFromEnv())
	if err != nil {
		fmt.Fprintln(os.Stderr, "mediasweep: database:", err)
		os.Exit(1)
	}

	svc := service.NewMediaSweeperService(store, repository.NewMediaSweepRepository(db))
	report, err := svc.Sweep(ctx, service.MediaSweepOptions{
		Delete:      cfg.deleteMode,
		Grace:       time.Duration(cfg.graceDays) * 24 * time.Hour,
		Prefixes:    cfg.prefixes,
		IncludeKeys: cfg.listKeys,
	})
	if err != nil {
		fmt.Fprintln(os.Stderr, "mediasweep:", err)
		os.Exit(1)
	}
	if err := formatReport(os.Stdout, report, cfg.asJSON); err != nil {
		fmt.Fprintln(os.Stderr, "mediasweep: write output:", err)
		os.Exit(1)
	}
}
