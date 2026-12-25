-- depends: perftracker_rust.0001_tenants perftracker.0071_dashboards
-- The same as 0001_tenants for the table of the dashboards. The Python server has this table too, so 0071 can't do it
--- up: postgres
ALTER TABLE "perftracker_dashboardmodel" ADD COLUMN "tenant_id" uuid NOT NULL DEFAULT '00000000-df51-5b42-9538-d2b56b7ee953';
ALTER TABLE "perftracker_dashboardmodel" DROP CONSTRAINT "perftracker_dashboardmodel_uid_key", ADD CONSTRAINT "perftracker_dashboardmodel_uid_key" UNIQUE ("uid", "tenant_id");
--- up: sqlite
CREATE TABLE "new__perftracker_dashboardmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "uid" varchar(40) NOT NULL, "title" varchar(200) NOT NULL, "content" text NOT NULL, "hash" varchar(64) NOT NULL, "pushed" varchar(64) NOT NULL, "error" varchar(512) NOT NULL, "updated" datetime NOT NULL, "tenant_id" blob NOT NULL DEFAULT X'00000000DF515B429538D2B56B7EE953', UNIQUE ("uid", "tenant_id"));
INSERT INTO "new__perftracker_dashboardmodel" ("id", "uid", "title", "content", "hash", "pushed", "error", "updated") SELECT "id", "uid", "title", "content", "hash", "pushed", "error", "updated" FROM "perftracker_dashboardmodel";
DROP TABLE "perftracker_dashboardmodel";
ALTER TABLE "new__perftracker_dashboardmodel" RENAME TO "perftracker_dashboardmodel";
--- down: postgres
ALTER TABLE "perftracker_dashboardmodel" DROP CONSTRAINT "perftracker_dashboardmodel_uid_key", ADD CONSTRAINT "perftracker_dashboardmodel_uid_key" UNIQUE ("uid");
ALTER TABLE "perftracker_dashboardmodel" DROP COLUMN "tenant_id";
--- down: sqlite
CREATE TABLE "new__perftracker_dashboardmodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "uid" varchar(40) NOT NULL UNIQUE, "title" varchar(200) NOT NULL, "content" text NOT NULL, "hash" varchar(64) NOT NULL, "pushed" varchar(64) NOT NULL, "error" varchar(512) NOT NULL, "updated" datetime NOT NULL);
INSERT INTO "new__perftracker_dashboardmodel" ("id", "uid", "title", "content", "hash", "pushed", "error", "updated") SELECT "id", "uid", "title", "content", "hash", "pushed", "error", "updated" FROM "perftracker_dashboardmodel";
DROP TABLE "perftracker_dashboardmodel";
ALTER TABLE "new__perftracker_dashboardmodel" RENAME TO "perftracker_dashboardmodel";
