-- depends: perftracker.0065_artifactlogerrorsmodel
--- up
ALTER TABLE "perftracker_envnodemodel" ADD COLUMN "disk_iops" integer NULL;
ALTER TABLE "perftracker_envnodemodel" ADD COLUMN "disk_mbps" integer NULL;
--- down: postgres
ALTER TABLE "perftracker_envnodemodel" DROP COLUMN "disk_mbps" CASCADE;
ALTER TABLE "perftracker_envnodemodel" DROP COLUMN "disk_iops" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_envnodemodel" DROP COLUMN "disk_mbps";
ALTER TABLE "perftracker_envnodemodel" DROP COLUMN "disk_iops";
