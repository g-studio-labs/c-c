package http

import (
	"context"
	"os/signal"
	"syscall"

	"github.com/guz-studio/cac/backend/internal/adapters/embedder"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
	"gorm.io/gorm"
)

// startEmbeddingFiller runs the filler only with EMBEDDER_URL set, the table
// in place and SEARCH_SEMANTIC not off; tests that mount the routes leave no
// loop behind.
func startEmbeddingFiller(db *gorm.DB) {
	client := embedder.FromEnv()
	if client == nil || repository.SemanticSearchOff() {
		return
	}
	repo := repository.NewEmbeddingRepository(db)
	if !repo.Ready() {
		lg.Warn("search embeddings: EMBEDDER_URL is set but there is no search_embeddings table (no vector extension?)")
		return
	}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	go func() {
		defer stop()
		service.NewEmbeddingFiller(repo, client).Run(ctx)
	}()
}
