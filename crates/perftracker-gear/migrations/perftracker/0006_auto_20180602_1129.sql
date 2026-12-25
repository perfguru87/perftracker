-- depends: perftracker.0005_auto_20180602_1126
--- up: postgres
ALTER TABLE "perftracker_comparisonmodel" ALTER COLUMN "deleted" SET DEFAULT false;
UPDATE "perftracker_comparisonmodel" SET "deleted" = false WHERE "deleted" IS NULL; SET CONSTRAINTS ALL IMMEDIATE;
ALTER TABLE "perftracker_comparisonmodel" ALTER COLUMN "deleted" SET NOT NULL;
ALTER TABLE "perftracker_comparisonmodel" ALTER COLUMN "deleted" DROP DEFAULT;
ALTER TABLE "perftracker_jobmodel" ALTER COLUMN "deleted" SET DEFAULT false;
UPDATE "perftracker_jobmodel" SET "deleted" = false WHERE "deleted" IS NULL; SET CONSTRAINTS ALL IMMEDIATE;
ALTER TABLE "perftracker_jobmodel" ALTER COLUMN "deleted" SET NOT NULL;
ALTER TABLE "perftracker_jobmodel" ALTER COLUMN "deleted" DROP DEFAULT;
--- up: sqlite
CREATE TABLE "new__perftracker_comparisonmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "author" varchar(128) NULL, "updated" datetime NOT NULL, "is_public" bool NOT NULL, "charts_type" integer NOT NULL, "tables_type" integer NOT NULL, "tests_type" integer NOT NULL, "values_type" integer NOT NULL, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "deleted" bool NOT NULL);
INSERT INTO "new__perftracker_comparisonmodel" ("id", "title", "author", "updated", "is_public", "charts_type", "tables_type", "tests_type", "values_type", "project_id", "deleted") SELECT "id", "title", "author", "updated", "is_public", "charts_type", "tables_type", "tests_type", "values_type", "project_id", coalesce("deleted", 0) FROM "perftracker_comparisonmodel";
DROP TABLE "perftracker_comparisonmodel";
ALTER TABLE "new__perftracker_comparisonmodel" RENAME TO "perftracker_comparisonmodel";
CREATE INDEX "perftracker_comparisonmodel_project_id_4d6a8eb3" ON "perftracker_comparisonmodel" ("project_id");
CREATE INDEX "perftracker_comparisonmodel_deleted_282d551b" ON "perftracker_comparisonmodel" ("deleted");
CREATE TABLE "new__perftracker_jobmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "cmdline" varchar(1024) NULL, "uuid" char(32) NOT NULL, "suite_name" varchar(128) NOT NULL, "suite_ver" varchar(128) NOT NULL, "author" varchar(128) NULL, "product_name" varchar(128) NULL, "product_ver" varchar(128) NULL, "begin" datetime NULL, "end" datetime NULL, "duration" bigint NOT NULL, "upload" datetime NOT NULL, "links" varchar(1024) NULL, "tests_total" integer NULL, "tests_completed" integer NULL, "tests_failed" integer NULL, "tests_errors" integer NULL, "tests_warnings" integer NULL, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "deleted" bool NOT NULL);
INSERT INTO "new__perftracker_jobmodel" ("id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", "deleted") SELECT "id", "title", "cmdline", "uuid", "suite_name", "suite_ver", "author", "product_name", "product_ver", "begin", "end", "duration", "upload", "links", "tests_total", "tests_completed", "tests_failed", "tests_errors", "tests_warnings", "project_id", coalesce("deleted", 0) FROM "perftracker_jobmodel";
DROP TABLE "perftracker_jobmodel";
ALTER TABLE "new__perftracker_jobmodel" RENAME TO "perftracker_jobmodel";
CREATE INDEX "perftracker_jobmodel_uuid_95969b2a" ON "perftracker_jobmodel" ("uuid");
CREATE INDEX "perftracker_jobmodel_project_id_ce8e0e11" ON "perftracker_jobmodel" ("project_id");
CREATE INDEX "perftracker_jobmodel_deleted_85097f4e" ON "perftracker_jobmodel" ("deleted");
--- down: irreversible
