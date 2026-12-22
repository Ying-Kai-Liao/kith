-- A contact made by code was written with the person who SCANNED the code as its inviter, so the scanner owned the pair
-- (share, pause, remove as owner) and the person who showed the code lost them. The code now makes its owner the inviter;
-- this moves the rows already made. Only made_via scan or link: an invite contact's inviter is right, and a row from before
-- codes (made_via NULL) is an invite.
--
-- An ended row first keeps its ender: endedByView falls back to the inviter for a row with none, and the inviter is about
-- to change. (0016 gave every ended row its ender, so this is a guard.)
UPDATE contacts SET ender_user_id = inviter_user_id
 WHERE live = 0 AND ender_user_id IS NULL AND COALESCE(ended_by, '') != 'accountDeleted' AND made_via IN ('scan', 'link');

-- The inviter becomes the other side of the pair. A LIVE row the old inviter has paused (a revocations row from him to the
-- other, with cuts on his computers) is left as it is: moving the owner would orphan that row and its cuts, and the
-- pause could no longer be resumed by anyone. Such a row stays wrong until it is resumed or removed and re-added.
-- An ended row's revocation rows are keyed on the user, not the inviter, and a re-add deletes them by made_rev bit, so
-- they stay valid either way.
UPDATE contacts SET inviter_user_id = CASE WHEN inviter_user_id = user_lo THEN user_hi ELSE user_lo END
 WHERE made_via IN ('scan', 'link')
   AND NOT (live = 1 AND EXISTS (
     SELECT 1 FROM revocations r
      WHERE r.owner_user_id = contacts.inviter_user_id
        AND r.user_id = CASE WHEN contacts.inviter_user_id = contacts.user_lo THEN contacts.user_hi ELSE contacts.user_lo END));
