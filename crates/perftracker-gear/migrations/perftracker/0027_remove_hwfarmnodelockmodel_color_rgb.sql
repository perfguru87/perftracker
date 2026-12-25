-- depends: perftracker.0026_auto_20180718_1359
--- up: postgres
ALTER TABLE "perftracker_hwfarmnodelockmodel" DROP COLUMN "color_rgb" CASCADE;
--- up: sqlite
ALTER TABLE "perftracker_hwfarmnodelockmodel" DROP COLUMN "color_rgb";
--- down: postgres
ALTER TABLE "perftracker_hwfarmnodelockmodel" ADD COLUMN "color_rgb" varchar(6) DEFAULT '' NOT NULL;
ALTER TABLE "perftracker_hwfarmnodelockmodel" ALTER COLUMN "color_rgb" DROP DEFAULT;
--- down: sqlite
CREATE TABLE "new__perftracker_hwfarmnodelockmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "color_rgb" varchar(6) NOT NULL, "title" varchar(128) NOT NULL, "owner" varchar(64) NOT NULL, "begin" datetime NOT NULL, "end" datetime NULL, "manual" bool NOT NULL, "deleted" bool NOT NULL, "planned_dur_hrs" integer NOT NULL);
INSERT INTO "new__perftracker_hwfarmnodelockmodel" ("id", "title", "owner", "begin", "end", "manual", "deleted", "planned_dur_hrs", "color_rgb") SELECT "id", "title", "owner", "begin", "end", "manual", "deleted", "planned_dur_hrs", '' FROM "perftracker_hwfarmnodelockmodel";
DROP TABLE "perftracker_hwfarmnodelockmodel";
ALTER TABLE "new__perftracker_hwfarmnodelockmodel" RENAME TO "perftracker_hwfarmnodelockmodel";
CREATE INDEX "perftracker_hwfarmnodelockmodel_begin_8d752a57" ON "perftracker_hwfarmnodelockmodel" ("begin");
CREATE INDEX "perftracker_hwfarmnodelockmodel_end_d610feee" ON "perftracker_hwfarmnodelockmodel" ("end");
CREATE INDEX "perftracker_hwfarmnodelockmodel_deleted_3416e092" ON "perftracker_hwfarmnodelockmodel" ("deleted");
