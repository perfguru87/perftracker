-- depends: perftracker.0035_auto_20180930_2224
--- up: postgres
--- up: sqlite
CREATE TABLE "new__perftracker_artifactlinkmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "artifact_uuid" char(32) NOT NULL, "linked_uuid" char(32) NOT NULL, "deleted" bool NOT NULL);
INSERT INTO "new__perftracker_artifactlinkmodel" ("id", "artifact_uuid", "linked_uuid", "deleted") SELECT "id", "artifact_uuid", "linked_uuid", "deleted" FROM "perftracker_artifactlinkmodel";
DROP TABLE "perftracker_artifactlinkmodel";
ALTER TABLE "new__perftracker_artifactlinkmodel" RENAME TO "perftracker_artifactlinkmodel";
CREATE INDEX "perftracker_artifactlinkmodel_artifact_uuid_e24c19f2" ON "perftracker_artifactlinkmodel" ("artifact_uuid");
CREATE INDEX "perftracker_artifactlinkmodel_linked_uuid_6302237f" ON "perftracker_artifactlinkmodel" ("linked_uuid");
CREATE INDEX "perftracker_artifactlinkmodel_deleted_aa9a8e84" ON "perftracker_artifactlinkmodel" ("deleted");
--- down: postgres
--- down: sqlite
CREATE TABLE "new__perftracker_artifactlinkmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "deleted" bool NOT NULL, "artifact_uuid" char(32) NOT NULL, "linked_uuid" char(32) NOT NULL);
INSERT INTO "new__perftracker_artifactlinkmodel" ("id", "artifact_uuid", "linked_uuid", "deleted") SELECT "id", "artifact_uuid", "linked_uuid", "deleted" FROM "perftracker_artifactlinkmodel";
DROP TABLE "perftracker_artifactlinkmodel";
ALTER TABLE "new__perftracker_artifactlinkmodel" RENAME TO "perftracker_artifactlinkmodel";
CREATE INDEX "perftracker_artifactlinkmodel_deleted_aa9a8e84" ON "perftracker_artifactlinkmodel" ("deleted");
CREATE INDEX "perftracker_artifactlinkmodel_artifact_uuid_e24c19f2" ON "perftracker_artifactlinkmodel" ("artifact_uuid");
CREATE INDEX "perftracker_artifactlinkmodel_linked_uuid_6302237f" ON "perftracker_artifactlinkmodel" ("linked_uuid");
