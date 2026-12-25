-- depends: perftracker.0017_auto_20180624_1100
--- up
ALTER TABLE "perftracker_hwfarmnodemodel" RENAME COLUMN "cpu_score" TO "cpu_score_up";
ALTER TABLE "perftracker_hwfarmnodemodel" RENAME COLUMN "disk_score" TO "disk_score_up";
ALTER TABLE "perftracker_hwfarmnodemodel" RENAME COLUMN "network_score" TO "network_score_up";
ALTER TABLE "perftracker_hwfarmnodemodel" RENAME COLUMN "ram_score" TO "ram_score_up";
ALTER TABLE "perftracker_hwfarmnodemodel" RENAME COLUMN "storage_flush_per_sec" TO "storage_flush_per_sec_up";
--- down: irreversible
