-- depends: perftracker_rust.0013_test_limit
-- What a decision about a test covers. The Python server does not have this field, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_problemtestmodel" ADD COLUMN "reason" varchar(256) NOT NULL DEFAULT '';
ALTER TABLE "perftracker_problemtestmodel" DROP CONSTRAINT "unique_problem_test";
ALTER TABLE "perftracker_problemtestmodel" ADD CONSTRAINT "unique_problem_test" UNIQUE ("problem_id", "job_id", "group", "tag", "reason");
--- up: sqlite
CREATE TABLE "new__perftracker_problemtestmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "group" varchar(128) NOT NULL, "tag" varchar(512) NOT NULL, "job_id" integer NOT NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "problem_id" integer NOT NULL REFERENCES "perftracker_problemmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "tenant_id" blob NOT NULL DEFAULT X'00000000DF515B429538D2B56B7EE953', "reason" varchar(256) NOT NULL DEFAULT '', CONSTRAINT "unique_problem_test" UNIQUE ("problem_id", "job_id", "group", "tag", "reason"));
INSERT INTO "new__perftracker_problemtestmodel" ("id", "group", "tag", "job_id", "problem_id", "tenant_id") SELECT "id", "group", "tag", "job_id", "problem_id", "tenant_id" FROM "perftracker_problemtestmodel";
DROP TABLE "perftracker_problemtestmodel";
ALTER TABLE "new__perftracker_problemtestmodel" RENAME TO "perftracker_problemtestmodel";
CREATE INDEX "perftracker_problemtestmodel_job_id_ecf0a721" ON "perftracker_problemtestmodel" ("job_id");
CREATE INDEX "perftracker_problemtestmodel_problem_id_076afcc5" ON "perftracker_problemtestmodel" ("problem_id");
--- down: postgres
DELETE FROM "perftracker_problemtestmodel" WHERE "id" NOT IN (SELECT min("id") FROM "perftracker_problemtestmodel" GROUP BY "problem_id", "job_id", "group", "tag");
ALTER TABLE "perftracker_problemtestmodel" DROP CONSTRAINT "unique_problem_test";
ALTER TABLE "perftracker_problemtestmodel" DROP COLUMN "reason" CASCADE;
ALTER TABLE "perftracker_problemtestmodel" ADD CONSTRAINT "unique_problem_test" UNIQUE ("problem_id", "job_id", "group", "tag");
--- down: sqlite
DELETE FROM "perftracker_problemtestmodel" WHERE "id" NOT IN (SELECT min("id") FROM "perftracker_problemtestmodel" GROUP BY "problem_id", "job_id", "group", "tag");
CREATE TABLE "new__perftracker_problemtestmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "group" varchar(128) NOT NULL, "tag" varchar(512) NOT NULL, "job_id" integer NOT NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "problem_id" integer NOT NULL REFERENCES "perftracker_problemmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "tenant_id" blob NOT NULL DEFAULT X'00000000DF515B429538D2B56B7EE953', CONSTRAINT "unique_problem_test" UNIQUE ("problem_id", "job_id", "group", "tag"));
INSERT INTO "new__perftracker_problemtestmodel" ("id", "group", "tag", "job_id", "problem_id", "tenant_id") SELECT "id", "group", "tag", "job_id", "problem_id", "tenant_id" FROM "perftracker_problemtestmodel";
DROP TABLE "perftracker_problemtestmodel";
ALTER TABLE "new__perftracker_problemtestmodel" RENAME TO "perftracker_problemtestmodel";
CREATE INDEX "perftracker_problemtestmodel_job_id_ecf0a721" ON "perftracker_problemtestmodel" ("job_id");
CREATE INDEX "perftracker_problemtestmodel_problem_id_076afcc5" ON "perftracker_problemtestmodel" ("problem_id");
