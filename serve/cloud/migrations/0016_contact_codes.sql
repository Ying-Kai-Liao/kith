-- People: add by code (design 2026-12-06-people-share 2.1). One live code per account until it is reset; a contact grants
-- nothing (rule C0), so a code carries no access.
CREATE TABLE contact_codes (
  user_id    TEXT PRIMARY KEY REFERENCES accounts(user_id),
  code       TEXT NOT NULL UNIQUE,                -- 16 random bytes, base64url (22 chars); a reset replaces it in one UPDATE
  created_at INTEGER NOT NULL
);

-- How a contact was made (invite | scan | link; NULL = an invite, as every row before this) and who ended it (NULL while
-- live; for an account deletion too, which ends it for neither side). inviter_user_id keeps its column and now means
-- "who made it": the adder for a code contact.
ALTER TABLE contacts ADD COLUMN made_via TEXT;
ALTER TABLE contacts ADD COLUMN ender_user_id TEXT;

-- Either side may end a contact now, so the ender is recorded. Before this only the inviter could, and an end by the
-- system (an account deletion) is the one end nobody made.
UPDATE contacts SET ender_user_id = inviter_user_id WHERE live = 0 AND COALESCE(ended_by, '') != 'accountDeleted';

-- made_rev was 0/1: "the remove inserted revocations(inviter, other)". It is now a 2-bit mask: bit 1 = this end inserted
-- revocations(user_lo, user_hi), bit 2 = revocations(user_hi, user_lo), so an undo or a fresh re-add deletes exactly the
-- rows its own end made. The old 1 was the inviter's direction (0010: the inviter is the revoking owner).
UPDATE contacts SET made_rev = CASE WHEN inviter_user_id = user_lo THEN 1 ELSE 2 END WHERE made_rev = 1;

-- A bound invite (a share to a contact) seats one account in one fresh start of the pair: acceptInvite checks both
-- inside its single-use UPDATE.
ALTER TABLE invites ADD COLUMN for_user TEXT;
ALTER TABLE invites ADD COLUMN made_base INTEGER;
