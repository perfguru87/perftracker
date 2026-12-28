-- depends: perftracker_rust.0011_test_tolerance
-- The Python server does not have this field, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_testmodel" ADD COLUMN "expectations" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" ADD COLUMN "expectations" text NULL CHECK ((JSON_VALID("expectations") OR "expectations" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_testmodel" DROP COLUMN "expectations" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_testmodel" DROP COLUMN "expectations";
