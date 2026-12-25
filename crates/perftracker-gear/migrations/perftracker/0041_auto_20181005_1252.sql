-- depends: perftracker.0040_comparisonmodel_job_ids
--- up: postgres
ALTER TABLE "perftracker_comparisonmodel_jobs" RENAME TO "perftracker_comparisonmodel__jobs";
--- up: sqlite
CREATE TABLE "perftracker_comparisonmodel__jobs" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "comparisonmodel_id" integer NOT NULL REFERENCES "perftracker_comparisonmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "jobmodel_id" integer NOT NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED);
INSERT INTO "perftracker_comparisonmodel__jobs" (id, comparisonmodel_id, jobmodel_id) SELECT id, comparisonmodel_id, jobmodel_id FROM "perftracker_comparisonmodel_jobs";
DROP TABLE "perftracker_comparisonmodel_jobs";
CREATE UNIQUE INDEX "perftracker_comparisonmodel__jobs_comparisonmodel_id_jobmodel_id_7320e280_uniq" ON "perftracker_comparisonmodel__jobs" ("comparisonmodel_id", "jobmodel_id");
CREATE INDEX "perftracker_comparisonmodel__jobs_comparisonmodel_id_cc761409" ON "perftracker_comparisonmodel__jobs" ("comparisonmodel_id");
CREATE INDEX "perftracker_comparisonmodel__jobs_jobmodel_id_cae1e8f3" ON "perftracker_comparisonmodel__jobs" ("jobmodel_id");
--- down: postgres
ALTER TABLE "perftracker_comparisonmodel__jobs" RENAME TO "perftracker_comparisonmodel_jobs";
--- down: sqlite
CREATE TABLE "perftracker_comparisonmodel_jobs" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "comparisonmodel_id" integer NOT NULL REFERENCES "perftracker_comparisonmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "jobmodel_id" integer NOT NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED);
INSERT INTO "perftracker_comparisonmodel_jobs" (id, comparisonmodel_id, jobmodel_id) SELECT id, comparisonmodel_id, jobmodel_id FROM "perftracker_comparisonmodel__jobs";
DROP TABLE "perftracker_comparisonmodel__jobs";
CREATE UNIQUE INDEX "perftracker_comparisonmodel_jobs_comparisonmodel_id_jobmodel_id_6ae4c6ca_uniq" ON "perftracker_comparisonmodel_jobs" ("comparisonmodel_id", "jobmodel_id");
CREATE INDEX "perftracker_comparisonmodel_jobs_comparisonmodel_id_1985b6ad" ON "perftracker_comparisonmodel_jobs" ("comparisonmodel_id");
CREATE INDEX "perftracker_comparisonmodel_jobs_jobmodel_id_ad1b3563" ON "perftracker_comparisonmodel_jobs" ("jobmodel_id");
