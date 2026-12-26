-- depends: perftracker_rust.0003_job_env_profile perftracker.0072_run_lock
-- The Python server does not have these fields, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "can_stop" boolean NOT NULL DEFAULT false;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "stop_request" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "can_stop" bool NOT NULL DEFAULT 0;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "stop_request" text NULL CHECK ((JSON_VALID("stop_request") OR "stop_request" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "stop_request" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "can_stop" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "stop_request";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "can_stop";
