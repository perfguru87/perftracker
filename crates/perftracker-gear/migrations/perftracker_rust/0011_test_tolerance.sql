-- depends: perftracker_rust.0010_chart_settings
-- The Python server does not have this field, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_testmodel" ADD COLUMN "tolerance" double precision NULL;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" ADD COLUMN "tolerance" real NULL;
--- down: postgres
ALTER TABLE "perftracker_testmodel" DROP COLUMN "tolerance" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_testmodel" DROP COLUMN "tolerance";
