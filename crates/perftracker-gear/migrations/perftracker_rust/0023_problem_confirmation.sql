-- depends: perftracker_rust.0023_jobs_autovacuum
-- A problem had three kinds: a bug, an accepted result and a rerun. Now a bug is a problem, and an accepted result is a problem that is
-- ignored. An accepted result that somebody had closed was not for the next jobs any more, and an ignored one is, so it stays closed
--- up
UPDATE "perftracker_problemmodel" SET "status" = 'ignored' WHERE "kind" = 'expected' AND "status" = 'open';
UPDATE "perftracker_problemmodel" SET "kind" = 'problem' WHERE "kind" IN ('bug', 'expected');
--- down
UPDATE "perftracker_problemmodel" SET "kind" = 'bug' WHERE "kind" = 'problem' AND "status" <> 'ignored';
UPDATE "perftracker_problemmodel" SET "kind" = 'expected', "status" = 'open' WHERE "kind" = 'problem' AND "status" = 'ignored';
