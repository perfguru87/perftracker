-- depends: perftracker.0008_testmodel_custom_fields
--- up: postgres
ALTER TABLE "perftracker_testmodel" DROP COLUMN "custom_fields" CASCADE;
ALTER TABLE "perftracker_testmodel" ADD COLUMN "attibs" varchar(1024) DEFAULT '' NOT NULL;
ALTER TABLE "perftracker_testmodel" ALTER COLUMN "attibs" DROP DEFAULT;
--- up: sqlite
ALTER TABLE "perftracker_testmodel" DROP COLUMN "custom_fields";
CREATE TABLE "new__perftracker_testmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "seq_num" integer NOT NULL, "uuid" char(32) NOT NULL, "tag" varchar(512) NOT NULL, "binary" varchar(128) NOT NULL, "cmdline" varchar(1024) NOT NULL, "group" varchar(128) NOT NULL, "description" varchar(1024) NOT NULL, "scores" varchar(1024) NOT NULL, "scores_rejected" integer NOT NULL, "deviations" varchar(1024) NOT NULL, "deviations_rejected" integer NOT NULL, "category" varchar(128) NOT NULL, "metrics" varchar(64) NOT NULL, "links" varchar(1024) NOT NULL, "less_better" bool NOT NULL, "errors" integer NOT NULL, "warnings" integer NOT NULL, "begin" datetime NULL, "end" datetime NULL, "loops" integer NULL, "duration" bigint NOT NULL, "status" varchar(16) NOT NULL, "avg_score" real NULL, "min_score" real NULL, "max_score" real NULL, "avg_dev" real NULL, "min_dev" real NULL, "max_dev" real NULL, "job_id" integer NOT NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "samples" integer NOT NULL, "avg_plusmin" real NULL, "max_plusmin" real NULL, "min_plusmin" real NULL, "attibs" varchar(1024) NOT NULL);
INSERT INTO "new__perftracker_testmodel" ("id", "seq_num", "uuid", "tag", "binary", "cmdline", "group", "description", "scores", "scores_rejected", "deviations", "deviations_rejected", "category", "metrics", "links", "less_better", "errors", "warnings", "begin", "end", "loops", "duration", "status", "avg_score", "min_score", "max_score", "avg_dev", "min_dev", "max_dev", "job_id", "samples", "avg_plusmin", "max_plusmin", "min_plusmin", "attibs") SELECT "id", "seq_num", "uuid", "tag", "binary", "cmdline", "group", "description", "scores", "scores_rejected", "deviations", "deviations_rejected", "category", "metrics", "links", "less_better", "errors", "warnings", "begin", "end", "loops", "duration", "status", "avg_score", "min_score", "max_score", "avg_dev", "min_dev", "max_dev", "job_id", "samples", "avg_plusmin", "max_plusmin", "min_plusmin", '' FROM "perftracker_testmodel";
DROP TABLE "perftracker_testmodel";
ALTER TABLE "new__perftracker_testmodel" RENAME TO "perftracker_testmodel";
CREATE INDEX "perftracker_testmodel_seq_num_d666e7f6" ON "perftracker_testmodel" ("seq_num");
CREATE INDEX "perftracker_testmodel_uuid_7e85c029" ON "perftracker_testmodel" ("uuid");
CREATE INDEX "perftracker_testmodel_tag_7e5158a0" ON "perftracker_testmodel" ("tag");
CREATE INDEX "perftracker_testmodel_job_id_0a6e87c0" ON "perftracker_testmodel" ("job_id");
--- down: irreversible
