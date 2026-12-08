package service

import (
	"context"
	"fmt"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Embedder is the embedding service (adapters/embedder.Client).
type Embedder interface {
	Embed(ctx context.Context, kind string, texts []string) (model string, vecs [][]float32, err error)
	Model(ctx context.Context) (string, error)
}

const (
	EmbeddingBatch = 16
	// How long one /embed may take. The fill lock is held meanwhile, so the
	// other replica does not spend the same work twice.
	embedCallTimeout = 10 * time.Second
	fillBusyTick     = 5 * time.Second
	fillIdleTick     = 30 * time.Second
	fillMaxBackoff   = 60 * time.Second
)

// EmbeddingFiller gives a vector to every live doc unit that lacks one for
// the service's model, and sweeps what is no longer live. The service only
// computes vectors; the fences (org, deletions, mirrors) live in the query.
type EmbeddingFiller struct {
	repo  *repository.EmbeddingRepository
	emb   Embedder
	batch int
	model string
}

func NewEmbeddingFiller(repo *repository.EmbeddingRepository, emb Embedder) *EmbeddingFiller {
	return &EmbeddingFiller{repo: repo, emb: emb, batch: EmbeddingBatch}
}

// FillRound is what one round did.
type FillRound struct {
	// Skipped: another replica held the lock; nothing was asked nor written.
	Skipped  bool
	Embedded int
	Swept    int64
}

// Round runs one pass. An error from the service leaves the database as it
// was: nothing is written before every vector is in hand.
func (f *EmbeddingFiller) Round(ctx context.Context) (FillRound, error) {
	var r FillRound
	// Asked every round: a service that switched models has nothing pending
	// under the old name, so only /healthz would tell.
	cctx, cancel := context.WithTimeout(ctx, embedCallTimeout)
	m, err := f.emb.Model(cctx)
	cancel()
	if err != nil {
		return r, err
	}
	f.model = m
	got, err := f.repo.WithFillLock(func(tx *repository.EmbeddingRepository) error {
		units, err := tx.PendingUnits(f.model, f.batch)
		if err != nil {
			return err
		}
		if len(units) > 0 {
			texts := make([]string, len(units))
			for i, u := range units {
				texts[i] = u.Text()
			}
			cctx, cancel := context.WithTimeout(ctx, embedCallTimeout)
			model, vecs, err := f.emb.Embed(cctx, domain.EmbedKindPassage, texts)
			cancel()
			if err != nil {
				return err
			}
			// The model comes from the answer: if the service changed it, the
			// new rows go under the new name and the next rounds fill the rest.
			f.model = model
			for i, u := range units {
				if err := tx.UpsertEmbedding(model, u, vecs[i]); err != nil {
					return err
				}
			}
			r.Embedded = len(units)
		}
		if len(units) < f.batch {
			n, err := tx.SweepDead()
			if err != nil {
				return err
			}
			r.Swept += n
		}
		if len(units) == 0 {
			n, err := tx.DropOtherModels(f.model)
			if err != nil {
				return err
			}
			r.Swept += n
		}
		return nil
	})
	if err != nil {
		r.Embedded = 0
		return r, err
	}
	r.Skipped = !got
	return r, nil
}

// Run loops until ctx ends: every 5 s while there is work, every 30 s when
// idle, and backing off up to a minute while the service fails. It never
// stops the backend.
func (f *EmbeddingFiller) Run(ctx context.Context) {
	wait, backoff := fillBusyTick, fillBusyTick
	for {
		select {
		case <-ctx.Done():
			return
		case <-time.After(wait):
		}
		r, err := f.Round(ctx)
		switch {
		case err != nil:
			lg.Warn("search embeddings: " + err.Error())
			backoff = min(backoff*2, fillMaxBackoff)
			wait = backoff
			continue
		case r.Embedded > 0:
			wait = fillBusyTick
		default:
			wait = fillIdleTick
		}
		backoff = fillBusyTick
		if r.Embedded > 0 || r.Swept > 0 {
			lg.Info(fmt.Sprintf("search embeddings: %d embedded, %d swept", r.Embedded, r.Swept))
		}
	}
}
