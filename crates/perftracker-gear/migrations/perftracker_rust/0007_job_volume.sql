-- depends: perftracker_rust.0006_test_expected
-- The Python server does not have this field, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "volume" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "volume" text NULL CHECK ((JSON_VALID("volume") OR "volume" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "volume" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "volume";
