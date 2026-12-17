-- A posting row that the scan never finished: no tier, no score, no scan
-- timestamp. The tier rework left seven such rows behind, written by the state
-- import rather than by a scan, so the location data in them never went through
-- the normal pass. Each one names a location the current filters.yaml does map,
-- so a later scan re-adds any posting that is still open, with its tier and
-- score. Delete only the rows that carry nothing else: no brief, no applied
-- record and no cached description.
DELETE FROM postings
 WHERE tier IS NULL
   AND scanned_at IS NULL
   AND score IS NULL
   AND NOT EXISTS (SELECT 1 FROM briefs WHERE briefs.posting_id = postings.id)
   AND NOT EXISTS (SELECT 1 FROM applied WHERE applied.posting_id = postings.id)
   AND NOT EXISTS (SELECT 1 FROM descriptions WHERE descriptions.posting_id = postings.id);
