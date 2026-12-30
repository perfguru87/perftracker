-- depends: perftracker_rust.0016_job_profiles
-- The version of perftracker-lib, and what the suite is: its description, its options, and all profiles that it has. The Python
-- server does not have them, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "lib_ver" varchar(64) NOT NULL DEFAULT '';
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "suite_info" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "lib_ver" varchar(64) NOT NULL DEFAULT '';
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "suite_info" text NULL CHECK ((JSON_VALID("suite_info") OR "suite_info" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "suite_info" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "lib_ver" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "suite_info";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "lib_ver";
