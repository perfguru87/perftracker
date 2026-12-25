-- depends: perftracker.0022_regressionmodel_jobs
--- up: postgres
CREATE INDEX "perftracker_jobmodel_regression_tag_c110091f" ON "perftracker_jobmodel" ("regression_tag");
CREATE INDEX "perftracker_jobmodel_regression_tag_c110091f_like" ON "perftracker_jobmodel" ("regression_tag" varchar_pattern_ops);
CREATE INDEX "perftracker_regressionmodel_tag_8da525cc" ON "perftracker_regressionmodel" ("tag");
CREATE INDEX "perftracker_regressionmodel_tag_8da525cc_like" ON "perftracker_regressionmodel" ("tag" varchar_pattern_ops);
--- up: sqlite
CREATE TABLE "new__perftracker_jobmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "cmdline" varchar(1024) NULL, "uuid" char(32) NOT NULL, "suite_name" varchar(128) NOT NULL, "suite_ver" varchar(128) NOT NULL, "author" varchar(128) NULL, "product_name" varchar(128) NULL, "product_ver" varchar(128) NULL, "begin" datetime NULL, "end" datetime NULL, "duration" bigint NOT NULL, "upload" datetime NOT NULL, "links" varchar(1024) NULL, "tests_total" integer NULL, "tests_completed" integer NULL, "tests_failed" integer NULL, "tests_errors" integer NULL, "tests_warnings" integer NULL, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "deleted" bool NOT NULL, "regression_tag" varchar(512) NULL);
INSERT INTO "new__perftracker_jobmodel" ("id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_tag") SELECT "id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_tag" FROM "perftracker_jobmodel";
DROP TABLE "perftracker_jobmodel";
ALTER TABLE "new__perftracker_jobmodel" RENAME TO "perftracker_jobmodel";
CREATE INDEX "perftracker_jobmodel_uuid_95969b2a" ON "perftracker_jobmodel" ("uuid");
CREATE INDEX "perftracker_jobmodel_project_id_ce8e0e11" ON "perftracker_jobmodel" ("project_id");
CREATE INDEX "perftracker_jobmodel_deleted_85097f4e" ON "perftracker_jobmodel" ("deleted");
CREATE INDEX "perftracker_jobmodel_regression_tag_c110091f" ON "perftracker_jobmodel" ("regression_tag");
CREATE TABLE "new__perftracker_regressionmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "deleted" bool NOT NULL, "first_job_id" integer NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "last_job_id" integer NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "jobs" integer NOT NULL, "tag" varchar(512) NOT NULL);
INSERT INTO "new__perftracker_regressionmodel" ("id", "title", "deleted", "first_job_id", "last_job_id", "project_id", "jobs", "tag") SELECT "id", "title", "deleted", "first_job_id", "last_job_id", "project_id", "jobs", "tag" FROM "perftracker_regressionmodel";
DROP TABLE "perftracker_regressionmodel";
ALTER TABLE "new__perftracker_regressionmodel" RENAME TO "perftracker_regressionmodel";
CREATE INDEX "perftracker_regressionmodel_deleted_67856048" ON "perftracker_regressionmodel" ("deleted");
CREATE INDEX "perftracker_regressionmodel_first_job_id_88861adb" ON "perftracker_regressionmodel" ("first_job_id");
CREATE INDEX "perftracker_regressionmodel_last_job_id_203fc73f" ON "perftracker_regressionmodel" ("last_job_id");
CREATE INDEX "perftracker_regressionmodel_project_id_dba9e354" ON "perftracker_regressionmodel" ("project_id");
CREATE INDEX "perftracker_regressionmodel_tag_8da525cc" ON "perftracker_regressionmodel" ("tag");
--- down: irreversible
