-- depends: perftracker.0029_auto_20180914_1542
--- up
UPDATE "perftracker_jobmodel" SET
    "regression_original_id" = (SELECT max(r."id") FROM "perftracker_regressionmodel" r WHERE r."tag" = "perftracker_jobmodel"."regression_tag"),
    "regression_linked_id" = (SELECT max(r."id") FROM "perftracker_regressionmodel" r WHERE r."tag" = "perftracker_jobmodel"."regression_tag")
WHERE "regression_tag" IN (SELECT "tag" FROM "perftracker_regressionmodel");
--- down: irreversible
