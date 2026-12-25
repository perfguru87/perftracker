-- depends: perftracker.0027_remove_hwfarmnodelockmodel_color_rgb
--- up: postgres
--- up: sqlite
CREATE TABLE "new__perftracker_hwfarmnodelockmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(128) NOT NULL, "owner" varchar(64) NOT NULL, "begin" datetime NOT NULL, "end" datetime NULL, "deleted" bool NOT NULL, "planned_dur_hrs" integer NOT NULL, "manual" bool NOT NULL);
INSERT INTO "new__perftracker_hwfarmnodelockmodel" ("id", "title", "owner", "begin", "end", "deleted", "planned_dur_hrs", "manual") SELECT "id", "title", "owner", "begin", "end", "deleted", "planned_dur_hrs", "manual" FROM "perftracker_hwfarmnodelockmodel";
DROP TABLE "perftracker_hwfarmnodelockmodel";
ALTER TABLE "new__perftracker_hwfarmnodelockmodel" RENAME TO "perftracker_hwfarmnodelockmodel";
CREATE INDEX "perftracker_hwfarmnodelockmodel_begin_8d752a57" ON "perftracker_hwfarmnodelockmodel" ("begin");
CREATE INDEX "perftracker_hwfarmnodelockmodel_end_d610feee" ON "perftracker_hwfarmnodelockmodel" ("end");
CREATE INDEX "perftracker_hwfarmnodelockmodel_deleted_3416e092" ON "perftracker_hwfarmnodelockmodel" ("deleted");
CREATE TABLE "new__perftracker_hwfarmnodelockmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(128) NOT NULL, "owner" varchar(64) NOT NULL, "begin" datetime NOT NULL, "end" datetime NULL, "manual" bool NOT NULL, "deleted" bool NOT NULL, "planned_dur_hrs" integer NOT NULL);
INSERT INTO "new__perftracker_hwfarmnodelockmodel" ("id", "title", "owner", "begin", "end", "manual", "deleted", "planned_dur_hrs") SELECT "id", "title", "owner", "begin", "end", "manual", "deleted", "planned_dur_hrs" FROM "perftracker_hwfarmnodelockmodel";
DROP TABLE "perftracker_hwfarmnodelockmodel";
ALTER TABLE "new__perftracker_hwfarmnodelockmodel" RENAME TO "perftracker_hwfarmnodelockmodel";
CREATE INDEX "perftracker_hwfarmnodelockmodel_begin_8d752a57" ON "perftracker_hwfarmnodelockmodel" ("begin");
CREATE INDEX "perftracker_hwfarmnodelockmodel_end_d610feee" ON "perftracker_hwfarmnodelockmodel" ("end");
CREATE INDEX "perftracker_hwfarmnodelockmodel_deleted_3416e092" ON "perftracker_hwfarmnodelockmodel" ("deleted");
--- down: postgres
--- down: sqlite
CREATE TABLE "new__perftracker_hwfarmnodelockmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "planned_dur_hrs" integer NOT NULL, "title" varchar(128) NOT NULL, "owner" varchar(64) NOT NULL, "begin" datetime NOT NULL, "end" datetime NULL, "manual" bool NOT NULL, "deleted" bool NOT NULL);
INSERT INTO "new__perftracker_hwfarmnodelockmodel" ("id", "title", "owner", "begin", "end", "manual", "deleted", "planned_dur_hrs") SELECT "id", "title", "owner", "begin", "end", "manual", "deleted", "planned_dur_hrs" FROM "perftracker_hwfarmnodelockmodel";
DROP TABLE "perftracker_hwfarmnodelockmodel";
ALTER TABLE "new__perftracker_hwfarmnodelockmodel" RENAME TO "perftracker_hwfarmnodelockmodel";
CREATE INDEX "perftracker_hwfarmnodelockmodel_begin_8d752a57" ON "perftracker_hwfarmnodelockmodel" ("begin");
CREATE INDEX "perftracker_hwfarmnodelockmodel_end_d610feee" ON "perftracker_hwfarmnodelockmodel" ("end");
CREATE INDEX "perftracker_hwfarmnodelockmodel_deleted_3416e092" ON "perftracker_hwfarmnodelockmodel" ("deleted");
CREATE TABLE "new__perftracker_hwfarmnodelockmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "manual" bool NOT NULL, "title" varchar(128) NOT NULL, "owner" varchar(64) NOT NULL, "begin" datetime NOT NULL, "end" datetime NULL, "deleted" bool NOT NULL, "planned_dur_hrs" integer NOT NULL);
INSERT INTO "new__perftracker_hwfarmnodelockmodel" ("id", "title", "owner", "begin", "end", "deleted", "planned_dur_hrs", "manual") SELECT "id", "title", "owner", "begin", "end", "deleted", "planned_dur_hrs", "manual" FROM "perftracker_hwfarmnodelockmodel";
DROP TABLE "perftracker_hwfarmnodelockmodel";
ALTER TABLE "new__perftracker_hwfarmnodelockmodel" RENAME TO "perftracker_hwfarmnodelockmodel";
CREATE INDEX "perftracker_hwfarmnodelockmodel_begin_8d752a57" ON "perftracker_hwfarmnodelockmodel" ("begin");
CREATE INDEX "perftracker_hwfarmnodelockmodel_end_d610feee" ON "perftracker_hwfarmnodelockmodel" ("end");
CREATE INDEX "perftracker_hwfarmnodelockmodel_deleted_3416e092" ON "perftracker_hwfarmnodelockmodel" ("deleted");
