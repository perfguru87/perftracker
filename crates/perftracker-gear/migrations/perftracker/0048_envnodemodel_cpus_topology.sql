-- depends: perftracker.0047_auto_20181019_1740
--- up
ALTER TABLE "perftracker_envnodemodel" ADD COLUMN "cpus_topology" varchar(128) NULL;
--- down: postgres
ALTER TABLE "perftracker_envnodemodel" DROP COLUMN "cpus_topology" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_envnodemodel" DROP COLUMN "cpus_topology";
