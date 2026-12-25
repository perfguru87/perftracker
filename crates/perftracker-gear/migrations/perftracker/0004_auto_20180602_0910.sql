-- depends: perftracker.0003_testmodel_samples
--- up: postgres
ALTER TABLE "perftracker_testmodel" ADD COLUMN "avg_plusmin" double precision NULL;
ALTER TABLE "perftracker_testmodel" ADD COLUMN "max_plusmin" double precision NULL;
ALTER TABLE "perftracker_testmodel" ADD COLUMN "min_plusmin" double precision NULL;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" ADD COLUMN "avg_plusmin" real NULL;
ALTER TABLE "perftracker_testmodel" ADD COLUMN "max_plusmin" real NULL;
ALTER TABLE "perftracker_testmodel" ADD COLUMN "min_plusmin" real NULL;
--- down: irreversible
