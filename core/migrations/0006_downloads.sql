-- Download jobs (DECISION #31, B6.1): the 0001 downloads table gains
-- the failure reason and an update stamp. Job state lives in `status`
-- (queued/running/done/failed/cancelled).

ALTER TABLE downloads ADD COLUMN error_message TEXT;
ALTER TABLE downloads ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;
