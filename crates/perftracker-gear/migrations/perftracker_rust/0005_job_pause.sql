-- depends: perftracker_rust.0004_job_stop
-- The Python server does not have these fields, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "can_pause" boolean NOT NULL DEFAULT false;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "pause_request" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "can_pause" bool NOT NULL DEFAULT 0;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "pause_request" text NULL CHECK ((JSON_VALID("pause_request") OR "pause_request" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "pause_request" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "can_pause" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "pause_request";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "can_pause";
