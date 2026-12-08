-- Whether a `lost` row was offered as a restore candidate by a daemon that
-- answered a `list_restore_candidates` request: a later start removes such a
-- row, so a candidate is offered for one start of the daemon and not for good.
ALTER TABLE windows ADD COLUMN offered INTEGER NOT NULL DEFAULT 0 CHECK (offered IN (0, 1));
