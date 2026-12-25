-- depends: perftracker.0061_project_sequence
--- up: postgres
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "current_test" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "current_test" text NULL CHECK ((JSON_VALID("current_test") OR "current_test" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "current_test" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "current_test";
