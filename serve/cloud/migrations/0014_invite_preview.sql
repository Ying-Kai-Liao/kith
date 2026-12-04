-- An invite's preview, encrypted on the Mac with a key from the invite token (the cloud never has the token). Both are
-- base64 text and NULL for an invite made before previews. Additive only.
ALTER TABLE invites ADD COLUMN preview_nonce TEXT;
ALTER TABLE invites ADD COLUMN preview_ct TEXT;
