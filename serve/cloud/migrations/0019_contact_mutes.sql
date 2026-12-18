-- A person chat one account has turned notifications off for (POST v1/contacts/{contactId}/mute). A row is the mute;
-- no row (every contact before this) is unmuted. Per account, not per device: it stops the account's pushes on every
-- phone. It sits on the contact row, so it survives Remove and re-add, and it is only ever read for its own account.
CREATE TABLE contact_mutes (
  contact_id TEXT NOT NULL REFERENCES contacts(contact_id),
  user_id    TEXT NOT NULL REFERENCES accounts(user_id),
  muted_at   INTEGER NOT NULL,
  PRIMARY KEY (contact_id, user_id)
);
