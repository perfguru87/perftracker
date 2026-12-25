-- depends: perftracker.0034_auto_20180930_1813
--- up
ALTER TABLE "perftracker_artifactmetamodel" RENAME COLUMN "gc_dt" TO "expires_dt";
--- down
ALTER TABLE "perftracker_artifactmetamodel" RENAME COLUMN "expires_dt" TO "gc_dt";
