-- depends: perftracker.0025_auto_20180718_1351
--- up: postgres
ALTER TABLE "perftracker_hwfarmnodelockmodel" DROP COLUMN "planned_dur_hrs" CASCADE;
ALTER TABLE "perftracker_hwfarmnodelockmodel" ADD COLUMN "planned_dur_hrs" integer DEFAULT 24 NOT NULL;
ALTER TABLE "perftracker_hwfarmnodelockmodel" ALTER COLUMN "planned_dur_hrs" DROP DEFAULT;
--- up: sqlite
ALTER TABLE "perftracker_hwfarmnodelockmodel" DROP COLUMN "planned_dur_hrs";
CREATE TABLE "new__perftracker_hwfarmnodelockmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(128) NOT NULL, "owner" varchar(64) NOT NULL, "color_rgb" varchar(6) NOT NULL, "begin" datetime NOT NULL, "end" datetime NULL, "manual" bool NOT NULL, "deleted" bool NOT NULL, "planned_dur_hrs" integer NOT NULL);
INSERT INTO "new__perftracker_hwfarmnodelockmodel" ("id", "title", "owner", "color_rgb", "begin", "end", "manual", "deleted", "planned_dur_hrs") SELECT "id", "title", "owner", "color_rgb", "begin", "end", "manual", "deleted", 24 FROM "perftracker_hwfarmnodelockmodel";
DROP TABLE "perftracker_hwfarmnodelockmodel";
ALTER TABLE "new__perftracker_hwfarmnodelockmodel" RENAME TO "perftracker_hwfarmnodelockmodel";
CREATE INDEX "perftracker_hwfarmnodelockmodel_begin_8d752a57" ON "perftracker_hwfarmnodelockmodel" ("begin");
CREATE INDEX "perftracker_hwfarmnodelockmodel_end_d610feee" ON "perftracker_hwfarmnodelockmodel" ("end");
CREATE INDEX "perftracker_hwfarmnodelockmodel_deleted_3416e092" ON "perftracker_hwfarmnodelockmodel" ("deleted");
--- down: irreversible
