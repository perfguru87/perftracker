-- depends: perftracker_rust.0017_job_suite_info
-- It says if something else was running before the test. The noise was also the name of the difference between two runs
--- up
ALTER TABLE "perftracker_testmodel" RENAME COLUMN "noise" TO "background_load";
--- down
ALTER TABLE "perftracker_testmodel" RENAME COLUMN "background_load" TO "noise";
