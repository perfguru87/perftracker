-- depends: perftracker_rust.0019_tenant_indexes
-- The Python server does not have these fields, so it is not a migration of `perftracker`. `disk_iops` stays: it is the limit of
-- both if they are the same, and an older server still finds it
--- up: postgres
ALTER TABLE "perftracker_envnodemodel" ADD COLUMN "disk_read_iops" integer NULL;
ALTER TABLE "perftracker_envnodemodel" ADD COLUMN "disk_write_iops" integer NULL;
UPDATE "perftracker_envnodemodel" SET "disk_read_iops" = "disk_iops", "disk_write_iops" = "disk_iops" WHERE "disk_iops" IS NOT NULL;
--- up: sqlite
ALTER TABLE "perftracker_envnodemodel" ADD COLUMN "disk_read_iops" integer NULL;
ALTER TABLE "perftracker_envnodemodel" ADD COLUMN "disk_write_iops" integer NULL;
UPDATE "perftracker_envnodemodel" SET "disk_read_iops" = "disk_iops", "disk_write_iops" = "disk_iops" WHERE "disk_iops" IS NOT NULL;
--- down: postgres
ALTER TABLE "perftracker_envnodemodel" DROP COLUMN "disk_read_iops" CASCADE;
ALTER TABLE "perftracker_envnodemodel" DROP COLUMN "disk_write_iops" CASCADE;
--- down: sqlite
CREATE TABLE "new__perftracker_envnodemodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "name" varchar(128) NOT NULL, "uuid" char(32) NOT NULL, "version" varchar(128) NOT NULL, "ip" varchar(32) NOT NULL, "hostname" varchar(256) NOT NULL, "params" varchar(512) NULL, "cpus" integer NULL, "ram_mb" integer NULL, "disk_gb" integer NULL, "links" varchar(512) NOT NULL, "hw_chassis_id" integer NULL REFERENCES "perftracker_hwchassismodel" ("id") DEFERRABLE INITIALLY DEFERRED, "job_id" integer NOT NULL REFERENCES "perftracker_jobmodel" ("id") DEFERRABLE INITIALLY DEFERRED, "node_type_id" integer NULL REFERENCES "perftracker_envnodetypemodel" ("id") DEFERRABLE INITIALLY DEFERRED, "cpus_topology" varchar(128) NULL, "hw_node_id" integer NULL REFERENCES "perftracker_hwfarmnodemodel" ("id") DEFERRABLE INITIALLY DEFERRED, "disk_iops" integer NULL, "disk_mbps" integer NULL, "software" text NOT NULL CHECK ((JSON_VALID("software") OR "software" IS NULL)), "parent_id" integer NULL REFERENCES "perftracker_envnodemodel" ("id") DEFERRABLE INITIALLY DEFERRED, "tenant_id" blob NOT NULL DEFAULT X'00000000DF515B429538D2B56B7EE953');
INSERT INTO "new__perftracker_envnodemodel" ("id", "name", "uuid", "version", "ip", "hostname", "params", "cpus", "ram_mb", "disk_gb", "links", "hw_chassis_id", "job_id", "node_type_id", "cpus_topology", "hw_node_id", "disk_iops", "disk_mbps", "software", "parent_id", "tenant_id") SELECT "id", "name", "uuid", "version", "ip", "hostname", "params", "cpus", "ram_mb", "disk_gb", "links", "hw_chassis_id", "job_id", "node_type_id", "cpus_topology", "hw_node_id", "disk_iops", "disk_mbps", "software", "parent_id", "tenant_id" FROM "perftracker_envnodemodel";
DROP TABLE "perftracker_envnodemodel";
ALTER TABLE "new__perftracker_envnodemodel" RENAME TO "perftracker_envnodemodel";
CREATE INDEX "perftracker_envnodemodel_name_b4347c32" ON "perftracker_envnodemodel" ("name");
CREATE INDEX "perftracker_envnodemodel_uuid_69502806" ON "perftracker_envnodemodel" ("uuid");
CREATE INDEX "perftracker_envnodemodel_version_b0536b89" ON "perftracker_envnodemodel" ("version");
CREATE INDEX "perftracker_envnodemodel_ip_b8b4019b" ON "perftracker_envnodemodel" ("ip");
CREATE INDEX "perftracker_envnodemodel_hostname_4f8a8c91" ON "perftracker_envnodemodel" ("hostname");
CREATE INDEX "perftracker_envnodemodel_hw_chassis_id_06aa9d3f" ON "perftracker_envnodemodel" ("hw_chassis_id");
CREATE INDEX "perftracker_envnodemodel_job_id_a8c04dd1" ON "perftracker_envnodemodel" ("job_id");
CREATE INDEX "perftracker_envnodemodel_node_type_id_88ac5302" ON "perftracker_envnodemodel" ("node_type_id");
CREATE INDEX "perftracker_envnodemodel_hw_node_id_c9eea99a" ON "perftracker_envnodemodel" ("hw_node_id");
CREATE INDEX "perftracker_envnodemodel_parent_id_763730e1" ON "perftracker_envnodemodel" ("parent_id");
CREATE INDEX "perftracker_envnodemodel_tenant_name_idx" ON "perftracker_envnodemodel" ("tenant_id", "parent_id", "name", "job_id");
