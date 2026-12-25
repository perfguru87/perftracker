-- depends: perftracker.0009_auto_20180602_1545
--- up
ALTER TABLE "perftracker_testmodel" RENAME COLUMN "attibs" TO "attribs";
--- down: irreversible
