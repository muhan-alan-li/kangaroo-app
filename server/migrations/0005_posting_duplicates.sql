ALTER TABLE postings ADD COLUMN posting_match_key TEXT;
ALTER TABLE postings ADD COLUMN duplicate_of TEXT REFERENCES postings(id) ON DELETE SET NULL;
ALTER TABLE postings ADD COLUMN normalized_location_json TEXT;
