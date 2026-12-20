\set ON_ERROR_STOP on
-- Before running: set SEARCH_SEMANTIC=off or roll back cac-service and embedder
-- to e5-small (384 dims) so the app does not expect halfvec(1024).
BEGIN;
DO $$
DECLARE
  tbl regclass := to_regclass('public.search_embeddings');
  bak regclass := to_regclass('dwit_backup.search_embeddings_20261219');
  col_type text;
BEGIN
  IF tbl IS NOT NULL THEN
    SELECT format_type(a.atttypid, a.atttypmod) INTO col_type
    FROM pg_attribute a
    WHERE a.attrelid = tbl AND a.attname = 'embedding' AND NOT a.attisdropped;

    IF col_type IS DISTINCT FROM 'halfvec(384)' THEN
      EXECUTE 'DROP INDEX IF EXISTS public.idx_search_embeddings_hnsw';
      EXECUTE 'DELETE FROM public.search_embeddings';
      EXECUTE 'ALTER TABLE public.search_embeddings ALTER COLUMN embedding TYPE halfvec(384)';
      IF bak IS NOT NULL THEN
        EXECUTE 'INSERT INTO public.search_embeddings SELECT * FROM dwit_backup.search_embeddings_20261219';
      END IF;
      EXECUTE 'CREATE INDEX IF NOT EXISTS idx_search_embeddings_hnsw ON public.search_embeddings USING hnsw (embedding halfvec_cosine_ops) WITH (m = 16, ef_construction = 64)';
    END IF;
  END IF;
END $$;
COMMIT;
