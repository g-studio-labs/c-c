-- Rollback of client accounts (command-and-control-769): one new table. Safe to
-- run twice.
-- Deploy the previous version first. Space assignments made meanwhile are lost.
-- Client accounts stay as accounts with no organization, so they see nothing.
-- The columns added to users, account_links and org_invitations stay: they have
-- defaults and the previous version ignores them.
BEGIN;
DROP TABLE IF EXISTS client_grants;
COMMIT;
