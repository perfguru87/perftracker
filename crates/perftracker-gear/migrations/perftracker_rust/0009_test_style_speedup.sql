-- depends: perftracker_rust.0008_test_strict
-- The Python server does not have these fields, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_testmodel" ADD COLUMN "style" jsonb NULL;
ALTER TABLE "perftracker_testmodel" ADD COLUMN "speedup" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" ADD COLUMN "style" text NULL CHECK ((JSON_VALID("style") OR "style" IS NULL));
ALTER TABLE "perftracker_testmodel" ADD COLUMN "speedup" text NULL CHECK ((JSON_VALID("speedup") OR "speedup" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_testmodel" DROP COLUMN "speedup" CASCADE;
ALTER TABLE "perftracker_testmodel" DROP COLUMN "style" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_testmodel" DROP COLUMN "speedup";
ALTER TABLE "perftracker_testmodel" DROP COLUMN "style";
