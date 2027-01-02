-- Undoes the schema of provisioning packages. Run it only after rolling the
-- backend back: the previous binary ignores these tables and columns, so
-- nothing needs it to work.
--
-- The packages are copied first, to `<table>_backup_<time>`; drop those by
-- hand once they are not wanted. The package each config, run and request
-- pointed to is not kept.
BEGIN;
DO $$
DECLARE
  t text;
BEGIN
  FOREACH t IN ARRAY ARRAY['provisioning_packages', 'provisioning_package_versions'] LOOP
    IF to_regclass(t) IS NOT NULL THEN
      EXECUTE format('CREATE TABLE %I AS TABLE %I', t || '_backup_' || to_char(clock_timestamp(), 'YYYYMMDDHH24MISSMS'), t);
    END IF;
  END LOOP;
END $$;
DROP TABLE IF EXISTS provisioning_package_versions;
DROP TABLE IF EXISTS provisioning_packages;
ALTER TABLE server_config_versions DROP COLUMN IF EXISTS package_id, DROP COLUMN IF EXISTS package_seq, DROP COLUMN IF EXISTS package_hash;
ALTER TABLE provisioning_runs DROP COLUMN IF EXISTS package_id, DROP COLUMN IF EXISTS package_seq, DROP COLUMN IF EXISTS package_hash;
ALTER TABLE provisioning_requests DROP COLUMN IF EXISTS package_id, DROP COLUMN IF EXISTS package_seq, DROP COLUMN IF EXISTS package_hash, DROP COLUMN IF EXISTS package_from_agent;
COMMIT;
