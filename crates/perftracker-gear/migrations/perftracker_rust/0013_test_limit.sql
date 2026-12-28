-- depends: perftracker_rust.0012_test_expectations
-- The Python server does not have this field, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_testmodel" ADD COLUMN "score_limit" double precision NULL;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" ADD COLUMN "score_limit" real NULL;
--- down: postgres
ALTER TABLE "perftracker_testmodel" DROP COLUMN "score_limit" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_testmodel" DROP COLUMN "score_limit";
