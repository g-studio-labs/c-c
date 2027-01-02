-- Rollback of signed-in devices (command-and-control-743): one new table and two
-- new columns, nothing existing changes shape. Safe to run twice.
-- Deploy the previous version first. Sessions closed from «Devices» stay closed:
-- their refresh tokens are already marked revoked in refresh_sessions,
-- and the push subscriptions removed by closing do not come back.
BEGIN;
DROP TABLE IF EXISTS session_families;
ALTER TABLE linked_pcs DROP COLUMN IF EXISTS connected_by;
ALTER TABLE push_subscriptions DROP COLUMN IF EXISTS session_id;
COMMIT;
