-- Ingestion resolves each posting's raw location string into city, region,
-- country, coordinates and a remote flag. The filter reads these fields instead
-- of re-parsing the raw text. A row scanned before this migration keeps NULLs
-- and falls back to the old name matching until a later scan refreshes it.
ALTER TABLE postings ADD COLUMN norm_city TEXT;
ALTER TABLE postings ADD COLUMN norm_region TEXT;
ALTER TABLE postings ADD COLUMN norm_country TEXT;
ALTER TABLE postings ADD COLUMN norm_lat REAL;
ALTER TABLE postings ADD COLUMN norm_lon REAL;
ALTER TABLE postings ADD COLUMN norm_remote INTEGER NOT NULL DEFAULT 0;
ALTER TABLE postings ADD COLUMN norm_confidence TEXT NOT NULL DEFAULT 'unknown';
