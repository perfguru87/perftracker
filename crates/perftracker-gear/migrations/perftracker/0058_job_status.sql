-- depends: perftracker.0057_hw_node_registration
--- up: postgres
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "eta" double precision NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "heartbeat" timestamp with time zone NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "heartbeat_session" uuid NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "progress_done" double precision NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "progress_total" double precision NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "status" varchar(16) DEFAULT '' NOT NULL;
ALTER TABLE "perftracker_jobmodel" ALTER COLUMN "status" DROP DEFAULT;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "status_msg" varchar(256) DEFAULT '' NOT NULL;
ALTER TABLE "perftracker_jobmodel" ALTER COLUMN "status_msg" DROP DEFAULT;
--- up: sqlite
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "eta" real NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "heartbeat" datetime NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "heartbeat_session" char(32) NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "progress_done" real NULL;
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "progress_total" real NULL;
CREATE TABLE "new__perftracker_jobmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "cmdline" varchar(1024) NULL, "uuid" char(32) NOT NULL, "suite_name" varchar(128) NOT NULL, "suite_ver" varchar(128) NOT NULL, "author" varchar(128) NULL, "product_name" varchar(128) NULL, "product_ver" varchar(128) NULL, "begin" datetime NULL, "end" datetime NULL, "duration" bigint NOT NULL, "upload" datetime NOT NULL, "links" varchar(1024) NULL, "tests_total" integer NOT NULL, "tests_completed" integer NOT NULL, "tests_failed" integer NOT NULL, "tests_errors" integer NOT NULL, "tests_warnings" integer NOT NULL, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "deleted" bool NOT NULL, "regression_linked_id" integer NULL REFERENCES "perftracker_regressionmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "regression_original_id" integer NULL REFERENCES "perftracker_regressionmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "testcases_total" integer NOT NULL, "testcases_errors" integer NOT NULL, "eta" real NULL, "heartbeat" datetime NULL, "heartbeat_session" char(32) NULL, "progress_done" real NULL, "progress_total" real NULL, "status" varchar(16) NOT NULL);
INSERT INTO "new__perftracker_jobmodel" ("id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_linked_id", "regression_original_id", "testcases_total", "testcases_errors", "eta", "heartbeat", "heartbeat_session", "progress_done", "progress_total", "status") SELECT "id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_linked_id", "regression_original_id", "testcases_total", "testcases_errors", "eta", "heartbeat", "heartbeat_session", "progress_done", "progress_total", '' FROM "perftracker_jobmodel";
DROP TABLE "perftracker_jobmodel";
ALTER TABLE "new__perftracker_jobmodel" RENAME TO "perftracker_jobmodel";
CREATE INDEX "perftracker_jobmodel_uuid_95969b2a" ON "perftracker_jobmodel" ("uuid");
CREATE INDEX "perftracker_jobmodel_project_id_ce8e0e11" ON "perftracker_jobmodel" ("project_id");
CREATE INDEX "perftracker_jobmodel_deleted_85097f4e" ON "perftracker_jobmodel" ("deleted");
CREATE INDEX "perftracker_jobmodel_regression_linked_id_3d53d4f7" ON "perftracker_jobmodel" ("regression_linked_id");
CREATE INDEX "perftracker_jobmodel_regression_original_id_69508056" ON "perftracker_jobmodel" ("regression_original_id");
CREATE TABLE "new__perftracker_jobmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "cmdline" varchar(1024) NULL, "uuid" char(32) NOT NULL, "suite_name" varchar(128) NOT NULL, "suite_ver" varchar(128) NOT NULL, "author" varchar(128) NULL, "product_name" varchar(128) NULL, "product_ver" varchar(128) NULL, "begin" datetime NULL, "end" datetime NULL, "duration" bigint NOT NULL, "upload" datetime NOT NULL, "links" varchar(1024) NULL, "tests_total" integer NOT NULL, "tests_completed" integer NOT NULL, "tests_failed" integer NOT NULL, "tests_errors" integer NOT NULL, "tests_warnings" integer NOT NULL, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "deleted" bool NOT NULL, "regression_linked_id" integer NULL REFERENCES "perftracker_regressionmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "regression_original_id" integer NULL REFERENCES "perftracker_regressionmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "testcases_total" integer NOT NULL, "testcases_errors" integer NOT NULL, "eta" real NULL, "heartbeat" datetime NULL, "heartbeat_session" char(32) NULL, "progress_done" real NULL, "progress_total" real NULL, "status" varchar(16) NOT NULL, "status_msg" varchar(256) NOT NULL);
INSERT INTO "new__perftracker_jobmodel" ("id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_linked_id", "regression_original_id", "testcases_total", "testcases_errors", "eta", "heartbeat", "heartbeat_session", "progress_done", "progress_total", "status", "status_msg") SELECT "id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted", "regression_linked_id", "regression_original_id", "testcases_total", "testcases_errors", "eta", "heartbeat", "heartbeat_session", "progress_done", "progress_total", "status", '' FROM "perftracker_jobmodel";
DROP TABLE "perftracker_jobmodel";
ALTER TABLE "new__perftracker_jobmodel" RENAME TO "perftracker_jobmodel";
CREATE INDEX "perftracker_jobmodel_uuid_95969b2a" ON "perftracker_jobmodel" ("uuid");
CREATE INDEX "perftracker_jobmodel_project_id_ce8e0e11" ON "perftracker_jobmodel" ("project_id");
CREATE INDEX "perftracker_jobmodel_deleted_85097f4e" ON "perftracker_jobmodel" ("deleted");
CREATE INDEX "perftracker_jobmodel_regression_linked_id_3d53d4f7" ON "perftracker_jobmodel" ("regression_linked_id");
CREATE INDEX "perftracker_jobmodel_regression_original_id_69508056" ON "perftracker_jobmodel" ("regression_original_id");
--- down: postgres
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "status_msg" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "status" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "progress_total" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "progress_done" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "heartbeat_session" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "heartbeat" CASCADE;
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "eta" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "status_msg";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "status";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "progress_total";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "progress_done";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "heartbeat_session";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "heartbeat";
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "eta";
