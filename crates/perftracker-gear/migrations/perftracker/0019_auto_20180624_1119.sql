-- depends: perftracker.0018_auto_20180624_1118
--- up: postgres
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "cpu_score_smp" double precision NULL;
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "disk_score_smp" double precision NULL;
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "network_score_smp" double precision NULL;
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "ram_score_smp" double precision NULL;
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "storage_flush_per_sec_smp" integer NULL;
--- up: sqlite
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "cpu_score_smp" real NULL;
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "disk_score_smp" real NULL;
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "network_score_smp" real NULL;
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "ram_score_smp" real NULL;
ALTER TABLE "perftracker_hwfarmnodemodel" ADD COLUMN "storage_flush_per_sec_smp" integer NULL;
--- down: irreversible
