-- Rollback of passkeys (command-and-control-745): two new tables, nothing
-- existing changes shape. Safe to run twice.
-- Deploy the previous version first. Passkeys saved meanwhile are lost;
-- passwords keep working.
BEGIN;
DROP TABLE IF EXISTS passkey_ceremonies;
DROP TABLE IF EXISTS passkeys;
COMMIT;
