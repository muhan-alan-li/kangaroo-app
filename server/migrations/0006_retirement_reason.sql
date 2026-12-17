-- NULL on an already-retired row means the reason predates this migration.
ALTER TABLE postings ADD COLUMN retirement_reason TEXT;
