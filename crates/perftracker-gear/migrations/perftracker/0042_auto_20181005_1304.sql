-- depends: perftracker.0041_auto_20181005_1252
--- up
ALTER TABLE "perftracker_comparisonmodel" RENAME COLUMN "job_ids" TO "_job_ids";
--- down
ALTER TABLE "perftracker_comparisonmodel" RENAME COLUMN "_job_ids" TO "job_ids";
