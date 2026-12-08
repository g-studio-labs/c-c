\set ON_ERROR_STOP on
SELECT 'ext', extversion FROM pg_extension WHERE extname='vector';
SELECT 'backup_rows', count(*) FROM ops_backup.pg_extension_20261208;
BEGIN;
SET LOCAL ROLE cac_user;
SELECT 'cosine', '[1,0,0]'::halfvec(3) <=> '[0,1,0]'::halfvec(3);
CREATE TEMP TABLE t_vec_check(v halfvec(3));
CREATE INDEX ON t_vec_check USING hnsw (v halfvec_cosine_ops);
SELECT 'hnsw_as_app_user', 'ok';
ROLLBACK;
