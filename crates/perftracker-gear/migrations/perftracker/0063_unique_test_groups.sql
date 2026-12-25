-- depends: perftracker.0062_job_current_test
--- up: postgres
DELETE FROM "perftracker_testgroupmodel" WHERE "id" IN (SELECT "id" FROM (
    SELECT "id", row_number() OVER (PARTITION BY "tag" ORDER BY CASE WHEN "title" = "tag" AND "glyphicon" = '' AND "icon" = '' THEN 1 ELSE 0 END, "id") AS n
    FROM "perftracker_testgroupmodel") g WHERE n > 1);
DROP INDEX IF EXISTS "perftracker_testgroupmodel_tag_6953c795";
DROP INDEX IF EXISTS "perftracker_testgroupmodel_tag_6953c795_like";
ALTER TABLE "perftracker_testgroupmodel" ADD CONSTRAINT "perftracker_testgroupmodel_tag_6953c795_uniq" UNIQUE ("tag");
CREATE INDEX "perftracker_testgroupmodel_tag_6953c795_like" ON "perftracker_testgroupmodel" ("tag" varchar_pattern_ops);
--- up: sqlite
DELETE FROM "perftracker_testgroupmodel" WHERE "id" IN (SELECT "id" FROM (
    SELECT "id", row_number() OVER (PARTITION BY "tag" ORDER BY CASE WHEN "title" = "tag" AND "glyphicon" = '' AND "icon" = '' THEN 1 ELSE 0 END, "id") AS n
    FROM "perftracker_testgroupmodel") g WHERE n > 1);
CREATE TABLE "new__perftracker_testgroupmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(128) NOT NULL, "glyphicon" varchar(128) NOT NULL, "icon" varchar(256) NOT NULL, "tag" varchar(128) NOT NULL UNIQUE);
INSERT INTO "new__perftracker_testgroupmodel" ("id", "title", "glyphicon", "icon", "tag") SELECT "id", "title", "glyphicon", "icon", "tag" FROM "perftracker_testgroupmodel";
DROP TABLE "perftracker_testgroupmodel";
ALTER TABLE "new__perftracker_testgroupmodel" RENAME TO "perftracker_testgroupmodel";
CREATE INDEX "perftracker_testgroupmodel_title_782e47ba" ON "perftracker_testgroupmodel" ("title");
--- down: postgres
ALTER TABLE "perftracker_testgroupmodel" DROP CONSTRAINT "perftracker_testgroupmodel_tag_6953c795_uniq";
CREATE INDEX "perftracker_testgroupmodel_tag_6953c795" ON "perftracker_testgroupmodel" ("tag");
--- down: sqlite
CREATE TABLE "new__perftracker_testgroupmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "tag" varchar(128) NOT NULL, "title" varchar(128) NOT NULL, "glyphicon" varchar(128) NOT NULL, "icon" varchar(256) NOT NULL);
INSERT INTO "new__perftracker_testgroupmodel" ("id", "title", "glyphicon", "icon", "tag") SELECT "id", "title", "glyphicon", "icon", "tag" FROM "perftracker_testgroupmodel";
DROP TABLE "perftracker_testgroupmodel";
ALTER TABLE "new__perftracker_testgroupmodel" RENAME TO "perftracker_testgroupmodel";
CREATE INDEX "perftracker_testgroupmodel_tag_6953c795" ON "perftracker_testgroupmodel" ("tag");
CREATE INDEX "perftracker_testgroupmodel_title_782e47ba" ON "perftracker_testgroupmodel" ("title");
