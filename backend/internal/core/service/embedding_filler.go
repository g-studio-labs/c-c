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
	// EmbeddingBatch: units per round. The pending query costs the same for
	// 16 or 64 (it hashes every unit to compare), so a round takes 64 and
	// embeds them in calls of embedCallTexts.
	EmbeddingBatch = 64
	embedCallTexts = 8
	// How long one /embed may take. bge-m3 int8 runs one passage at a time on
	// CPU (~0.5-1.6s per passage), so 8 passages need >10s headroom. The fill
	// lock is held meanwhile, so the other replica does not spend the work twice.
	embedCallTimeout = 30 * time.Second
	fillBusyTick     = 5 * time.Second
	// fillIdleMax caps how far apart idle rounds get: a change waits at most
	// this long to get its vector. Lexical search covers it meanwhile.
	fillIdleMax    = 60 * time.Second
	fillMaxBackoff = 60 * time.Second
	// fillFullEvery: even with an unchanged stamp, run the pending query this
	// often, in case a write ever bypasses the timestamps the stamp reads.
	fillFullEvery = 10 * time.Minute
)

// EmbeddingFiller gives a vector to every live doc unit that lacks one for
// the service's model, and sweeps what is no longer live. The service only
// computes vectors; the fences (org, deletions, mirrors) live in the query.
type EmbeddingFiller struct {
	repo  *repository.EmbeddingRepository
	emb   Embedder
	batch int
	model string
	now   func() time.Time
	// clean: the model and source stamp of the last round that found
	// nothing to do, and when. While both hold, rounds skip the query.
	clean struct {
		model, stamp string
		at           time.Time
	}
}

func NewEmbeddingFiller(repo *repository.EmbeddingRepository, emb Embedder) *EmbeddingFiller {
	return &EmbeddingFiller{repo: repo, emb: emb, batch: EmbeddingBatch, now: time.Now}
}

// FillRound is what one round did.
type FillRound struct {
	// Skipped: another replica held the lock; nothing was asked nor written.
	Skipped bool
	// Unchanged: nothing changed since the last round that found nothing to
	// do; the pending query did not run.
	Unchanged bool
	Embedded  int
	Swept     int64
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
	// Taken before the round: a change that lands during it moves the stamp
	// and the next round looks again.
	stamp, err := f.repo.SourceStamp()
	if err != nil {
		return r, err
	}
	if f.clean.stamp == stamp && f.clean.model == m && f.now().Sub(f.clean.at) < fillFullEvery {
		r.Unchanged = true
		return r, nil
	}
	got, err := f.repo.WithFillLock(func(tx *repository.EmbeddingRepository) error {
		units, err := tx.PendingUnits(f.model, f.batch)
		if err != nil {
			return err
		}
		if len(units) > 0 {
			model, vecs, err := f.embedAll(ctx, units)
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
	if got && r.Embedded == 0 && r.Swept == 0 {
		f.clean.model, f.clean.stamp, f.clean.at = m, stamp, f.now()
	}
	return r, nil
}

// embedAll embeds the units in calls of embedCallTexts. All or nothing: a
// failed call, or a model that changes between calls, fails the round.
func (f *EmbeddingFiller) embedAll(ctx context.Context, units []domain.EmbeddingUnit) (string, [][]float32, error) {
	var model string
	vecs := make([][]float32, 0, len(units))
	for start := 0; start < len(units); start += embedCallTexts {
		end := min(start+embedCallTexts, len(units))
		texts := make([]string, 0, end-start)
		for _, u := range units[start:end] {
			texts = append(texts, u.Text())
		}
		cctx, cancel := context.WithTimeout(ctx, embedCallTimeout)
		m, v, err := f.emb.Embed(cctx, domain.EmbedKindPassage, texts)
		cancel()
		if err != nil {
			return "", nil, err
		}
		if model != "" && m != model {
			return "", nil, fmt.Errorf("embedder: model changed mid-round (%s → %s)", model, m)
		}
		model = m
		vecs = append(vecs, v...)
	}
	return model, vecs, nil
}

// fillSchedule decides how long to wait before the next round: 5 s while
// there is work, doubling up to fillIdleMax while there is none, and up to
// fillMaxBackoff while the service fails. Any round that does work brings it
// back to 5 s.
type fillSchedule struct{ wait time.Duration }

func (s *fillSchedule) next(r FillRound, err error) time.Duration {
	switch {
	case err == nil && (r.Embedded > 0 || r.Swept > 0):
		s.wait = fillBusyTick
	case err != nil:
		s.wait = min(max(s.wait, fillBusyTick)*2, fillMaxBackoff)
	default:
		s.wait = min(max(s.wait, fillBusyTick/2)*2, fillIdleMax)
	}
	return s.wait
}

// Run loops until ctx ends, paced by fillSchedule. It never stops the
// backend.
func (f *EmbeddingFiller) Run(ctx context.Context) {
	var sched fillSchedule
	wait := fillBusyTick
	for {
		select {
		case <-ctx.Done():
			return
		case <-time.After(wait):
		}
		r, err := f.Round(ctx)
		wait = sched.next(r, err)
		if err != nil {
			lg.Warn("search embeddings: " + err.Error())
			continue
		}
		if r.Embedded > 0 || r.Swept > 0 {
			lg.Info(fmt.Sprintf("search embeddings: %d embedded, %d swept", r.Embedded, r.Swept))
		}
	}
}
