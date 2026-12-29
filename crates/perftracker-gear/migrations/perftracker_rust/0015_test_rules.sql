-- depends: perftracker_rust.0014_problem_reason
-- What a suite says about a test in numbers, and if the environment was quiet before it. The Python server does not have these
-- fields, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_testmodel" ADD COLUMN "rules" jsonb NULL;
ALTER TABLE "perftracker_testmodel" ADD COLUMN "noise" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" ADD COLUMN "rules" text NULL CHECK ((JSON_VALID("rules") OR "rules" IS NULL));
ALTER TABLE "perftracker_testmodel" ADD COLUMN "noise" text NULL CHECK ((JSON_VALID("noise") OR "noise" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_testmodel" DROP COLUMN "noise" CASCADE;
ALTER TABLE "perftracker_testmodel" DROP COLUMN "rules" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_testmodel" DROP COLUMN "noise";
ALTER TABLE "perftracker_testmodel" DROP COLUMN "rules";
