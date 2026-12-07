-- When a contact's base last moved (a fresh start), in ms. A lift or a resume restores only cuts stamped at or after it:
-- anything cut in an older start stays cut, so the other side's next share is not refused as "already a member".
-- Rows from before never moved base in a way the cloud recorded: 0 means "every stamp counts", as today.
ALTER TABLE contacts ADD COLUMN base_at INTEGER NOT NULL DEFAULT 0;
