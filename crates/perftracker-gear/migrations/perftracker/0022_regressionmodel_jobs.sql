-- depends: perftracker.0021_auto_20180701_2118
--- up: postgres
ALTER TABLE "perftracker_regressionmodel" ADD COLUMN "jobs" integer DEFAULT 0 NOT NULL;
ALTER TABLE "perftracker_regressionmodel" ALTER COLUMN "jobs" DROP DEFAULT;
--- up: sqlite
CREATE TABLE "new__perftracker_regressionmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "tag" varchar(512) NOT NULL, "deleted" bool NOT NULL, "first_job_id" integer NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "last_job_id" integer NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "jobs" integer NOT NULL);
INSERT INTO "new__perftracker_regressionmodel" ("id", "title", "tag", "deleted", "first_job_id", "last_job_id", "project_id", "jobs") SELECT "id", "title", "tag", "deleted", "first_job_id", "last_job_id", "project_id", 0 FROM "perftracker_regressionmodel";
DROP TABLE "perftracker_regressionmodel";
ALTER TABLE "new__perftracker_regressionmodel" RENAME TO "perftracker_regressionmodel";
CREATE INDEX "perftracker_regressionmodel_deleted_67856048" ON "perftracker_regressionmodel" ("deleted");
CREATE INDEX "perftracker_regressionmodel_first_job_id_88861adb" ON "perftracker_regressionmodel" ("first_job_id");
CREATE INDEX "perftracker_regressionmodel_last_job_id_203fc73f" ON "perftracker_regressionmodel" ("last_job_id");
CREATE INDEX "perftracker_regressionmodel_project_id_dba9e354" ON "perftracker_regressionmodel" ("project_id");
--- down: irreversible
