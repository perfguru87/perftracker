-- depends: perftracker.0037_auto_20181001_0118
--- up: postgres
ALTER TABLE "perftracker_artifactmetamodel" ADD COLUMN "compression" boolean DEFAULT false NOT NULL;
ALTER TABLE "perftracker_artifactmetamodel" ALTER COLUMN "compression" DROP DEFAULT;
ALTER TABLE "perftracker_artifactmetamodel" ADD COLUMN "inline" boolean DEFAULT false NOT NULL;
ALTER TABLE "perftracker_artifactmetamodel" ALTER COLUMN "inline" DROP DEFAULT;
--- up: sqlite
CREATE TABLE "new__perftracker_artifactmetamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "uuid" char(32) NOT NULL, "filename" varchar(128) NOT NULL, "description" varchar(256) NOT NULL, "mime" varchar(32) NOT NULL, "deleted" bool NOT NULL, "uploaded_dt" datetime NOT NULL, "ttl_days" integer NOT NULL, "deleted_dt" datetime NULL, "size" integer NOT NULL, "expires_dt" datetime NOT NULL, "compression" bool NOT NULL);
INSERT INTO "new__perftracker_artifactmetamodel" ("id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression") SELECT "id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", 0 FROM "perftracker_artifactmetamodel";
DROP TABLE "perftracker_artifactmetamodel";
ALTER TABLE "new__perftracker_artifactmetamodel" RENAME TO "perftracker_artifactmetamodel";
CREATE INDEX "perftracker_artifactmetamodel_uuid_eb9a33af" ON "perftracker_artifactmetamodel" ("uuid");
CREATE INDEX "perftracker_artifactmetamodel_deleted_36afe698" ON "perftracker_artifactmetamodel" ("deleted");
CREATE INDEX "perftracker_artifactmetamodel_expires_dt_76751360" ON "perftracker_artifactmetamodel" ("expires_dt");
CREATE TABLE "new__perftracker_artifactmetamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "uuid" char(32) NOT NULL, "filename" varchar(128) NOT NULL, "description" varchar(256) NOT NULL, "mime" varchar(32) NOT NULL, "deleted" bool NOT NULL, "uploaded_dt" datetime NOT NULL, "ttl_days" integer NOT NULL, "deleted_dt" datetime NULL, "size" integer NOT NULL, "expires_dt" datetime NOT NULL, "compression" bool NOT NULL, "inline" bool NOT NULL);
INSERT INTO "new__perftracker_artifactmetamodel" ("id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline") SELECT "id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", 0 FROM "perftracker_artifactmetamodel";
DROP TABLE "perftracker_artifactmetamodel";
ALTER TABLE "new__perftracker_artifactmetamodel" RENAME TO "perftracker_artifactmetamodel";
CREATE INDEX "perftracker_artifactmetamodel_uuid_eb9a33af" ON "perftracker_artifactmetamodel" ("uuid");
CREATE INDEX "perftracker_artifactmetamodel_deleted_36afe698" ON "perftracker_artifactmetamodel" ("deleted");
CREATE INDEX "perftracker_artifactmetamodel_expires_dt_76751360" ON "perftracker_artifactmetamodel" ("expires_dt");
CREATE TABLE "new__perftracker_artifactmetamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "uuid" char(32) NOT NULL, "filename" varchar(128) NOT NULL, "description" varchar(256) NOT NULL, "deleted" bool NOT NULL, "uploaded_dt" datetime NOT NULL, "ttl_days" integer NOT NULL, "deleted_dt" datetime NULL, "size" integer NOT NULL, "expires_dt" datetime NOT NULL, "compression" bool NOT NULL, "inline" bool NOT NULL, "mime" varchar(32) NOT NULL);
INSERT INTO "new__perftracker_artifactmetamodel" ("id", "uuid", "filename", "description", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline", "mime") SELECT "id", "uuid", "filename", "description", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline", "mime" FROM "perftracker_artifactmetamodel";
DROP TABLE "perftracker_artifactmetamodel";
ALTER TABLE "new__perftracker_artifactmetamodel" RENAME TO "perftracker_artifactmetamodel";
CREATE INDEX "perftracker_artifactmetamodel_uuid_eb9a33af" ON "perftracker_artifactmetamodel" ("uuid");
CREATE INDEX "perftracker_artifactmetamodel_deleted_36afe698" ON "perftracker_artifactmetamodel" ("deleted");
CREATE INDEX "perftracker_artifactmetamodel_expires_dt_76751360" ON "perftracker_artifactmetamodel" ("expires_dt");
--- down: postgres
ALTER TABLE "perftracker_artifactmetamodel" DROP COLUMN "inline" CASCADE;
ALTER TABLE "perftracker_artifactmetamodel" DROP COLUMN "compression" CASCADE;
--- down: sqlite
CREATE TABLE "new__perftracker_artifactmetamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "mime" varchar(32) NOT NULL, "uuid" char(32) NOT NULL, "filename" varchar(128) NOT NULL, "description" varchar(256) NOT NULL, "deleted" bool NOT NULL, "uploaded_dt" datetime NOT NULL, "ttl_days" integer NOT NULL, "deleted_dt" datetime NULL, "size" integer NOT NULL, "expires_dt" datetime NOT NULL, "compression" bool NOT NULL, "inline" bool NOT NULL);
INSERT INTO "new__perftracker_artifactmetamodel" ("id", "uuid", "filename", "description", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline", "mime") SELECT "id", "uuid", "filename", "description", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline", "mime" FROM "perftracker_artifactmetamodel";
DROP TABLE "perftracker_artifactmetamodel";
ALTER TABLE "new__perftracker_artifactmetamodel" RENAME TO "perftracker_artifactmetamodel";
CREATE INDEX "perftracker_artifactmetamodel_uuid_eb9a33af" ON "perftracker_artifactmetamodel" ("uuid");
CREATE INDEX "perftracker_artifactmetamodel_deleted_36afe698" ON "perftracker_artifactmetamodel" ("deleted");
CREATE INDEX "perftracker_artifactmetamodel_expires_dt_76751360" ON "perftracker_artifactmetamodel" ("expires_dt");
ALTER TABLE "perftracker_artifactmetamodel" DROP COLUMN "inline";
ALTER TABLE "perftracker_artifactmetamodel" DROP COLUMN "compression";
