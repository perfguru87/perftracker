-- depends: perftracker.0028_auto_20180910_1356
--- up: postgres
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "regression_linked_id" integer NULL CONSTRAINT "perftracker_jobmodel_regression_linked_id_3d53d4f7_fk_perftrack" REFERENCES "perftracker_regressionmodel"("id") DEFERRABLE INITIALLY DEFERRED; SET CONSTRAINTS "perftracker_jobmodel_regression_linked_id_3d53d4f7_fk_perftrack" IMMEDIATE;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "regression_original_id" integer NULL CONSTRAINT "perftracker_jobmodel_regression_original__69508056_fk_perftrack" REFERENCES "perftracker_regressionmodel"("id") DEFERRABLE INITIALLY DEFERRED; SET CONSTRAINTS "perftracker_jobmodel_regression_original__69508056_fk_perftrack" IMMEDIATE;
CREATE INDEX "perftracker_jobmodel_regression_linked_id_3d53d4f7" ON "perftracker_jobmodel" ("regression_linked_id");
CREATE INDEX "perftracker_jobmodel_regression_original_id_69508056" ON "perftracker_jobmodel" ("regression_original_id");
--- up: sqlite
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "regression_linked_id" integer NULL REFERENCES "perftracker_regressionmodel" ("id") DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "regression_original_id" integer NULL REFERENCES "perftracker_regressionmodel" ("id") DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX "perftracker_jobmodel_regression_linked_id_3d53d4f7" ON "perftracker_jobmodel" ("regression_linked_id");
CREATE INDEX "perftracker_jobmodel_regression_original_id_69508056" ON "perftracker_jobmodel" ("regression_original_id");
--- down: postgres
SET CONSTRAINTS "perftracker_jobmodel_regression_original__69508056_fk_perftrack" IMMEDIATE; ALTER TABLE "perftracker_jobmodel" DROP CONSTRAINT "perftracker_jobmodel_regression_original__69508056_fk_perftrack";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "regression_original_id" CASCADE;
SET CONSTRAINTS "perftracker_jobmodel_regression_linked_id_3d53d4f7_fk_perftrack" IMMEDIATE; ALTER TABLE "perftracker_jobmodel" DROP CONSTRAINT "perftracker_jobmodel_regression_linked_id_3d53d4f7_fk_perftrack";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "regression_linked_id" CASCADE;
--- down: sqlite
CREATE TABLE "new__perftracker_jobmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "cmdline" varchar(1024) NULL, "uuid" char(32) NOT NULL, "suite_name" varchar(128) NOT NULL, "suite_ver" varchar(128) NOT NULL, "author" varchar(128) NULL, "product_name" varchar(128) NULL, "product_ver" varchar(128) NULL, "begin" datetime NULL, "end" datetime NULL, "duration" bigint NOT NULL, "upload" datetime NOT NULL, "links" varchar(1024) NULL, "tests_total" integer NULL, "tests_completed" integer NULL, "tests_failed" integer NULL, "tests_errors" integer NULL, "tests_warnings" integer NULL, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "deleted" bool NOT NULL, "regression_tag" varchar(512) NULL, "regression_linked_id" integer NULL REFERENCES "perftracker_regressionmodel" ("id") DEFERRABLE INITIALLY DEFERRED);
INSERT INTO "new__perftracker_jobmodel" ("id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_tag", "regression_linked_id") SELECT "id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_tag", "regression_linked_id" FROM "perftracker_jobmodel";
DROP TABLE "perftracker_jobmodel";
ALTER TABLE "new__perftracker_jobmodel" RENAME TO "perftracker_jobmodel";
CREATE INDEX "perftracker_jobmodel_uuid_95969b2a" ON "perftracker_jobmodel" ("uuid");
CREATE INDEX "perftracker_jobmodel_project_id_ce8e0e11" ON "perftracker_jobmodel" ("project_id");
CREATE INDEX "perftracker_jobmodel_deleted_85097f4e" ON "perftracker_jobmodel" ("deleted");
CREATE INDEX "perftracker_jobmodel_regression_tag_c110091f" ON "perftracker_jobmodel" ("regression_tag");
CREATE INDEX "perftracker_jobmodel_regression_linked_id_3d53d4f7" ON "perftracker_jobmodel" ("regression_linked_id");
CREATE TABLE "new__perftracker_jobmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "cmdline" varchar(1024) NULL, "uuid" char(32) NOT NULL, "suite_name" varchar(128) NOT NULL, "suite_ver" varchar(128) NOT NULL, "author" varchar(128) NULL, "product_name" varchar(128) NULL, "product_ver" varchar(128) NULL, "begin" datetime NULL, "end" datetime NULL, "duration" bigint NOT NULL, "upload" datetime NOT NULL, "links" varchar(1024) NULL, "tests_total" integer NULL, "tests_completed" integer NULL, "tests_failed" integer NULL, "tests_errors" integer NULL, "tests_warnings" integer NULL, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "deleted" bool NOT NULL, "regression_tag" varchar(512) NULL);
INSERT INTO "new__perftracker_jobmodel" ("id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_tag") SELECT "id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_tag" FROM "perftracker_jobmodel";
DROP TABLE "perftracker_jobmodel";
ALTER TABLE "new__perftracker_jobmodel" RENAME TO "perftracker_jobmodel";
CREATE INDEX "perftracker_jobmodel_uuid_95969b2a" ON "perftracker_jobmodel" ("uuid");
CREATE INDEX "perftracker_jobmodel_project_id_ce8e0e11" ON "perftracker_jobmodel" ("project_id");
CREATE INDEX "perftracker_jobmodel_deleted_85097f4e" ON "perftracker_jobmodel" ("deleted");
CREATE INDEX "perftracker_jobmodel_regression_tag_c110091f" ON "perftracker_jobmodel" ("regression_tag");
