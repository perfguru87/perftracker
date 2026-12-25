-- depends: perftracker.0039_auto_20181002_0128
--- up: postgres
ALTER TABLE "perftracker_comparisonmodel" ADD COLUMN "job_ids" text DEFAULT '' NOT NULL;
ALTER TABLE "perftracker_comparisonmodel" ALTER COLUMN "job_ids" DROP DEFAULT;
--- up: sqlite
CREATE TABLE "new__perftracker_comparisonmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(512) NOT NULL, "author" varchar(128) NULL, "updated" datetime NOT NULL, "is_public" bool NOT NULL, "charts_type" integer NOT NULL, "tables_type" integer NOT NULL, "tests_type" integer NOT NULL, "values_type" integer NOT NULL, "project_id" integer NOT NULL REFERENCES "perftracker_projectmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "deleted" bool NOT NULL, "job_ids" text NOT NULL);
INSERT INTO "new__perftracker_comparisonmodel" ("id", "title", "author", "updated", "is_public", "charts_type", "tables_type", "tests_type", "values_type", "project_id", "deleted", "job_ids") SELECT "id", "title", "author", "updated", "is_public", "charts_type", "tables_type", "tests_type", "values_type", "project_id", "deleted", '' FROM "perftracker_comparisonmodel";
DROP TABLE "perftracker_comparisonmodel";
ALTER TABLE "new__perftracker_comparisonmodel" RENAME TO "perftracker_comparisonmodel";
CREATE INDEX "perftracker_comparisonmodel_project_id_4d6a8eb3" ON "perftracker_comparisonmodel" ("project_id");
CREATE INDEX "perftracker_comparisonmodel_deleted_282d551b" ON "perftracker_comparisonmodel" ("deleted");
--- down: postgres
ALTER TABLE "perftracker_comparisonmodel" DROP COLUMN "job_ids" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_comparisonmodel" DROP COLUMN "job_ids";
