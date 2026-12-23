-- Undoes the schema of provisioning packages. Run it only after rolling the
-- backend back: the previous binary ignores these tables and columns, so
-- nothing needs it to work.
BEGIN;
DROP TABLE IF EXISTS provisioning_package_versions;
DROP TABLE IF EXISTS provisioning_packages;
ALTER TABLE server_config_versions DROP COLUMN IF EXISTS package_id, DROP COLUMN IF EXISTS package_seq, DROP COLUMN IF EXISTS package_hash;
ALTER TABLE provisioning_runs DROP COLUMN IF EXISTS package_id, DROP COLUMN IF EXISTS package_seq, DROP COLUMN IF EXISTS package_hash;
ALTER TABLE provisioning_requests DROP COLUMN IF EXISTS package_id, DROP COLUMN IF EXISTS package_seq, DROP COLUMN IF EXISTS package_hash, DROP COLUMN IF EXISTS package_from_agent;
COMMIT;
