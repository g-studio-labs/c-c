\set ON_ERROR_STOP on
BEGIN;
CREATE SCHEMA IF NOT EXISTS dwit_backup;
DO $$
DECLARE
  tbl regclass := to_regclass('public.search_embeddings');
  col_type text;
BEGIN
  IF tbl IS NOT NULL THEN
    SELECT format_type(a.atttypid, a.atttypmod) INTO col_type
    FROM pg_attribute a
    WHERE a.attrelid = tbl AND a.attname = 'embedding' AND NOT a.attisdropped;

    IF col_type IS DISTINCT FROM 'halfvec(1024)' THEN
      EXECUTE 'CREATE TABLE IF NOT EXISTS dwit_backup.search_embeddings_20261219 AS SELECT * FROM public.search_embeddings';
      EXECUTE 'DROP INDEX IF EXISTS public.idx_search_embeddings_hnsw';
      EXECUTE 'DELETE FROM public.search_embeddings';
      EXECUTE 'ALTER TABLE public.search_embeddings ALTER COLUMN embedding TYPE halfvec(1024)';
      EXECUTE 'CREATE INDEX IF NOT EXISTS idx_search_embeddings_hnsw ON public.search_embeddings USING hnsw (embedding halfvec_cosine_ops) WITH (m = 16, ef_construction = 64)';
    END IF;
  END IF;
END $$;
COMMIT;
