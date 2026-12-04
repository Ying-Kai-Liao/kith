-- sha256("kith-invite-addr|" + the address an invite was sent to), hex. The Mac never tells the cloud the address itself.
-- NULL for an invite made without one. The index serves "the open invite for this address" (claim by address). Additive only.
ALTER TABLE invites ADD COLUMN addr_hash TEXT;
CREATE INDEX invites_addr_hash ON invites(addr_hash, computer_id) WHERE addr_hash IS NOT NULL;
