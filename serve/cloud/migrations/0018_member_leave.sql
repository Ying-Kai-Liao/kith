-- A member leaving one computer's owner (POST v1/computers/{id}/leave). left_at marks a membership its person ended
-- themselves: an owner's undo or resume (which restore by revoked_at stamp) skip a row with left_at. left_acked_at is
-- when that computer's Mac confirmed it has forgotten the person; until then host state lists it. left_op is the token
-- of the leave call that won, so every later statement of its batch can tell it ran (the endContact pattern).
ALTER TABLE memberships ADD COLUMN left_at INTEGER;
ALTER TABLE memberships ADD COLUMN left_acked_at INTEGER;
ALTER TABLE memberships ADD COLUMN left_op TEXT;
