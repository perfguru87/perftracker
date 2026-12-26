-- depends: perftracker_rust.0007_job_volume
-- The Python server does not have this field, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_testmodel" ADD COLUMN "strict" boolean NOT NULL DEFAULT false;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" ADD COLUMN "strict" bool NOT NULL DEFAULT 0;
--- down: postgres
ALTER TABLE "perftracker_testmodel" DROP COLUMN "strict" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_testmodel" DROP COLUMN "strict";
