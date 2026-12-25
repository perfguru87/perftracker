-- depends: perftracker.0023_auto_20180702_1507
--- up: postgres
ALTER TABLE "perftracker_hwfarmnodelockmodel" ADD COLUMN "hw_node_id" integer DEFAULT 0 NOT NULL CONSTRAINT "perftracker_hwfarmno_hw_node_id_166dc039_fk_perftrack" REFERENCES "perftracker_hwfarmnodemodel"("id") DEFERRABLE INITIALLY DEFERRED; SET CONSTRAINTS "perftracker_hwfarmno_hw_node_id_166dc039_fk_perftrack" IMMEDIATE;
ALTER TABLE "perftracker_hwfarmnodelockmodel" ALTER COLUMN "hw_node_id" DROP DEFAULT;
CREATE INDEX "perftracker_hwfarmnodelockmodel_hw_node_id_166dc039" ON "perftracker_hwfarmnodelockmodel" ("hw_node_id");
--- up: sqlite
CREATE TABLE "new__perftracker_hwfarmnodelockmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "title" varchar(128) NOT NULL, "owner" varchar(64) NOT NULL, "color_rgb" varchar(6) NOT NULL, "begin" datetime NOT NULL, "end" datetime NULL, "manual" bool NOT NULL, "deleted" bool NOT NULL, "planned_dur_hrs" bigint NOT NULL, "hw_node_id" integer NOT NULL REFERENCES "perftracker_hwfarmnodemodel" ("id") DEFERRABLE INITIALLY DEFERRED);
INSERT INTO "new__perftracker_hwfarmnodelockmodel" ("id", "title", "owner", "color_rgb", "begin", "end", "manual", "deleted", "planned_dur_hrs", "hw_node_id") SELECT "id", "title", "owner", "color_rgb", "begin", "end", "manual", "deleted", "planned_dur_hrs", 0 FROM "perftracker_hwfarmnodelockmodel";
DROP TABLE "perftracker_hwfarmnodelockmodel";
ALTER TABLE "new__perftracker_hwfarmnodelockmodel" RENAME TO "perftracker_hwfarmnodelockmodel";
CREATE INDEX "perftracker_hwfarmnodelockmodel_hw_node_id_166dc039" ON "perftracker_hwfarmnodelockmodel" ("hw_node_id");
--- down: irreversible
