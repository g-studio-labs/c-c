-- Rollback of signed-in devices (command-and-control-743): one new table and one
-- new column, nothing existing changes shape. Safe to run twice.
-- Deploy the previous version first. Sessions closed from «Devices» stay closed:
-- their refresh tokens are already marked revoked in refresh_sessions.
BEGIN;
DROP TABLE IF EXISTS session_families;
ALTER TABLE linked_pcs DROP COLUMN IF EXISTS connected_by;
COMMIT;
