-- When the cloud last asked Clerk's Backend API for this account's name and email (they are filled when the sign-in token
-- doesn't carry them). NULL = never asked; set once so an account Clerk has nothing for isn't asked again at every list.
ALTER TABLE accounts ADD COLUMN profile_checked_at INTEGER;
