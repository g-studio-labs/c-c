\set ON_ERROR_STOP on
-- Antes: SEARCH_SEMANTIC=off en cac-service (o imagen anterior) para que no recree la tabla.
BEGIN;
DROP TABLE IF EXISTS search_embeddings;
DROP EXTENSION IF EXISTS vector;
COMMIT;
