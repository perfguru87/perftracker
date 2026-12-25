-- depends: perftracker.0067_env_node_software
--- up: postgres
ALTER TABLE "perftracker_artifactmetamodel" ADD COLUMN "kind" varchar(16) DEFAULT '' NOT NULL;
ALTER TABLE "perftracker_artifactmetamodel" ALTER COLUMN "kind" DROP DEFAULT;
CREATE INDEX "perftracker_artifactmetamodel_kind_04987702" ON "perftracker_artifactmetamodel" ("kind");
CREATE INDEX "perftracker_artifactmetamodel_kind_04987702_like" ON "perftracker_artifactmetamodel" ("kind" varchar_pattern_ops);
--- up: sqlite
CREATE TABLE "new__perftracker_artifactmetamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "uuid" char(32) NOT NULL, "filename" varchar(128) NOT NULL, "description" varchar(256) NOT NULL, "mime" varchar(255) NOT NULL, "deleted" bool NOT NULL, "uploaded_dt" datetime NOT NULL, "ttl_days" integer NOT NULL, "deleted_dt" datetime NULL, "size" integer NOT NULL, "expires_dt" datetime NOT NULL, "compression" bool NOT NULL, "inline" bool NOT NULL, "kind" varchar(16) NOT NULL);
INSERT INTO "new__perftracker_artifactmetamodel" ("id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline", "kind") SELECT "id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline", '' FROM "perftracker_artifactmetamodel";
DROP TABLE "perftracker_artifactmetamodel";
ALTER TABLE "new__perftracker_artifactmetamodel" RENAME TO "perftracker_artifactmetamodel";
CREATE INDEX "perftracker_artifactmetamodel_uuid_eb9a33af" ON "perftracker_artifactmetamodel" ("uuid");
CREATE INDEX "perftracker_artifactmetamodel_deleted_36afe698" ON "perftracker_artifactmetamodel" ("deleted");
CREATE INDEX "perftracker_artifactmetamodel_expires_dt_76751360" ON "perftracker_artifactmetamodel" ("expires_dt");
CREATE INDEX "perftracker_artifactmetamodel_kind_04987702" ON "perftracker_artifactmetamodel" ("kind");
--- down: postgres
ALTER TABLE "perftracker_artifactmetamodel" DROP COLUMN "kind" CASCADE;
--- down: sqlite
CREATE TABLE "new__perftracker_artifactmetamodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "uuid" char(32) NOT NULL, "filename" varchar(128) NOT NULL, "description" varchar(256) NOT NULL, "mime" varchar(255) NOT NULL, "deleted" bool NOT NULL, "uploaded_dt" datetime NOT NULL, "ttl_days" integer NOT NULL, "deleted_dt" datetime NULL, "size" integer NOT NULL, "expires_dt" datetime NOT NULL, "compression" bool NOT NULL, "inline" bool NOT NULL);
INSERT INTO "new__perftracker_artifactmetamodel" ("id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline") SELECT "id", "uuid", "filename", "description", "mime", "deleted", "uploaded_dt", "ttl_days", "deleted_dt", "size", "expires_dt", "compression", "inline" FROM "perftracker_artifactmetamodel";
DROP TABLE "perftracker_artifactmetamodel";
ALTER TABLE "new__perftracker_artifactmetamodel" RENAME TO "perftracker_artifactmetamodel";
CREATE INDEX "perftracker_artifactmetamodel_uuid_eb9a33af" ON "perftracker_artifactmetamodel" ("uuid");
CREATE INDEX "perftracker_artifactmetamodel_deleted_36afe698" ON "perftracker_artifactmetamodel" ("deleted");
CREATE INDEX "perftracker_artifactmetamodel_expires_dt_76751360" ON "perftracker_artifactmetamodel" ("expires_dt");
