-- depends: perftracker_rust.0005_job_pause
-- The Python server does not have these fields, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_testmodel" ADD COLUMN "expected" varchar(64) NOT NULL DEFAULT '';
ALTER TABLE "perftracker_testmodel" ADD COLUMN "threshold" double precision NULL;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" ADD COLUMN "expected" varchar(64) NOT NULL DEFAULT '';
ALTER TABLE "perftracker_testmodel" ADD COLUMN "threshold" real NULL;
--- down: postgres
ALTER TABLE "perftracker_testmodel" DROP COLUMN "threshold" CASCADE;
ALTER TABLE "perftracker_testmodel" DROP COLUMN "expected" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_testmodel" DROP COLUMN "threshold";
ALTER TABLE "perftracker_testmodel" DROP COLUMN "expected";
