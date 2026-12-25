-- depends: perftracker.0038_auto_20181001_0209
--- up: postgres
ALTER TABLE "perftracker_artifactlinkmodel" DROP COLUMN "artifact_uuid" CASCADE;
ALTER TABLE "perftracker_artifactlinkmodel" ADD COLUMN "artifact_id" integer DEFAULT 0 NOT NULL CONSTRAINT "perftracker_artifact_artifact_id_1811eb31_fk_perftrack" REFERENCES "perftracker_artifactmetamodel"("id") DEFERRABLE INITIALLY DEFERRED; SET CONSTRAINTS "perftracker_artifact_artifact_id_1811eb31_fk_perftrack" IMMEDIATE;
ALTER TABLE "perftracker_artifactlinkmodel" ALTER COLUMN "artifact_id" DROP DEFAULT;
CREATE INDEX "perftracker_artifactlinkmodel_artifact_id_1811eb31" ON "perftracker_artifactlinkmodel" ("artifact_id");
--- up: sqlite
CREATE TABLE "new__perftracker_artifactlinkmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "linked_uuid" char(32) NOT NULL, "deleted" bool NOT NULL);
INSERT INTO "new__perftracker_artifactlinkmodel" ("id", "linked_uuid", "deleted") SELECT "id", "linked_uuid", "deleted" FROM "perftracker_artifactlinkmodel";
DROP TABLE "perftracker_artifactlinkmodel";
ALTER TABLE "new__perftracker_artifactlinkmodel" RENAME TO "perftracker_artifactlinkmodel";
CREATE INDEX "perftracker_artifactlinkmodel_linked_uuid_6302237f" ON "perftracker_artifactlinkmodel" ("linked_uuid");
CREATE INDEX "perftracker_artifactlinkmodel_deleted_aa9a8e84" ON "perftracker_artifactlinkmodel" ("deleted");
CREATE TABLE "new__perftracker_artifactlinkmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "linked_uuid" char(32) NOT NULL, "deleted" bool NOT NULL, "artifact_id" integer NOT NULL REFERENCES "perftracker_artifactmetamodel" ("id") DEFERRABLE INITIALLY DEFERRED);
INSERT INTO "new__perftracker_artifactlinkmodel" ("id", "linked_uuid", "deleted", "artifact_id") SELECT "id", "linked_uuid", "deleted", 0 FROM "perftracker_artifactlinkmodel";
DROP TABLE "perftracker_artifactlinkmodel";
ALTER TABLE "new__perftracker_artifactlinkmodel" RENAME TO "perftracker_artifactlinkmodel";
CREATE INDEX "perftracker_artifactlinkmodel_linked_uuid_6302237f" ON "perftracker_artifactlinkmodel" ("linked_uuid");
CREATE INDEX "perftracker_artifactlinkmodel_deleted_aa9a8e84" ON "perftracker_artifactlinkmodel" ("deleted");
CREATE INDEX "perftracker_artifactlinkmodel_artifact_id_1811eb31" ON "perftracker_artifactlinkmodel" ("artifact_id");
--- down: postgres
SET CONSTRAINTS "perftracker_artifact_artifact_id_1811eb31_fk_perftrack" IMMEDIATE; ALTER TABLE "perftracker_artifactlinkmodel" DROP CONSTRAINT "perftracker_artifact_artifact_id_1811eb31_fk_perftrack";
ALTER TABLE "perftracker_artifactlinkmodel" DROP COLUMN "artifact_id" CASCADE;
ALTER TABLE "perftracker_artifactlinkmodel" ADD COLUMN "artifact_uuid" uuid NOT NULL;
CREATE INDEX "perftracker_artifactlinkmodel_artifact_uuid_e24c19f2" ON "perftracker_artifactlinkmodel" ("artifact_uuid");
--- down: sqlite
CREATE TABLE "new__perftracker_artifactlinkmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "linked_uuid" char(32) NOT NULL, "deleted" bool NOT NULL);
INSERT INTO "new__perftracker_artifactlinkmodel" ("id", "linked_uuid", "deleted") SELECT "id", "linked_uuid", "deleted" FROM "perftracker_artifactlinkmodel";
DROP TABLE "perftracker_artifactlinkmodel";
ALTER TABLE "new__perftracker_artifactlinkmodel" RENAME TO "perftracker_artifactlinkmodel";
CREATE INDEX "perftracker_artifactlinkmodel_linked_uuid_6302237f" ON "perftracker_artifactlinkmodel" ("linked_uuid");
CREATE INDEX "perftracker_artifactlinkmodel_deleted_aa9a8e84" ON "perftracker_artifactlinkmodel" ("deleted");
CREATE TABLE "new__perftracker_artifactlinkmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "artifact_uuid" char(32) NOT NULL, "linked_uuid" char(32) NOT NULL, "deleted" bool NOT NULL);
INSERT INTO "new__perftracker_artifactlinkmodel" ("id", "linked_uuid", "deleted", "artifact_uuid") SELECT "id", "linked_uuid", "deleted", NULL FROM "perftracker_artifactlinkmodel";
DROP TABLE "perftracker_artifactlinkmodel";
ALTER TABLE "new__perftracker_artifactlinkmodel" RENAME TO "perftracker_artifactlinkmodel";
CREATE INDEX "perftracker_artifactlinkmodel_artifact_uuid_e24c19f2" ON "perftracker_artifactlinkmodel" ("artifact_uuid");
CREATE INDEX "perftracker_artifactlinkmodel_linked_uuid_6302237f" ON "perftracker_artifactlinkmodel" ("linked_uuid");
CREATE INDEX "perftracker_artifactlinkmodel_deleted_aa9a8e84" ON "perftracker_artifactlinkmodel" ("deleted");
