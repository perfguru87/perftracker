-- depends: perftracker.0050_traindatamodel
--- up
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "testcases_total" integer NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "testcases_errors" integer NULL;
--- down: postgres
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "testcases_errors" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "testcases_total" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "testcases_errors";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "testcases_total";
