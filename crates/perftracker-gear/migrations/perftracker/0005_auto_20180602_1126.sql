-- depends: perftracker.0004_auto_20180602_0910
--- up: postgres
ALTER TABLE "perftracker_comparisonmodel" ADD COLUMN "deleted" boolean NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "deleted" boolean NULL;
CREATE INDEX "perftracker_comparisonmodel_deleted_282d551b" ON "perftracker_comparisonmodel" ("deleted");
CREATE INDEX "perftracker_jobmodel_deleted_85097f4e" ON "perftracker_jobmodel" ("deleted");
--- up: sqlite
ALTER TABLE "perftracker_comparisonmodel" ADD COLUMN "deleted" bool NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "deleted" bool NULL;
CREATE INDEX "perftracker_comparisonmodel_deleted_282d551b" ON "perftracker_comparisonmodel" ("deleted");
CREATE INDEX "perftracker_jobmodel_deleted_85097f4e" ON "perftracker_jobmodel" ("deleted");
--- down: irreversible
