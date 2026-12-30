-- Names stay current (src/profile.ts). profile_claimed_at: a read from Clerk is in flight (a lease, so two requests
-- don't both ask). profile_gen: bumped when Clerk says the user changed, so a read that began before can't write.
ALTER TABLE accounts ADD COLUMN profile_claimed_at INTEGER;
ALTER TABLE accounts ADD COLUMN profile_gen INTEGER NOT NULL DEFAULT 0;
-- Accounts an older cloud checked once and left nameless are due again (0, not NULL: they have been checked).
UPDATE accounts SET profile_checked_at = 0 WHERE name IS NULL AND status = 'active';
