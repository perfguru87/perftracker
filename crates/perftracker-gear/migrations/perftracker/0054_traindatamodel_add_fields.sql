-- depends: perftracker.0053_jobmodel_counters_not_nullable
--- up: postgres
ALTER TABLE "perftracker_traindatamodel" ADD COLUMN "job_id" integer DEFAULT 0 NOT NULL;
ALTER TABLE "perftracker_traindatamodel" ALTER COLUMN "job_id" DROP DEFAULT;
ALTER TABLE "perftracker_traindatamodel" ADD COLUMN "section_id" integer DEFAULT 0 NOT NULL;
ALTER TABLE "perftracker_traindatamodel" ALTER COLUMN "section_id" DROP DEFAULT;
CREATE INDEX "perftracker_traindatamodel_job_id_c526aa36" ON "perftracker_traindatamodel" ("job_id");
CREATE INDEX "perftracker_traindatamodel_section_id_840be333" ON "perftracker_traindatamodel" ("section_id");
--- up: sqlite
CREATE TABLE "new__perftracker_traindatamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "data" text NOT NULL, "fails" text NULL, "less_better" text NOT NULL, "function_type" integer NOT NULL, "outliers" integer NOT NULL, "oscillation" integer NOT NULL, "anomaly" integer NOT NULL, "job_id" integer NOT NULL);
INSERT INTO "new__perftracker_traindatamodel" ("id", "data", "fails", "less_better", "function_type", "outliers", "oscillation", "anomaly", "job_id") SELECT "id", "data", "fails", "less_better", "function_type", "outliers", "oscillation", "anomaly", 0 FROM "perftracker_traindatamodel";
DROP TABLE "perftracker_traindatamodel";
ALTER TABLE "new__perftracker_traindatamodel" RENAME TO "perftracker_traindatamodel";
CREATE INDEX "perftracker_traindatamodel_job_id_c526aa36" ON "perftracker_traindatamodel" ("job_id");
CREATE TABLE "new__perftracker_traindatamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "data" text NOT NULL, "fails" text NULL, "less_better" text NOT NULL, "function_type" integer NOT NULL, "outliers" integer NOT NULL, "oscillation" integer NOT NULL, "anomaly" integer NOT NULL, "job_id" integer NOT NULL, "section_id" integer NOT NULL);
INSERT INTO "new__perftracker_traindatamodel" ("id", "data", "fails", "less_better", "function_type", "outliers", "oscillation", "anomaly", "job_id", "section_id") SELECT "id", "data", "fails", "less_better", "function_type", "outliers", "oscillation", "anomaly", "job_id", 0 FROM "perftracker_traindatamodel";
DROP TABLE "perftracker_traindatamodel";
ALTER TABLE "new__perftracker_traindatamodel" RENAME TO "perftracker_traindatamodel";
CREATE INDEX "perftracker_traindatamodel_job_id_c526aa36" ON "perftracker_traindatamodel" ("job_id");
CREATE INDEX "perftracker_traindatamodel_section_id_840be333" ON "perftracker_traindatamodel" ("section_id");
--- down: postgres
ALTER TABLE "perftracker_traindatamodel" DROP COLUMN "section_id" CASCADE;
ALTER TABLE "perftracker_traindatamodel" DROP COLUMN "job_id" CASCADE;
--- down: sqlite
CREATE TABLE "new__perftracker_traindatamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "data" text NOT NULL, "fails" text NULL, "less_better" text NOT NULL, "function_type" integer NOT NULL, "outliers" integer NOT NULL, "oscillation" integer NOT NULL, "anomaly" integer NOT NULL, "job_id" integer NOT NULL);
INSERT INTO "new__perftracker_traindatamodel" ("id", "data", "fails", "less_better", "function_type", "outliers", "oscillation", "anomaly", "job_id") SELECT "id", "data", "fails", "less_better", "function_type", "outliers", "oscillation", "anomaly", "job_id" FROM "perftracker_traindatamodel";
DROP TABLE "perftracker_traindatamodel";
ALTER TABLE "new__perftracker_traindatamodel" RENAME TO "perftracker_traindatamodel";
CREATE INDEX "perftracker_traindatamodel_job_id_c526aa36" ON "perftracker_traindatamodel" ("job_id");
CREATE TABLE "new__perftracker_traindatamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "data" text NOT NULL, "fails" text NULL, "less_better" text NOT NULL, "function_type" integer NOT NULL, "outliers" integer NOT NULL, "oscillation" integer NOT NULL, "anomaly" integer NOT NULL);
INSERT INTO "new__perftracker_traindatamodel" ("id", "data", "fails", "less_better", "function_type", "outliers", "oscillation", "anomaly") SELECT "id", "data", "fails", "less_better", "function_type", "outliers", "oscillation", "anomaly" FROM "perftracker_traindatamodel";
DROP TABLE "perftracker_traindatamodel";
ALTER TABLE "new__perftracker_traindatamodel" RENAME TO "perftracker_traindatamodel";
