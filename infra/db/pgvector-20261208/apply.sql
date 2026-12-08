\set ON_ERROR_STOP on
BEGIN;
CREATE SCHEMA IF NOT EXISTS ops_backup;
CREATE TABLE IF NOT EXISTS ops_backup.pg_extension_20261208 AS
  SELECT extname, extversion, now() AS taken_at FROM pg_extension;
CREATE EXTENSION IF NOT EXISTS vector;
COMMIT;
