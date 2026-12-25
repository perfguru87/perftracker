-- depends: perftracker.0033_artifactlinkmodel_artifactmetamodel
--- up: postgres
ALTER TABLE "perftracker_artifactmetamodel" ALTER COLUMN "deleted_dt" DROP NOT NULL;
--- up: sqlite
CREATE TABLE "new__perftracker_artifactmetamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "uuid" char(32) NOT NULL, "filename" varchar(128) NOT NULL, "description" varchar(256) NOT NULL, "mime" varchar(32) NOT NULL, "deleted" bool NOT NULL, "uploaded_dt" datetime NOT NULL, "ttl_days" integer NOT NULL, "gc_dt" datetime NOT NULL, "size" integer NOT NULL, "deleted_dt" datetime NULL);
INSERT INTO "new__perftracker_artifactmetamodel" ("id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "gc_dt", "size", "deleted_dt") SELECT "id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "gc_dt", "size", "deleted_dt" FROM "perftracker_artifactmetamodel";
DROP TABLE "perftracker_artifactmetamodel";
ALTER TABLE "new__perftracker_artifactmetamodel" RENAME TO "perftracker_artifactmetamodel";
CREATE INDEX "perftracker_artifactmetamodel_uuid_eb9a33af" ON "perftracker_artifactmetamodel" ("uuid");
CREATE INDEX "perftracker_artifactmetamodel_deleted_36afe698" ON "perftracker_artifactmetamodel" ("deleted");
CREATE INDEX "perftracker_artifactmetamodel_gc_dt_69b825fd" ON "perftracker_artifactmetamodel" ("gc_dt");
--- down: postgres
UPDATE "perftracker_artifactmetamodel" SET "deleted_dt" = NULL WHERE "deleted_dt" IS NULL; SET CONSTRAINTS ALL IMMEDIATE;
ALTER TABLE "perftracker_artifactmetamodel" ALTER COLUMN "deleted_dt" SET NOT NULL;
--- down: sqlite
CREATE TABLE "new__perftracker_artifactmetamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "deleted_dt" datetime NOT NULL, "uuid" char(32) NOT NULL, "filename" varchar(128) NOT NULL, "description" varchar(256) NOT NULL, "mime" varchar(32) NOT NULL, "deleted" bool NOT NULL, "uploaded_dt" datetime NOT NULL, "ttl_days" integer NOT NULL, "gc_dt" datetime NOT NULL, "size" integer NOT NULL);
INSERT INTO "new__perftracker_artifactmetamodel" ("id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "gc_dt", "size", "deleted_dt") SELECT "id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "gc_dt", "size", coalesce("deleted_dt", NULL) FROM "perftracker_artifactmetamodel";
DROP TABLE "perftracker_artifactmetamodel";
ALTER TABLE "new__perftracker_artifactmetamodel" RENAME TO "perftracker_artifactmetamodel";
CREATE INDEX "perftracker_artifactmetamodel_uuid_eb9a33af" ON "perftracker_artifactmetamodel" ("uuid");
CREATE INDEX "perftracker_artifactmetamodel_deleted_36afe698" ON "perftracker_artifactmetamodel" ("deleted");
CREATE INDEX "perftracker_artifactmetamodel_gc_dt_69b825fd" ON "perftracker_artifactmetamodel" ("gc_dt");
