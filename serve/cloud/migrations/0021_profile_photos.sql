-- A small copy of each account's own profile photo (src/photo.ts), its metadata removed. Served to a computer only for
-- its owner and active members (routes/host.ts hostPhoto); gone with the account.
CREATE TABLE profile_photos (
  user_id TEXT PRIMARY KEY,
  hash TEXT NOT NULL,
  type TEXT NOT NULL,
  bytes BLOB NOT NULL,
  fetched_at INTEGER NOT NULL
);
CREATE INDEX profile_photos_hash ON profile_photos(hash);
-- Accounts checked before this have no photo row: due again, so theirs arrive without waiting for a change (still a few
-- per request). 0 as in 0020; never-checked ones are due already, and ones Clerk doesn't know (the largest value) stay
-- final.
UPDATE accounts SET profile_checked_at = 0 WHERE status = 'active' AND profile_checked_at < 9007199254740991;
