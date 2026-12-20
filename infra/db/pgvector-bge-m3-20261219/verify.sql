\set ON_ERROR_STOP on
SELECT 'embedding_type', format_type(a.atttypid, a.atttypmod)
FROM pg_attribute a
WHERE a.attrelid = 'public.search_embeddings'::regclass AND a.attname = 'embedding' AND NOT a.attisdropped;

SELECT 'hnsw_index', indexdef
FROM pg_indexes
WHERE schemaname = 'public' AND tablename = 'search_embeddings' AND indexname = 'idx_search_embeddings_hnsw';

SELECT 'backup_rows', count(*) FROM dwit_backup.search_embeddings_20261219;

BEGIN;
SET LOCAL ROLE cac_user;
SELECT 'cosine_1024',
  ('[' || repeat('1,', 1023) || '1]')::halfvec(1024) <=> ('[' || repeat('1,', 1023) || '0]')::halfvec(1024);
CREATE TEMP TABLE t_vec_1024_check(v halfvec(1024));
CREATE INDEX ON t_vec_1024_check USING hnsw (v halfvec_cosine_ops);
SELECT 'hnsw_1024_as_app_user', 'ok';
ROLLBACK;
